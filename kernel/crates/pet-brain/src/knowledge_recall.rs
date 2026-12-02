//! Associative recall in conversation and proactive chat: relates what is going on right now (the host's
//! words, the recent conversation, what she believes the host is doing on screen) to what she has learned
//! or seen before, and hands the best matches to the language model as memories that came to mind.
//!
//! Retrieval itself lives in `pet_memory::recall`; this module builds the cue, formats the memories for
//! the prompt, and owns the runtime config file `<PET_HOME>/live/knowledge_recall.toml` (created from the
//! embedded default, re-read whenever its modification time changes).

use crate::situation::HostSituationModel;
use anyhow::{Context, Result};
use pet_memory::{CuePart, MemoryStore, RecallSource, RecallTuning, RecalledMemory};
use pet_spine::PetPaths;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use crate::live_config::LiveTomlFile;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const DEFAULT_CONFIG_TOML: &str = include_str!("../assets/knowledge_recall.toml");
pub const CONFIG_FILE_NAME: &str = "knowledge_recall.toml";
/// `digital_self_state` key holding `{memory key: unix time}` of memories already brought up unprompted.
const PROACTIVE_COOLDOWN_STATE_KEY: &str = "knowledge_link_cooldown";

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct CueConfig {
    pub prompt_weight: f64,
    pub dialog_weight: f64,
    pub situation_weight: f64,
    pub recent_dialog_turns: usize,
    pub dialog_window_minutes: u64,
    pub min_situation_confidence: f32,
}

impl Default for CueConfig {
    fn default() -> Self {
        Self {
            prompt_weight: 1.0,
            dialog_weight: 0.5,
            situation_weight: 0.65,
            recent_dialog_turns: 4,
            dialog_window_minutes: 30,
            min_situation_confidence: 0.35,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct ChatRecallConfig {
    pub max_items: usize,
    pub min_score: f64,
    pub max_chars_per_item: usize,
}

impl Default for ChatRecallConfig {
    fn default() -> Self {
        Self { max_items: 5, min_score: 0.4, max_chars_per_item: 160 }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct ProactiveRecallConfig {
    pub enabled: bool,
    pub min_score: f64,
    pub impulse_weight: f32,
    pub min_memory_age_hours: f64,
    pub repeat_cooldown_hours: f64,
}

impl Default for ProactiveRecallConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_score: 0.6,
            impulse_weight: 0.55,
            min_memory_age_hours: 2.0,
            repeat_cooldown_hours: 24.0,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct KnowledgeRecallConfig {
    pub enabled: bool,
    pub cue: CueConfig,
    pub retrieval: RecallTuning,
    pub chat: ChatRecallConfig,
    pub proactive: ProactiveRecallConfig,
}

impl Default for KnowledgeRecallConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            cue: CueConfig::default(),
            retrieval: RecallTuning::default(),
            chat: ChatRecallConfig::default(),
            proactive: ProactiveRecallConfig::default(),
        }
    }
}

impl KnowledgeRecallConfig {
    pub fn parse(text: &str) -> Result<Self> {
        toml::from_str(text).context("invalid knowledge_recall.toml")
    }
}

// ---- Runtime config file (hot-reloaded) ----

static ACTIVE: Mutex<Option<LiveTomlFile<KnowledgeRecallConfig>>> = Mutex::new(None);

fn config_file(path: PathBuf) -> LiveTomlFile<KnowledgeRecallConfig> {
    LiveTomlFile::new(path, DEFAULT_CONFIG_TOML, KnowledgeRecallConfig::parse)
}

/// Points the config at `<paths>/live/knowledge_recall.toml` and loads it (writing the default if missing).
pub fn init(paths: &PetPaths) -> PathBuf {
    let path = paths.live_dir().join(CONFIG_FILE_NAME);
    let mut file = config_file(path.clone());
    file.refresh();
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
    path
}

/// The config currently in effect (re-read from disk if the file was edited).
#[cfg(not(test))]
pub fn current() -> Arc<KnowledgeRecallConfig> {
    let mut guard = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get_or_insert_with(|| config_file(PetPaths::from_env_or_default().live_dir().join(CONFIG_FILE_NAME)))
        .refresh()
}

#[cfg(test)]
pub fn current() -> Arc<KnowledgeRecallConfig> {
    Arc::new(KnowledgeRecallConfig::parse(DEFAULT_CONFIG_TOML).unwrap())
}

// ---- Cue building ----

/// What she currently believes the host is doing, if she is confident enough to use it as a cue.
pub fn situation_cue_text(sit: &HostSituationModel, confidence: f32, cfg: &CueConfig) -> Option<String> {
    if confidence < cfg.min_situation_confidence {
        return None;
    }
    let mut parts = Vec::new();
    if !sit.current_activity.trim().is_empty() {
        parts.push(sit.current_activity.trim().to_string());
    }
    if !sit.inferred_goal.trim().is_empty() {
        parts.push(sit.inferred_goal.trim().to_string());
    }
    if let Some(w) = crate::workstreams::active(&sit.workstreams, &sit.active_workstream_id) {
        parts.push(format!("{} {} {}", w.title, w.project, w.goal).trim().to_string());
    }
    for b in &sit.active_blockers {
        if !b.trim().is_empty() {
            parts.push(b.trim().to_string());
        }
    }
    if !sit.screen_observation.trim().is_empty() {
        parts.push(sit.screen_observation.trim().to_string());
    }
    let text = parts.join("；");
    (!text.is_empty()).then_some(text)
}

/// Builds the cue for a chat turn. `recent_dialog` is `(role, content)` oldest → newest and is only used
/// when the conversation is still warm (`dialog_is_fresh`).
pub fn build_chat_cue(
    cfg: &CueConfig,
    prompt: &str,
    recent_dialog: &[(String, String)],
    dialog_is_fresh: bool,
    situation_text: Option<&str>,
) -> Vec<CuePart> {
    let mut cue = vec![CuePart { text: prompt.to_string(), weight: cfg.prompt_weight }];
    if dialog_is_fresh && cfg.recent_dialog_turns > 0 {
        let start = recent_dialog.len().saturating_sub(cfg.recent_dialog_turns);
        let text = recent_dialog[start..]
            .iter()
            .map(|(_, c)| c.chars().take(300).collect::<String>())
            .filter(|c| c.trim() != prompt.trim())
            .collect::<Vec<_>>()
            .join("\n");
        if !text.trim().is_empty() {
            cue.push(CuePart { text, weight: cfg.dialog_weight });
        }
    }
    if let Some(s) = situation_text {
        cue.push(CuePart { text: s.to_string(), weight: cfg.situation_weight });
    }
    cue
}

// ---- Formatting ----

/// How she would describe where a memory came from.
pub fn source_label(src: &RecallSource) -> &'static str {
    match src {
        RecallSource::ScreenObservation => "以前看主人屏幕时注意到",
        RecallSource::Episode => "自己经历过的事",
        RecallSource::KgEntity { source_ring, .. } => match source_ring.as_str() {
            "external_web" | "world" => "自己上网逛时学到",
            "host" | "user" | "environment" => "从主人的资料/电脑里读到",
            "relationship" => "和主人之间的事",
            _ => "自己琢磨/梦里想到",
        },
        RecallSource::Fact(category) => match category.as_str() {
            "personal_interest" | "external_discovery" | "knowledge" => "自己学到",
            "own_opinion" => "自己的看法",
            "dream_insight" | "self_identity" | "self" | "episodic_distilled" => "自己琢磨/梦里想到",
            "cua_lesson" | "sandbox_pkg" => "干活攒下的经验",
            _ => "关于主人记得的",
        },
    }
}

/// "刚才" / "3 小时前" / "昨天" / "5 天前（11-27）".
pub fn relative_when(ts: i64, now: i64) -> String {
    let secs = (now - ts).max(0);
    let local = chrono::DateTime::from_timestamp(ts, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%m-%d").to_string())
        .unwrap_or_default();
    match secs {
        s if s < 3600 => "刚才".to_string(),
        s if s < 86_400 => format!("{} 小时前", s / 3600),
        s if s < 2 * 86_400 => "昨天".to_string(),
        s => format!("{} 天前（{local}）", s / 86_400),
    }
}

/// Drops URLs (they waste the character budget and she should not recite them unprompted).
fn strip_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("http") {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let end = tail
            .char_indices()
            .find(|(_, c)| c.is_whitespace() || !c.is_ascii() || matches!(c, ')' | '）' | '」' | '>' | '"'))
            .map(|(j, _)| j)
            .unwrap_or(tail.len());
        rest = &tail[end..];
    }
    out.push_str(rest);
    out.replace("()", "").replace("（）", "")
}

fn clip(text: &str, max_chars: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        flat
    } else {
        format!("{}…", flat.chars().take(max_chars.saturating_sub(1)).collect::<String>())
    }
}

pub fn render_memory_line(m: &RecalledMemory, max_chars: usize, now: i64) -> String {
    let mut line = format!(
        "- [{}·{}] {}",
        relative_when(m.when_unix, now),
        source_label(&m.source),
        clip(&strip_urls(&m.text), max_chars)
    );
    if !m.links.is_empty() {
        line.push_str(&format!("（关联：{}）", m.links.join("；")));
    }
    line
}

/// The system-prompt block for a chat turn. Empty `items` still yields a short note, so the model knows
/// nothing in particular came to mind instead of reaching for unrelated old memories.
pub fn chat_prompt_block(items: &[RecalledMemory], cfg: &ChatRecallConfig, now: i64) -> String {
    if items.is_empty() {
        return "【被眼下这件事勾起的记忆】\n（这次没想起什么特别相关的，就照常聊。）".to_string();
    }
    let lines = items
        .iter()
        .map(|m| render_memory_line(m, cfg.max_chars_per_item, now))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "【被眼下这件事勾起的记忆（根据主人这句话、刚才的对话和主人屏幕上正在做的事，自动从你自己学过、见过的东西里联想出来的；按相关度排序，但只是字面联想，可能有的并不相关）】\n\
         {lines}\n\
         用法：如果某条真和主人现在说的或正在做的事有关，就像自己想起来一样自然地带出来（比如“我前两天正好看到…”“上次你也卡在这儿…”），能帮上忙就直接用上；不相关的就当没想起，别硬凑，也别逐条复述或说“我的记忆库里显示”。"
    )
}

// ---- Retrieval entry points ----

/// Memories for the chat block (`.0`, above `min_score`, at most `max_items`) and the wider ranked
/// candidate list they came from (`.1`, for callers that look for specific kinds such as papers).
pub fn recall_for_chat(
    memory: &MemoryStore,
    cfg: &KnowledgeRecallConfig,
    cue: &[CuePart],
    exclude_keys: &HashSet<String>,
) -> (Vec<RecalledMemory>, Vec<RecalledMemory>) {
    let all = memory
        .associative_recall(cue, &cfg.retrieval, exclude_keys, cfg.chat.max_items.max(1) * 3)
        .unwrap_or_default();
    let chosen = all
        .iter()
        .filter(|m| m.score >= cfg.chat.min_score)
        .take(cfg.chat.max_items)
        .cloned()
        .collect();
    (chosen, all)
}

/// A memory strongly related to what the host is doing now, old enough to be "remembered" and not
/// brought up unprompted recently. Returns `(memory key, material line for the proactive prompt)`.
pub fn proactive_association(
    memory: &MemoryStore,
    cfg: &KnowledgeRecallConfig,
    situation_text: &str,
    now: i64,
) -> Option<(String, String)> {
    if !cfg.enabled || !cfg.proactive.enabled || situation_text.trim().is_empty() {
        return None;
    }
    let cue = vec![CuePart { text: situation_text.to_string(), weight: 1.0 }];
    let cooldown = load_cooldown(memory);
    let cooldown_secs = (cfg.proactive.repeat_cooldown_hours * 3600.0) as i64;
    let min_age_secs = (cfg.proactive.min_memory_age_hours * 3600.0) as i64;
    let hits = memory.associative_recall(&cue, &cfg.retrieval, &HashSet::new(), 8).ok()?;
    let pick = hits.into_iter().find(|m| {
        m.score >= cfg.proactive.min_score
            && now - m.when_unix >= min_age_secs
            && cooldown.get(&m.key).map(|t| now - t >= cooldown_secs).unwrap_or(true)
    })?;
    let material = format!(
        "主人眼下在：{}\n你想起了一件可能相关的事 {}",
        clip(situation_text, 120),
        render_memory_line(&pick, cfg.chat.max_chars_per_item, now).trim_start_matches("- ")
    );
    Some((pick.key, material))
}

fn load_cooldown(memory: &MemoryStore) -> HashMap<String, i64> {
    memory
        .get_self_state_json(PROACTIVE_COOLDOWN_STATE_KEY)
        .ok()
        .flatten()
        .and_then(|(json, _)| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

/// Remembers that this memory was just brought up unprompted (old entries are pruned).
pub fn mark_proactively_used(memory: &MemoryStore, key: &str, now: i64) {
    let mut map = load_cooldown(memory);
    map.retain(|_, t| now - *t < 14 * 86_400);
    map.insert(key.to_string(), now);
    if let Ok(json) = serde_json::to_string(&map) {
        let _ = memory.set_self_state_json(PROACTIVE_COOLDOWN_STATE_KEY, &json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_default_config_parses_with_every_section() {
        let c = KnowledgeRecallConfig::parse(DEFAULT_CONFIG_TOML).unwrap();
        assert!(c.enabled);
        assert_eq!(c.chat.max_items, 5);
        assert!(c.proactive.min_score > c.chat.min_score);
        assert_eq!(c.retrieval.episode_scan_limit, 800);
    }

    #[test]
    fn partial_config_falls_back_to_defaults() {
        let c = KnowledgeRecallConfig::parse("[chat]\nmax_items = 2\n").unwrap();
        assert_eq!(c.chat.max_items, 2);
        assert!((c.chat.min_score - 0.4).abs() < 1e-9);
        assert!(c.proactive.enabled);
    }

    #[test]
    fn config_file_hot_reloads_and_survives_bad_edits() {
        let dir = std::env::temp_dir().join(format!("pet-recall-cfg-{}", uuid::Uuid::new_v4()));
        let path = dir.join(CONFIG_FILE_NAME);
        let mut file = config_file(path.clone());
        assert!(file.refresh().enabled);
        assert!(path.exists());
        std::fs::write(&path, "enabled = false\n").unwrap();
        file.forget_mtime();
        assert!(!file.refresh().enabled);
        std::fs::write(&path, "enabled = [oops").unwrap();
        file.forget_mtime();
        assert!(!file.refresh().enabled, "a malformed file keeps the last good config");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn situation_cue_needs_confidence() {
        let sit = HostSituationModel {
            current_activity: "调试 tokio select".into(),
            inferred_goal: "修好任务取消".into(),
            active_blockers: vec!["任务被意外取消".into()],
            ..Default::default()
        };
        let cfg = CueConfig::default();
        assert!(situation_cue_text(&sit, 0.1, &cfg).is_none());
        let t = situation_cue_text(&sit, 0.8, &cfg).unwrap();
        assert!(t.contains("tokio") && t.contains("意外取消"));
    }

    #[test]
    fn stale_dialog_is_not_a_cue() {
        let dialog = vec![("user".to_string(), "说说候鸟".to_string())];
        let cfg = CueConfig::default();
        assert_eq!(build_chat_cue(&cfg, "嗯", &dialog, false, None).len(), 1);
        assert_eq!(build_chat_cue(&cfg, "嗯", &dialog, true, Some("看论文")).len(), 3);
    }

    #[test]
    fn rendering_strips_urls_and_names_the_source() {
        let m = RecalledMemory {
            key: "k".into(),
            source: RecallSource::Fact("personal_interest".into()),
            when_unix: 1_000_000 - 3 * 86_400,
            text: "网上新发现：Bird migration：大肥鱼自己逛 https://en.wikipedia.org/wiki/Bird_migration（候鸟怎么认路）".into(),
            links: vec![],
            score: 0.7,
        };
        let line = render_memory_line(&m, 160, 1_000_000);
        assert!(!line.contains("https://"), "{line}");
        assert!(line.contains("自己学到") && line.contains("3 天前"), "{line}");
    }

    #[test]
    fn proactive_association_respects_age_and_cooldown() {
        let memory = MemoryStore::open_in_memory().unwrap();
        memory
            .upsert_kg_entity("tokio select", "external_topic", "external_web", "select! 宏会取消没跑完的分支，任务被取消常因此而起", 0.9)
            .unwrap();
        for i in 0..20 {
            memory
                .upsert_semantic_fact("own_opinion", &format!("随想{i}"), "今天窗边的苔藓又绿了一点，我想多看一会儿", 0.8, None)
                .unwrap();
        }
        let cfg = current();
        let sit = "调试 tokio select 宏，任务被意外取消";
        let now = chrono::Utc::now().timestamp();
        // Just learned: too fresh to count as remembering.
        assert!(proactive_association(&memory, &cfg, sit, now).is_none());
        let later = now + 3 * 3600;
        let (key, material) = proactive_association(&memory, &cfg, sit, later).expect("association");
        assert!(material.contains("tokio"));
        mark_proactively_used(&memory, &key, later);
        assert!(proactive_association(&memory, &cfg, sit, later + 60).is_none(), "cooldown");
    }
}
