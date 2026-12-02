//! The host's parallel lines of work and play ("workstreams"): several projects, a show they are
//! watching, a paper they are reading… Each situation inference assigns what the host is doing right now
//! to one line (or opens a new one), so the pet keeps a longitudinal picture across switches and days
//! instead of a single "current activity" slot that every switch overwrites.
//!
//! Which line an activity belongs to is decided by the language model (it sees the existing lines and
//! the host's project background); this module only stores, merges, ages and renders them.
//! Tunables live in `<PET_HOME>/live/host_workstreams.toml`.

use crate::live_config::LiveTomlFile;
use anyhow::{Context, Result};
use pet_memory::{CuePart, MemoryStore, RecallSource};
use pet_spine::PetPaths;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const DEFAULT_CONFIG_TOML: &str = include_str!("../assets/host_workstreams.toml");
pub const CONFIG_FILE_NAME: &str = "host_workstreams.toml";

#[derive(Clone, Debug, Deserialize)]
#[serde(default)]
pub struct WorkstreamConfig {
    pub enabled: bool,
    pub max_tracked: usize,
    pub forget_after_days: f64,
    pub show_in_prompt: usize,
    pub background_items: usize,
    pub background_min_score: f64,
}

impl Default for WorkstreamConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_tracked: 8,
            forget_after_days: 10.0,
            show_in_prompt: 5,
            background_items: 5,
            background_min_score: 0.35,
        }
    }
}

impl WorkstreamConfig {
    pub fn parse(text: &str) -> Result<Self> {
        toml::from_str(text).context("invalid host_workstreams.toml")
    }
}

static ACTIVE: Mutex<Option<LiveTomlFile<WorkstreamConfig>>> = Mutex::new(None);

fn config_file(path: PathBuf) -> LiveTomlFile<WorkstreamConfig> {
    LiveTomlFile::new(path, DEFAULT_CONFIG_TOML, WorkstreamConfig::parse)
}

pub fn init(paths: &PetPaths) -> PathBuf {
    let path = paths.live_dir().join(CONFIG_FILE_NAME);
    let mut file = config_file(path.clone());
    file.refresh();
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
    path
}

#[cfg(not(test))]
pub fn current() -> Arc<WorkstreamConfig> {
    let mut guard = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get_or_insert_with(|| config_file(PetPaths::from_env_or_default().live_dir().join(CONFIG_FILE_NAME)))
        .refresh()
}

#[cfg(test)]
pub fn current() -> Arc<WorkstreamConfig> {
    Arc::new(WorkstreamConfig::parse(DEFAULT_CONFIG_TOML).unwrap())
}

/// One line of the host's work or play, tracked across switches and days.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Workstream {
    pub id: String,
    /// Project- or topic-level name ("socialsim 长跑调参", "看二战纪录片").
    pub title: String,
    /// Free label from the model: 工作 / 娱乐 / 学习 / 生活 …
    #[serde(default)]
    pub kind: String,
    /// Related project or knowledge-graph entity, when there is one.
    #[serde(default)]
    pub project: String,
    /// The longer-range goal of this line.
    #[serde(default)]
    pub goal: String,
    /// Latest progress seen on this line.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub blockers: Vec<String>,
    pub first_seen_unix: u64,
    pub last_active_unix: u64,
    /// How many situation updates landed on this line.
    #[serde(default)]
    pub touches: u32,
}

/// The model's assignment of the current activity to a line.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct WorkstreamUpdate {
    /// Id of an existing line, or empty for a new one.
    pub id: String,
    pub title: String,
    pub kind: String,
    pub project: String,
    pub goal: String,
    pub status: String,
}

fn clip(s: &str, n: usize) -> String {
    s.trim().chars().take(n).collect()
}

/// Folds an update into the list and returns the id of the line now active.
pub fn apply_update(
    list: &mut Vec<Workstream>,
    upd: &WorkstreamUpdate,
    blockers: &[String],
    now: u64,
    cfg: &WorkstreamConfig,
) -> Option<String> {
    let title = clip(&upd.title, 40);
    let existing = list
        .iter_mut()
        .find(|w| (!upd.id.trim().is_empty() && w.id == upd.id.trim()) || (!title.is_empty() && w.title == title));
    let id = match existing {
        Some(w) => {
            if !title.is_empty() {
                w.title = title;
            }
            for (field, val, n) in [
                (&mut w.kind, &upd.kind, 8),
                (&mut w.project, &upd.project, 40),
                (&mut w.goal, &upd.goal, 80),
                (&mut w.status, &upd.status, 80),
            ] {
                if !val.trim().is_empty() {
                    *field = clip(val, n);
                }
            }
            w.blockers = blockers.to_vec();
            w.last_active_unix = now;
            w.touches += 1;
            w.id.clone()
        }
        None => {
            if title.is_empty() {
                return None;
            }
            let id = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
            list.push(Workstream {
                id: id.clone(),
                title,
                kind: clip(&upd.kind, 8),
                project: clip(&upd.project, 40),
                goal: clip(&upd.goal, 80),
                status: clip(&upd.status, 80),
                blockers: blockers.to_vec(),
                first_seen_unix: now,
                last_active_unix: now,
                touches: 1,
            });
            id
        }
    };
    prune(list, now, cfg, &id);
    Some(id)
}

/// Drops lines untouched for too long and keeps at most `max_tracked`, most recently active first.
pub fn prune(list: &mut Vec<Workstream>, now: u64, cfg: &WorkstreamConfig, keep_id: &str) {
    let max_age = (cfg.forget_after_days.max(0.1) * 86_400.0) as u64;
    list.retain(|w| w.id == keep_id || now.saturating_sub(w.last_active_unix) <= max_age);
    list.sort_by(|a, b| b.last_active_unix.cmp(&a.last_active_unix));
    list.truncate(cfg.max_tracked.max(1));
}

fn ago(ts: u64, now: u64) -> String {
    let m = now.saturating_sub(ts) / 60;
    match m {
        0..=1 => "刚刚".to_string(),
        2..=59 => format!("{m} 分钟前"),
        60..=1439 => format!("{} 小时前", m / 60),
        _ => format!("{} 天前", m / 1440),
    }
}

/// The existing lines as the inference model sees them (with ids so it can reuse one).
pub fn format_for_inference(list: &[Workstream], now: u64) -> String {
    if list.is_empty() {
        return "（还没有整理出任何一条线）".to_string();
    }
    list.iter()
        .map(|w| {
            format!(
                "- id={} [{}] {}{} | 目标: {} | 最新: {} | 卡点: {} | 最近活跃 {}",
                w.id,
                if w.kind.is_empty() { "?" } else { &w.kind },
                w.title,
                if w.project.is_empty() { String::new() } else { format!("（项目: {}）", w.project) },
                if w.goal.is_empty() { "未知" } else { &w.goal },
                if w.status.is_empty() { "未知" } else { &w.status },
                if w.blockers.is_empty() { "无".to_string() } else { w.blockers.join("；") },
                ago(w.last_active_unix, now)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The lines as the pet sees them while chatting, the active one marked.
pub fn format_for_prompt(list: &[Workstream], active_id: &str, now: u64, cfg: &WorkstreamConfig) -> String {
    let lines: Vec<String> = list
        .iter()
        .take(cfg.show_in_prompt)
        .map(|w| {
            let mut s = format!("- [{}] {}", if w.kind.is_empty() { "事情" } else { &w.kind }, w.title);
            if !w.goal.is_empty() {
                s.push_str(&format!("：想要{}", w.goal));
            }
            if !w.status.is_empty() {
                s.push_str(&format!("；最新进展：{}", w.status));
            }
            if !w.blockers.is_empty() {
                s.push_str(&format!("；卡点：{}", w.blockers.join("；")));
            }
            s.push_str(&format!("（{}）", ago(w.last_active_unix, now)));
            if w.id == active_id {
                s.push_str(" ← 此刻在这条上");
            }
            s
        })
        .collect();
    lines.join("\n")
}

/// The active line, if any.
pub fn active<'a>(list: &'a [Workstream], active_id: &str) -> Option<&'a Workstream> {
    list.iter().find(|w| w.id == active_id)
}

/// Background on the host's projects relevant to `cue_text` (from the knowledge graph and facts she
/// gathered from the host's computer), for the situation inference to write goals at project level.
pub fn project_background(memory: &MemoryStore, cue_text: &str, cfg: &WorkstreamConfig) -> String {
    if cfg.background_items == 0 || cue_text.trim().is_empty() {
        return String::new();
    }
    let recall = crate::knowledge_recall::current();
    let cue = vec![CuePart { text: cue_text.to_string(), weight: 1.0 }];
    let hits = memory
        .associative_recall(&cue, &recall.retrieval, &HashSet::new(), cfg.background_items * 4)
        .unwrap_or_default();
    hits.into_iter()
        .filter(|m| m.score >= cfg.background_min_score)
        .filter(|m| match &m.source {
            RecallSource::KgEntity { source_ring, .. } => source_ring == "host",
            RecallSource::Fact(c) => matches!(c.as_str(), "project" | "identity" | "research" | "host_habitat"),
            _ => false,
        })
        .take(cfg.background_items)
        .map(|m| format!("- {}", m.text.chars().take(140).collect::<String>()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upd(id: &str, title: &str, status: &str) -> WorkstreamUpdate {
        WorkstreamUpdate { id: id.into(), title: title.into(), kind: "工作".into(), status: status.into(), ..Default::default() }
    }

    #[test]
    fn default_config_parses() {
        let c = WorkstreamConfig::parse(DEFAULT_CONFIG_TOML).unwrap();
        assert!(c.enabled && c.max_tracked >= 4);
    }

    #[test]
    fn switching_between_lines_keeps_both_and_updates_the_right_one() {
        let cfg = WorkstreamConfig::default();
        let mut list = Vec::new();
        let a = apply_update(&mut list, &upd("", "socialsim 长跑调参", "跑完第 7 年"), &[], 100, &cfg).unwrap();
        let b = apply_update(&mut list, &upd("", "看二战纪录片", "看到斯大林格勒"), &[], 200, &cfg).unwrap();
        assert_ne!(a, b);
        let back = apply_update(&mut list, &upd(&a, "", "跑完第 10 年"), &["push 被拦".into()], 300, &cfg).unwrap();
        assert_eq!(back, a);
        assert_eq!(list.len(), 2);
        let w = active(&list, &a).unwrap();
        assert_eq!(w.status, "跑完第 10 年");
        assert_eq!(w.blockers, vec!["push 被拦".to_string()]);
        assert_eq!(w.touches, 2);
        assert_eq!(list[0].id, a, "most recently active first");
        let text = format_for_prompt(&list, &a, 400, &cfg);
        assert!(text.contains("← 此刻在这条上") && text.contains("看二战纪录片"));
    }

    #[test]
    fn same_title_without_id_merges_and_stale_lines_fade() {
        let cfg = WorkstreamConfig { forget_after_days: 1.0, max_tracked: 2, ..Default::default() };
        let mut list = Vec::new();
        apply_update(&mut list, &upd("", "读冷冻电镜论文", "第一篇"), &[], 0, &cfg);
        apply_update(&mut list, &upd("", "读冷冻电镜论文", "第二篇"), &[], 10, &cfg);
        assert_eq!(list.len(), 1);
        apply_update(&mut list, &upd("", "修桌宠", "改 brain.rs"), &[], 3 * 86_400, &cfg);
        assert_eq!(list.len(), 1, "the paper line faded after a day");
        assert_eq!(list[0].title, "修桌宠");
        assert!(apply_update(&mut list, &upd("nope", "", ""), &[], 3 * 86_400, &cfg).is_none());
    }

    #[test]
    fn project_background_only_uses_host_knowledge() {
        let memory = MemoryStore::open_in_memory().unwrap();
        memory.upsert_kg_entity("socialsim", "project", "host", "Rust 中世纪社会模拟沙盒，玩家作为领主干预", 0.9).unwrap();
        memory.upsert_kg_entity("中世纪城堡", "external_topic", "external_web", "中世纪城堡的社会模拟结构", 0.9).unwrap();
        for i in 0..15 {
            memory.upsert_semantic_fact("own_opinion", &format!("随想{i}"), "窗边的苔藓很好看", 0.8, None).unwrap();
        }
        let bg = project_background(&memory, "在 Antigravity 审阅 socialsim 社会模拟的交接文档", &WorkstreamConfig::default());
        assert!(bg.contains("socialsim"), "{bg}");
        assert!(!bg.contains("城堡"), "{bg}");
    }
}
