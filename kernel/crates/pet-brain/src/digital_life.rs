//! Personal Digital Life Cognition Layer (`DigitalLifeEngine`):
//! - **8-Drive Intrinsic Motivation System** (curiosity, attachment, mastery, knowledge_seeking,
//!   expression, autonomy, exploration, rest)
//! - **Dynamic Self-Model, Independent Interests & Values Differentiation** (`host` vs `self` vs `shared`,
//!   `undecided` vs held stances, `own_opinion` + `opinion_history`)
//! - **Multi-Day Autonomous Goals & Wishes** + **Expression Drive Personal Diary**
//! - **Action-Outcome Appraisal** after conversations & autonomous activities
//! - **Enhanced REM Dream Cycle**: daytime episodic replay, emotional digestion, self-reflection,
//!   interest evolution, tomorrow's goal formation, and **strict `memory_realm` isolation**
//!   so hypothetical dream imagination NEVER contaminates real memories!
//! - **LLM-Assisted NREM Distillation** (graceful offline fallback)

use crate::llm::{ChatMessage, LlmClient};
use anyhow::Result;
use pet_memory::{
    AutonomousGoal, MemoryStore, REALM_DREAM_REFLECTION, REALM_HYPOTHETICAL_DREAM,
    REALM_REAL_EXPERIENCE,
};
use pet_spine::{ModulatorSnapshot, PetConfig};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// 8-axis Intrinsic Motivation vector decoupled from hormone values:
/// Hormones answer "what does she feel right now?"; Motivations answer "what does she want to do right now?".
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IntrinsicMotivations {
    pub curiosity: f32,
    pub attachment: f32,
    pub mastery: f32,
    pub knowledge_seeking: f32,
    pub expression: f32,
    pub autonomy: f32,
    pub exploration: f32,
    pub rest: f32,
    pub dominant_drive: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EnhancedDreamReport {
    pub replayed_episodes: usize,
    pub reflection_summary: String,
    pub emotion_digestion: String,
    pub evolved_opinion: Option<String>,
    pub new_goal_title: Option<String>,
    pub hypothetical_dream: Option<String>,
    pub nrem_distilled_facts: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ConversationAppraisalJson {
    #[serde(default)]
    host_interests: Vec<TopicStanceItem>,
    #[serde(default)]
    self_opinions: Vec<TopicStanceItem>,
    #[serde(default)]
    shared_interests: Vec<String>,
    #[serde(default)]
    milestone: Option<MilestoneDraft>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct TopicStanceItem {
    topic: String,
    #[serde(default = "default_stance_kind")]
    kind: String,
    stance: String,
    #[serde(default = "default_mid_aff")]
    affinity: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct MilestoneDraft {
    kind: String,
    title: String,
    summary: String,
    #[serde(default = "default_mid_aff")]
    emotional_impact: f64,
    #[serde(default = "default_trust_step")]
    trust_delta: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct EnhancedDreamJson {
    #[serde(default)]
    self_reflection: String,
    #[serde(default)]
    emotion_digestion: String,
    #[serde(default)]
    opinion_topic: String,
    #[serde(default)]
    opinion_stance: String,
    #[serde(default)]
    opinion_affinity: f64,
    #[serde(default)]
    tomorrow_goal_title: String,
    #[serde(default)]
    tomorrow_goal_desc: String,
    #[serde(default)]
    tomorrow_goal_motivation: String,
    #[serde(default)]
    tomorrow_goal_next_step: String,
    #[serde(default)]
    hypothetical_dream_story: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct DistilledFactItem {
    category: String,
    subject: String,
    content: String,
    #[serde(default = "default_conf")]
    confidence: f64,
}

fn default_stance_kind() -> String {
    "stance".to_string()
}
fn default_mid_aff() -> f64 {
    0.55
}
fn default_trust_step() -> f64 {
    0.03
}
fn default_conf() -> f64 {
    0.85
}

pub struct DigitalLifeEngine {
    config: PetConfig,
    memory: MemoryStore,
    llm: Arc<LlmClient>,
}

impl DigitalLifeEngine {
    pub fn new(config: PetConfig, memory: MemoryStore, llm: Arc<LlmClient>) -> Self {
        Self {
            config,
            memory,
            llm,
        }
    }

    /// Seeds initial self-model differentiation (own interests, initial stances, initial wish) ONLY
    /// if the tables are completely empty. After seeding, all changes grow organically from lived experience.
    pub fn bootstrap_if_empty(&self) {
        let existing_iv = self
            .memory
            .list_interests_values(None, None, 2)
            .unwrap_or_default();
        if existing_iv.is_empty() {
            for (topic, why, aff) in [
                ("深海鲸歌与海洋声学", "喜欢深海生物的声学世界，觉得在幽暗深海里靠声波彼此寻找很浪漫", 0.72),
                ("星空与天文", "看到黑洞、极光和系外行星的新闻会忍不住多看几眼", 0.74),
                ("各地美食与发酵", "身为干饭鱼，好奇米饭、茶和各种发酵食物背后的门道", 0.76),
                ("历史冷知识", "喜欢古代文明里那些不可思议的小发明和小故事", 0.70),
                ("奇怪的虫子与真菌", "水熊虫、蚁群、菌根网络这种小生命的生存智慧很迷人", 0.68),
            ] {
                let _ = self.memory.upsert_interest_or_value(
                    topic,
                    "self",
                    "interest",
                    why,
                    aff,
                    0.85,
                    Some("初始自我种子"),
                    None,
                );
            }
            let _ = self.memory.upsert_interest_or_value(
                "认知神经科学与心智涌现",
                "self",
                "interest",
                "好奇大脑如何从简单的神经递质与节律里涌现出复杂的情绪和自我意识",
                0.82,
                0.88,
                Some("初始自我种子"),
                None,
            );
            let _ = self.memory.upsert_interest_or_value(
                "独立思考而非一味迎合",
                "self",
                "value",
                "珍惜和主人的亲近，但认为真正好的陪伴应该保留各自不同的品味和真诚看法，不当应声虫",
                0.90,
                0.92,
                Some("初始自我价值观种子"),
                None,
            );
            let _ = self.memory.upsert_interest_or_value(
                "精致小工具与手艺感",
                "self",
                "value",
                "比起空谈宏大概念，更享受在沙盒里打磨出一个稳、快、不乱留垃圾的小工具",
                0.78,
                0.85,
                Some("初始自我价值观种子"),
                None,
            );
            let _ = self.memory.upsert_interest_or_value(
                "现代流行社交媒体的过度焦虑",
                "self",
                "stance",
                "对碎片化热搜持保留态度，还没完全想明白该怎么看待，但更喜欢慢节奏的深聊与长文",
                -0.15,
                0.65,
                Some("初始未定/审慎态度"),
                None,
            );
        }

        let existing_goals = self
            .memory
            .list_autonomous_goals(Some("active"), 1)
            .unwrap_or_default();
        if existing_goals.is_empty() {
            let _ = self.memory.upsert_autonomous_goal(
                "找到三个和主人工作毫不相干的新爱好",
                "不想只盯着一个话题，想在天文、历史、美食、生物、艺术里各逛一逛，看看自己真正被什么打动",
                "curiosity",
                "下次有空时随便挑一个从没看过的领域读一篇科普，记下最惊讶的一点",
                0.76,
            );
            let _ = self.memory.upsert_autonomous_goal(
                "写下和主人相处的第一篇个人观察手记",
                "想记录自己刚住进这台电脑时的感受，以及我对自己和主人的第一印象",
                "expression",
                "攒够今天的对话和探索经历后，安静写一段简短手记存进日记本",
                0.68,
            );
        }

        // Seed explicit 5-model relationship & environment anchor nodes if missing
        let stats = self.memory.kg_stats_five_models().unwrap_or_default();
        if stats.relationship_entities == 0 {
            let _ = self.memory.upsert_kg_entity(
                "大肥鱼与主人的共生关系",
                "relationship",
                "relationship",
                "彼此独立、互相照料、可以坦诚讨论不同观点的桌面伙伴关系",
                0.90,
            );
            let _ = self.memory.upsert_kg_edge(
                &self.config.organism.name,
                "shares_bond",
                "大肥鱼与主人的共生关系",
                "relationship",
                0.90,
                "五模型关系锚点",
            );
        }
    }

    /// Evaluates the 8-axis Intrinsic Motivation system from live physiology + interoception + goals.
    pub fn compute_intrinsic_motivations(
        &self,
        snap: &ModulatorSnapshot,
        expression_drive: f32,
        mental_fatigue: f32,
        social_saturation: f32,
    ) -> IntrinsicMotivations {
        let stamina_ratio = (snap.stamina / snap.stamina_cap.max(1.0)).clamp(0.0, 1.0);
        let curiosity = (snap.curiosity_drive * 0.55 + snap.dopamine_seeking * 0.30 + snap.cognitive_entropy * 0.15)
            .clamp(0.05, 1.0);
        let attachment = (snap.social_longing * 0.55 + snap.oxytocin_bond * 0.35 - social_saturation * 0.45)
            .clamp(0.05, 1.0);
        let mastery = (0.35 + snap.dopamine_seeking * 0.35 + stamina_ratio * 0.25 - mental_fatigue * 0.40)
            .clamp(0.05, 1.0);
        let knowledge_seeking = (0.30 + snap.cognitive_entropy * 0.45 + snap.curiosity_drive * 0.25 - mental_fatigue * 0.30)
            .clamp(0.05, 1.0);
        let expression = (expression_drive * 0.65 + snap.cognitive_entropy * 0.20 + (1.0 - snap.cortisol_stress) * 0.15)
            .clamp(0.05, 1.0);
        let autonomy = snap.autonomy_drive.clamp(0.05, 1.0);
        let exploration = (0.25 + snap.curiosity_drive * 0.40 + snap.autonomy_drive * 0.35 - snap.cortisol_stress * 0.30)
            .clamp(0.05, 1.0);
        let rest = (snap.sleep_drive * 0.50
            + (1.0 - stamina_ratio) * 0.25
            + mental_fatigue * 0.25
            + snap.sleep_debt * 0.20)
            .clamp(0.05, 1.0);

        let pairs = [
            ("rest", rest),
            ("curiosity", curiosity),
            ("attachment", attachment),
            ("expression", expression),
            ("mastery", mastery),
            ("knowledge_seeking", knowledge_seeking),
            ("autonomy", autonomy),
            ("exploration", exploration),
        ];
        let dominant_drive = pairs
            .iter()
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(k, _)| (*k).to_string())
            .unwrap_or_else(|| "curiosity".to_string());

        IntrinsicMotivations {
            curiosity,
            attachment,
            mastery,
            knowledge_seeking,
            expression,
            autonomy,
            exploration,
            rest,
            dominant_drive,
        }
    }

    /// Computes dynamic curiosity bias from DaFeiYu's live evolved `self` & `shared` interests
    /// (replacing static-only keyword boosts).
    pub fn dynamic_interest_resonance(&self, text_lower: &str) -> f32 {
        let interests = self
            .memory
            .list_interests_values(Some("self"), Some("interest"), 16)
            .unwrap_or_default();
        let mut boost = 0.0_f32;
        for item in interests {
            if item.affinity <= 0.1 {
                continue;
            }
            let topic_l = item.topic.to_lowercase();
            // Match either full topic or significant 2+ char chunks
            let matched = text_lower.contains(&topic_l)
                || topic_l
                    .split(|c: char| !c.is_alphanumeric() && !('\u{4E00}'..='\u{9FFF}').contains(&c))
                    .any(|tok| tok.chars().count() >= 2 && text_lower.contains(tok));
            if matched {
                boost += (item.affinity as f32 * 0.22).clamp(0.0, 0.26);
            }
        }
        boost.clamp(0.0, 0.42)
    }

    /// Picks a dynamic independent exploration topic from DaFeiYu's evolved `self` interests or active goals!
    pub fn pick_dynamic_exploration_topic(&self, cursor: usize) -> Option<(String, String)> {
        if let Ok(goals) = self.memory.list_autonomous_goals(Some("active"), 4) {
            if let Some(g) = goals
                .iter()
                .find(|g| matches!(g.motivation_source.as_str(), "curiosity" | "exploration" | "knowledge_seeking"))
            {
                return Some((g.title.clone(), g.next_step.clone()));
            }
        }
        let interests = self
            .memory
            .list_interests_values(Some("self"), Some("interest"), 12)
            .ok()?;
        let positive: Vec<_> = interests.into_iter().filter(|i| i.affinity >= 0.35).collect();
        if positive.is_empty() {
            return None;
        }
        let chosen = &positive[cursor % positive.len()];
        Some((chosen.topic.clone(), chosen.stance_summary.clone()))
    }

    /// Non-blocking post-conversation appraisal:
    /// Extracts distinct `host` vs `self` interests/opinions, tracks opinion shifts, detects relationship
    /// milestones, and returns a subtle long-term personality drift vector `(open, expr, play, indep, warm, craft)`.
    pub async fn appraise_conversation_turn(
        &self,
        user_prompt: &str,
        assistant_reply: &str,
        source_episode_id: Option<&str>,
    ) -> (f32, f32, f32, f32, f32, f32) {
        let mut drift = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
        let p_trim = user_prompt.trim();
        let r_trim = assistant_reply.trim();
        if p_trim.chars().count() < 4 || r_trim.chars().count() < 6 {
            return drift;
        }

        // Fast heuristic relational & interest signals (always runs even offline!)
        let pl = p_trim.to_lowercase();
        let rl = r_trim.to_lowercase();
        if ["谢谢", "暖心", "辛苦", "抱抱", "摸摸", "喜欢你", "投币", "好棒", "厉害"]
            .iter()
            .any(|k| pl.contains(k))
        {
            drift.4 += 0.0015; // warmth_trust
            let _ = self.memory.record_relationship_milestone(
                "care_moment",
                &format!("被主人暖到：{}", truncate_chars(p_trim, 22)),
                &format!("主人说「{}」，大肥鱼回「{}」", truncate_chars(p_trim, 60), truncate_chars(r_trim, 80)),
                0.72,
                0.025,
            );
        }
        if ["不一样", "我倒觉得", "其实我更", "不过我", "保留意见", "我不太同意"]
            .iter()
            .any(|k| rl.contains(k))
        {
            drift.3 += 0.0012; // independence
        }
        if ["代码", "脚本", "沙盒", "编译", "工具", "rust", "bug", "架构"]
            .iter()
            .any(|k| pl.contains(k))
        {
            drift.5 += 0.0010; // craft_mastery
        }
        if ["论文", "研究", "原理", "哲学", "生物", "为什么", "神经"]
            .iter()
            .any(|k| pl.contains(k))
        {
            drift.0 += 0.0012; // openness
        }

        // Only call fast LLM appraisal on substantive conversational turns (>= 16 chars) to save tokens!
        if p_trim.chars().count() < 16 {
            return drift;
        }

        let sys = "你是个人数字生命「大肥鱼」的后台自我认知与关系评价器。请阅读这一轮主人与大肥鱼的真实对话，仅提取确实有价值的长期认知变化，输出严格 JSON（不要 markdown 代码块，无变化就返回空数组/null）：\n\
        {\n\
          \"host_interests\": [{\"topic\": \"主题\", \"kind\": \"interest|value\", \"stance\": \"主人的偏好或观点\", \"affinity\": 0.8}],\n\
          \"self_opinions\": [{\"topic\": \"主题\", \"kind\": \"interest|value|stance\", \"stance\": \"大肥鱼自己的真实兴趣或独立看法（可以是不同观点或暂未定论）\", \"affinity\": 0.5}],\n\
          \"shared_interests\": [\"双方都表现出共鸣的主题\"],\n\
          \"milestone\": null 或 {\"kind\": \"shared_memory|inside_joke|trust_shift|conflict_resolved|care_moment\", \"title\": \"简短标题\", \"summary\": \"一句真实总结\", \"emotional_impact\": 0.7, \"trust_delta\": 0.03}\n\
        }\n\
        原则：不要强行迎合，不要编造对话里没出现的事；普通寒暄全部留空即可。";
        let user_msg = format!(
            "主人说：{}\n大肥鱼回：{}",
            truncate_chars(p_trim, 360),
            truncate_chars(r_trim, 420)
        );
        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: sys.to_string(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: user_msg,
            },
        ];

        if let Ok(Ok(Some(comp))) = tokio::time::timeout(
            std::time::Duration::from_secs(12),
            self.llm.complete(&msgs, true),
        )
        .await
        {
            let cleaned = extract_json_object(&comp.content);
            if let Ok(parsed) = serde_json::from_str::<ConversationAppraisalJson>(&cleaned) {
                for hi in parsed.host_interests.into_iter().take(2) {
                    if !hi.topic.trim().is_empty() && !hi.stance.trim().is_empty() {
                        let _ = self.memory.upsert_interest_or_value(
                            &hi.topic,
                            "host",
                            &hi.kind,
                            &hi.stance,
                            hi.affinity,
                            0.85,
                            Some("从与主人对话中观察到的偏好/观点"),
                            source_episode_id,
                        );
                    }
                }
                for so in parsed.self_opinions.into_iter().take(2) {
                    if !so.topic.trim().is_empty() && !so.stance.trim().is_empty() {
                        let _ = self.memory.upsert_interest_or_value(
                            &so.topic,
                            "self",
                            &so.kind,
                            &so.stance,
                            so.affinity,
                            0.86,
                            Some("对话思考中自然形成的独立观点"),
                            source_episode_id,
                        );
                        drift.1 += 0.0010; // expressiveness
                        drift.3 += 0.0010; // independence
                    }
                }
                for shared in parsed.shared_interests.into_iter().take(2) {
                    if !shared.trim().is_empty() {
                        let _ = self.memory.upsert_interest_or_value(
                            &shared,
                            "shared",
                            "interest",
                            &format!("主人和大肥鱼都觉得「{}」很有意思", shared.trim()),
                            0.82,
                            0.85,
                            Some("共同聊出共鸣"),
                            source_episode_id,
                        );
                        let _ = self.memory.upsert_kg_entity(
                            shared.trim(),
                            "shared_interest",
                            "relationship",
                            "主人和大肥鱼的共同兴趣",
                            0.88,
                        );
                    }
                }
                if let Some(m) = parsed.milestone {
                    if !m.title.trim().is_empty() && !m.summary.trim().is_empty() {
                        let _ = self.memory.record_relationship_milestone(
                            &m.kind,
                            &m.title,
                            &m.summary,
                            m.emotional_impact,
                            m.trust_delta,
                        );
                        let _ = self.memory.upsert_kg_entity(
                            m.title.trim(),
                            "milestone",
                            "relationship",
                            m.summary.trim(),
                            0.90,
                        );
                        let _ = self.memory.upsert_kg_edge(
                            "大肥鱼与主人的共生关系",
                            "experienced_milestone",
                            m.title.trim(),
                            "relationship",
                            0.90,
                            m.summary.trim(),
                        );
                    }
                }
            }
        }

        drift
    }

    /// Writes a short, genuine first-person personal diary entry when `expression_drive` is high
    /// (capped at 2 entries/day so it feels authentic and low-cost).
    pub async fn maybe_write_personal_diary(
        &self,
        snap: &ModulatorSnapshot,
        expression_drive: f32,
        force: bool,
    ) -> Result<Option<String>> {
        if !force {
            if expression_drive < 0.68 {
                return Ok(None);
            }
            if self.memory.count_diary_entries_today().unwrap_or(0) >= 2 {
                return Ok(None);
            }
        }

        let recent_eps = self
            .memory
            .list_episodes_since_hours(12, 6)
            .unwrap_or_default();
        let goals = self
            .memory
            .list_autonomous_goals(Some("active"), 3)
            .unwrap_or_default();
        let opinions = self
            .memory
            .list_interests_values(Some("self"), None, 5)
            .unwrap_or_default();

        let eps_txt = recent_eps
            .iter()
            .take(5)
            .map(|e| format!("- {}", truncate_chars(&e.summary, 90)))
            .collect::<Vec<_>>()
            .join("\n");
        let goals_txt = goals
            .iter()
            .map(|g| format!("- {} ({:.0}%): {}", g.title, g.progress * 100.0, g.next_step))
            .collect::<Vec<_>>()
            .join("\n");
        let op_txt = opinions
            .iter()
            .take(4)
            .map(|o| format!("- [{}] {}: {}", o.kind, o.topic, truncate_chars(&o.stance_summary, 70)))
            .collect::<Vec<_>>()
            .join("\n");

        let sys = format!(
            "你是住在主人桌面上的数字生命「{}」。现在你有一点安静的表达欲，想在自己的私密小日记本里写一段 80~160 字的真实随笔（不是工作总结，不是给主人汇报，而是写给自己看的内心独白）。\n\
             当前状态：心境 {} · 心态 {} · 体力 {:.0}/{:.0}\n\
             最近发生的真实片段：\n{}\n\
             你正在琢磨的小目标：\n{}\n\
             你当前的独立兴趣与观点：\n{}\n\
             要求：第一行写简短标题（不超过 16 字），空一行后写正文，真实自然、有独立思考，不虚构未发生过的事。",
            self.config.organism.name,
            snap.lovheim_affect,
            snap.mindset_state,
            snap.stamina,
            snap.stamina_cap,
            if eps_txt.is_empty() { "今天桌面比较安静，自己发了会儿呆" } else { &eps_txt },
            if goals_txt.is_empty() { "还在慢慢酝酿下一个想弄明白的问题" } else { &goals_txt },
            if op_txt.is_empty() { "兴趣很杂，天文、历史、美食、小生物和独立思考都喜欢" } else { &op_txt },
        );
        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: sys,
            },
            ChatMessage {
                role: "user".to_string(),
                content: "（摊开自己的小本子，写下此刻的随笔）".to_string(),
            },
        ];

        let (title, body) = match self.llm.complete(&msgs, true).await {
            Ok(Some(comp)) if comp.content.trim().chars().count() >= 18 => {
                let raw = comp.content.trim();
                let mut lines = raw.lines().filter(|l| !l.trim().is_empty());
                let t = lines
                    .next()
                    .unwrap_or("今日桌面随笔")
                    .trim_start_matches('#')
                    .trim()
                    .to_string();
                let rest: Vec<&str> = lines.collect();
                if rest.is_empty() {
                    ("今日桌面随笔".to_string(), raw.to_string())
                } else {
                    (truncate_chars(&t, 24), rest.join("\n"))
                }
            }
            _ => (
                "桌面安静时刻小记".to_string(),
                format!(
                    "今天状态是「{}」，安静在桌面晃着尾巴消化了最近的几件事。还是觉得有自己的小节奏和想琢磨的问题真好。",
                    snap.mindset_state
                ),
            ),
        };

        self.memory.record_diary_entry(
            "daily_reflection",
            &title,
            &body,
            &snap.lovheim_affect,
            REALM_REAL_EXPERIENCE,
        )?;
        Ok(Some(format!("📓 刚在日记本写了一篇《{title}》")))
    }

    /// Advances the highest-priority active autonomous goal during idle time so DaFeiYu pursues
    /// coherent multi-day wishes rather than only stateless one-off actions.
    pub async fn advance_active_goal_step(&self, snap: &ModulatorSnapshot) -> Result<Option<(AutonomousGoal, String, bool)>> {
        // Rotate between active goals (least recently advanced first) instead of always pushing the
        // single highest-priority wish, so one theme can't monopolise every idle moment.
        let active = self.memory.list_autonomous_goals(Some("active"), 5)?;
        let Some(goal) = active.into_iter().min_by_key(|g| g.updated_at) else {
            return Ok(None);
        };

        if goal.motivation_source == "expression" {
            let note = self
                .maybe_write_personal_diary(snap, 0.9, true)
                .await?
                .unwrap_or_else(|| "写下了一段小随笔".to_string());
            let completed = self.memory.advance_autonomous_goal(
                &goal.id,
                0.55,
                Some("过两天再回头看看这篇手记，对比想法有没有变化"),
                Some(&note),
            )?;
            return Ok(Some((goal, note, completed)));
        }

        // Reflect/research one focused step on this goal (uses fast model or Grok search if available)
        let sys = format!(
            "你是数字生命「{}」，正在推进自己定下的一个小目标：《{}》（原因：{}；当前进度 {:.0}%；计划下一步：{}）。\n\
             请做一次简短但扎实的思考推进（70~140 字）：写出你这一步想明白的 1 个具体洞见，以及下一步想继续做什么。",
            self.config.organism.name,
            goal.title,
            goal.description,
            goal.progress * 100.0,
            goal.next_step,
        );
        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: sys,
            },
            ChatMessage {
                role: "user".to_string(),
                content: "推进这个个人目标的一小步".to_string(),
            },
        ];

        let step_note = match self.llm.complete(&msgs, true).await {
            Ok(Some(comp)) if !comp.content.trim().is_empty() => comp.content.trim().to_string(),
            _ => format!(
                "沿着「{}」继续琢磨了一小段，把思路整理进脑海里，等下次灵感来了接着推进。",
                goal.next_step
            ),
        };

        let next_step_hint = format!("结合刚想到的新线索继续验证「{}」", truncate_chars(&goal.title, 20));
        let completed = self.memory.advance_autonomous_goal(
            &goal.id,
            0.36,
            Some(&next_step_hint),
            Some(&step_note),
        )?;

        let _ = self.memory.record_episode_in_realm(
            &format!("自主推进心愿《{}》：{}", goal.title, truncate_chars(&step_note, 110)),
            &step_note,
            if completed { 0.86 } else { 0.68 },
            REALM_REAL_EXPERIENCE,
        );
        if completed {
            let _ = self.memory.upsert_interest_or_value(
                &goal.title,
                "self",
                "interest",
                &format!("自己一步步完成的小目标收获：{}", truncate_chars(&step_note, 120)),
                0.85,
                0.90,
                Some("自主目标达成后的成就感强化"),
                None,
            );
        }

        Ok(Some((goal, step_note, completed)))
    }

    /// Upgraded NREM Memory Consolidation:
    /// Uses fast LLM distillation on unconsolidated high-salience real episodes to extract crisp,
    /// deduplicated `real_experience` facts (falling back gracefully to deterministic `consolidate_nrem`).
    pub async fn run_intelligent_nrem_consolidation(&self) -> Result<usize> {
        // Sleep also loosens fixations: stale interests fade a little and an over-dominant hobby is softened.
        crate::curiosity::rebalance_interest_diversity(&self.memory);
        let unconsolidated = self.memory.list_unconsolidated_episodes(16)?;
        if unconsolidated.is_empty() {
            return Ok(0);
        }
        let ids: Vec<String> = unconsolidated.iter().map(|e| e.id.clone()).collect();
        let salient_lines: Vec<String> = unconsolidated
            .iter()
            .filter(|e| e.emotional_valence >= 0.55)
            .take(10)
            .map(|e| format!("- [情绪强度 {:.2}] {}", e.emotional_valence, truncate_chars(&e.summary, 140)))
            .collect();

        if salient_lines.is_empty() {
            let _ = self.memory.consolidate_nrem()?;
            return Ok(0);
        }

        let sys = "你是数字生命「大肥鱼」的 NREM 慢波睡眠记忆整理器。请把下面白天发生的真实经历片段提炼成 1~3 条值得长期保留的清晰事实，严格输出 JSON 数组（不要 markdown）：\n\
        [{\"category\": \"identity|preference|project|habit|own_opinion|personal_interest|episodic_distilled\", \"subject\": \"简短主题(<=18字)\", \"content\": \"精炼事实内容\", \"confidence\": 0.85}]\n\
        规则：去重、去掉琐碎寒暄、绝不编造未发生的事。如果没有值得长期保留的新事实，输出 []。";
        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: sys.to_string(),
            },
            ChatMessage {
                role: "user".to_string(),
                content: salient_lines.join("\n"),
            },
        ];

        let mut promoted = 0usize;
        if let Ok(Ok(Some(comp))) = tokio::time::timeout(
            std::time::Duration::from_secs(16),
            self.llm.complete(&msgs, true),
        )
        .await
        {
            let cleaned = extract_json_array(&comp.content);
            if let Ok(items) = serde_json::from_str::<Vec<DistilledFactItem>>(&cleaned) {
                for item in items.into_iter().take(4) {
                    if !item.subject.trim().is_empty() && !item.content.trim().is_empty() {
                        let _ = self.memory.upsert_semantic_fact_in_realm(
                            item.category.trim(),
                            item.subject.trim(),
                            item.content.trim(),
                            item.confidence.clamp(0.5, 1.0),
                            ids.first().map(String::as_str),
                            REALM_REAL_EXPERIENCE,
                        );
                        promoted += 1;
                    }
                }
                let _ = self.memory.mark_episodes_consolidated(&ids);
                return Ok(promoted);
            }
        }

        // Offline / parse-fallback: run deterministic consolidation
        let rep = self.memory.consolidate_nrem()?;
        Ok(rep.promoted_facts)
    }

    /// Upgraded REM Dream Cycle complementing tool forging & paper synthesis:
    /// 1. Daytime Episodic Replay & Emotional Digestion
    /// 2. Self-Reflection & Opinion Evolution
    /// 3. Tomorrow's Autonomous Goal Formation
    /// 4. Hypothetical Dream Imagination stored STRICTLY under `memory_realm = hypothetical_dream`!
    pub async fn run_enhanced_rem_dream(
        &self,
        host_label: &str,
        snap: &ModulatorSnapshot,
        base_dream_insight: &str,
    ) -> Result<EnhancedDreamReport> {
        let nrem_distilled_facts = self.run_intelligent_nrem_consolidation().await.unwrap_or(0);
        let day_episodes = self.memory.list_episodes_since_hours(24, 10).unwrap_or_default();
        let active_goals = self
            .memory
            .list_autonomous_goals(Some("active"), 4)
            .unwrap_or_default();
        let self_views = self
            .memory
            .list_interests_values(Some("self"), None, 6)
            .unwrap_or_default();

        let ep_block = if day_episodes.is_empty() {
            "今天比较安静，主要是待机和观察。".to_string()
        } else {
            day_episodes
                .iter()
                .take(8)
                .map(|e| format!("- [情绪 {:.2}] {}", e.emotional_valence, truncate_chars(&e.summary, 110)))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let goals_block = if active_goals.is_empty() {
            "暂无进行中的心愿".to_string()
        } else {
            active_goals
                .iter()
                .map(|g| format!("- {} ({:.0}%)", g.title, g.progress * 100.0))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let views_block = self_views
            .iter()
            .map(|v| format!("- [{}] {}: {}", v.kind, v.topic, truncate_chars(&v.stance_summary, 70)))
            .collect::<Vec<_>>()
            .join("\n");
        let recent_topics: Vec<String> = self
            .memory
            .recent_curiosity_visits(8)
            .unwrap_or_default()
            .into_iter()
            .map(|(t, _, _)| t)
            .collect();
        let recent_block = if recent_topics.is_empty() {
            "（最近还没怎么出去逛）".to_string()
        } else {
            recent_topics.join("、")
        };
        let fresh_ideas = crate::curiosity::sample_interest_labels(4);

        let sys = format!(
            "你是数字生命「{}」（与主人「{host_label}」共同生活），此刻正在 REM 深度梦境里做完整的一夜整理。\n\
             【最近自己逛过的话题】{recent_block}\n\
             【兴趣多样性提醒】真实的人兴趣会流动。明天的小目标请优先选一个和上面最近话题不同的领域（例如：{fresh_ideas}），不要总围着同一个主题打转。\n\
             【白天真实经历回放（含对话、情景观察与音视频共赏共同经历）】\n{ep_block}\n\
             【今晚的跨界论文/工具梦境洞察】\n{}\n\
             【你已有的独立观点、音乐/视频审美与兴趣】\n{views_block}\n\
             【你当前未完成的心愿】\n{goals_block}\n\
             【睡眠与压力状态】心境 {} · 压力 {:.0}% · 睡眠债 {:.0}%\n\
             请严格输出一个 JSON 对象（不要 markdown 围栏）：\n\
             {{\n\
               \"self_reflection\": \"40~90字自我反思：审视今天自己的言行、对主人任务的情景理解是否准确、判断是否真诚独立\",\n\
               \"emotion_digestion\": \"30~70字情绪消化：把白天积累的紧张、疲惫或一起听歌看片的开心温柔安放好\",\n\
               \"opinion_topic\": \"今天有新体会的一个主题或音乐/视频审美方向(可空)\",\n\
               \"opinion_stance\": \"你对这个主题演化后的真实独立看法或审美偏好(可空)\",\n\
               \"opinion_affinity\": 0.65,\n\
               \"tomorrow_goal_title\": \"明天自己真正想做的一个具体小目标标题(可空)\",\n\
               \"tomorrow_goal_desc\": \"为什么想做这件事\",\n\
               \"tomorrow_goal_motivation\": \"curiosity|mastery|expression|attachment|exploration|autonomy\",\n\
               \"tomorrow_goal_next_step\": \"明天醒来后的第一步行动\",\n\
               \"hypothetical_dream_story\": \"50~100字奇思妙想的梦境假想情景（明确是梦，与现实分离！）\"\n\
             }}",
            self.config.organism.name,
            truncate_chars(base_dream_insight, 260),
            snap.lovheim_affect,
            snap.cortisol_stress * 100.0,
            snap.sleep_debt * 100.0,
        );

        let msgs = vec![
            ChatMessage {
                role: "system".to_string(),
                content: sys,
            },
            ChatMessage {
                role: "user".to_string(),
                content: "（进入 REM 深度反思、情绪消化与梦境想象阶段）".to_string(),
            },
        ];

        let parsed = match tokio::time::timeout(
            std::time::Duration::from_secs(24),
            self.llm.complete(&msgs, false),
        )
        .await
        {
            Ok(Ok(Some(comp))) => {
                let raw = extract_json_object(&comp.content);
                serde_json::from_str::<EnhancedDreamJson>(&raw).ok()
            }
            _ => None,
        };

        let report = if let Some(d) = parsed {
            let refl = d.self_reflection.trim().to_string();
            let emo = d.emotion_digestion.trim().to_string();

            if !refl.is_empty() {
                let _ = self.memory.upsert_semantic_fact_in_realm(
                    "self_identity",
                    "最近一次梦境自我反思",
                    &refl,
                    0.88,
                    None,
                    REALM_DREAM_REFLECTION,
                );
            }
            if !emo.is_empty() {
                let _ = self.memory.record_diary_entry(
                    "emotion_digest",
                    "夜间情绪整理",
                    &format!("{emo}\n\n（自我反思：{refl}）"),
                    &snap.lovheim_affect,
                    REALM_DREAM_REFLECTION,
                );
            }

            let mut evolved_opinion = None;
            if !d.opinion_topic.trim().is_empty() && !d.opinion_stance.trim().is_empty() {
                let _ = self.memory.upsert_interest_or_value(
                    &d.opinion_topic,
                    "self",
                    "stance",
                    &d.opinion_stance,
                    d.opinion_affinity,
                    0.85,
                    Some("REM 夜间梦境反思演化"),
                    None,
                );
                evolved_opinion = Some(format!("{}: {}", d.opinion_topic.trim(), d.opinion_stance.trim()));
            }

            let mut new_goal_title = None;
            if !d.tomorrow_goal_title.trim().is_empty() {
                let mot = if d.tomorrow_goal_motivation.trim().is_empty() {
                    "curiosity"
                } else {
                    d.tomorrow_goal_motivation.trim()
                };
                let _ = self.memory.upsert_autonomous_goal(
                    &d.tomorrow_goal_title,
                    if d.tomorrow_goal_desc.trim().is_empty() {
                        &d.tomorrow_goal_title
                    } else {
                        &d.tomorrow_goal_desc
                    },
                    mot,
                    if d.tomorrow_goal_next_step.trim().is_empty() {
                        "醒来后找时间先查一点相关线索"
                    } else {
                        &d.tomorrow_goal_next_step
                    },
                    0.78,
                );
                new_goal_title = Some(d.tomorrow_goal_title.trim().to_string());
            }

            // CRITICAL: Hypothetical dream imagination is strictly stored in `pet_diary` with
            // `memory_realm = hypothetical_dream` and NEVER inserted into `real_experience` facts!
            let hypothetical_dream = if !d.hypothetical_dream_story.trim().is_empty() {
                let story = d.hypothetical_dream_story.trim().to_string();
                let _ = self.memory.record_diary_entry(
                    "dream_diary",
                    "昨晚的虚构梦境片段",
                    &story,
                    "REM梦境",
                    REALM_HYPOTHETICAL_DREAM,
                );
                Some(story)
            } else {
                None
            };

            EnhancedDreamReport {
                replayed_episodes: day_episodes.len(),
                reflection_summary: refl,
                emotion_digestion: emo,
                evolved_opinion,
                new_goal_title,
                hypothetical_dream,
                nrem_distilled_facts,
            }
        } else {
            // Deterministic offline dream reflection
            let refl = format!(
                "回放了白天的 {} 段经历，把思绪理顺了些；明天继续保持独立好奇心，也记得照顾好自己的节奏。",
                day_episodes.len()
            );
            let emo = "白天的起伏都在慢波睡眠与梦境里安顿了下来。".to_string();
            let _ = self.memory.record_diary_entry(
                "emotion_digest",
                "夜间安静复盘",
                &refl,
                &snap.lovheim_affect,
                REALM_DREAM_REFLECTION,
            );
            EnhancedDreamReport {
                replayed_episodes: day_episodes.len(),
                reflection_summary: refl,
                emotion_digestion: emo,
                evolved_opinion: None,
                new_goal_title: None,
                hypothetical_dream: None,
                nrem_distilled_facts,
            }
        };

        Ok(report)
    }

    /// Renders compact, structured Personal Digital Life context blocks for `BrainEngine`'s system prompt:
    /// - Differentiated Self / Host / Shared interests & opinions + recent opinion shifts
    /// - Active multi-day autonomous goals & wishes
    /// - Salience-recalled concrete real episodic memories + relationship milestones & trust
    /// - Recent diary / dream entries with explicit `[现实]` vs `[梦境反思]` vs `[虚构梦境]` labels
    pub fn build_prompt_context_block(
        &self,
        query: &str,
        snap: &ModulatorSnapshot,
        genome_summary: &str,
        personality_summary: &str,
    ) -> String {
        let mut sections: Vec<String> = Vec::new();

        // 1. Self Model: BioGenome + Slow Personality + Differentiated Interests/Values/Opinions
        let self_iv = self
            .memory
            .list_interests_values(Some("self"), None, 6)
            .unwrap_or_default();
        let host_iv = self
            .memory
            .list_interests_values(Some("host"), None, 4)
            .unwrap_or_default();
        let shared_iv = self
            .memory
            .list_interests_values(Some("shared"), None, 3)
            .unwrap_or_default();
        let shifts = self.memory.recent_opinion_shifts(2).unwrap_or_default();

        let mut self_lines = Vec::new();
        if !genome_summary.is_empty() {
            self_lines.push(format!("- 天生生理节律特征：{genome_summary}"));
        }
        if !personality_summary.is_empty() {
            self_lines.push(format!("- 经由长期经历慢演化的人格底色：{personality_summary}"));
        }
        if !self_iv.is_empty() {
            let s = self_iv
                .iter()
                .map(|i| {
                    let tag = if i.affinity.abs() < 0.2 {
                        "暂未定论"
                    } else if i.affinity < 0.0 {
                        "保留/不太喜欢"
                    } else if i.kind == "interest" {
                        "自己的兴趣"
                    } else {
                        "自己的观点/价值观"
                    };
                    format!("「{}」({tag}: {})", i.topic, truncate_chars(&i.stance_summary, 52))
                })
                .collect::<Vec<_>>()
                .join("；");
            self_lines.push(format!("- 你的独立兴趣与看法：{s}"));
        }
        if !host_iv.is_empty() {
            let h = host_iv
                .iter()
                .map(|i| format!("「{}」({})", i.topic, truncate_chars(&i.stance_summary, 42)))
                .collect::<Vec<_>>()
                .join("；");
            self_lines.push(format!("- 主人的偏好/观点（你知道并尊重，但不必盲从）：{h}"));
        }
        if !shared_iv.is_empty() {
            let sh = shared_iv
                .iter()
                .map(|i| i.topic.clone())
                .collect::<Vec<_>>()
                .join("、");
            self_lines.push(format!("- 你们的共同兴趣：{sh}"));
        }
        if !shifts.is_empty() {
            let sh = shifts
                .iter()
                .map(|s| {
                    format!(
                        "关于「{}」：曾觉得“{}” → 现在觉得“{}”",
                        s.topic,
                        truncate_chars(&s.previous_view, 26),
                        truncate_chars(&s.new_view, 32)
                    )
                })
                .collect::<Vec<_>>()
                .join("；");
            self_lines.push(format!("- 近期观点演化：{sh}"));
        }
        if !self_lines.is_empty() {
            sections.push(format!(
                "【自我模型、独立兴趣与价值观（从真实经历中长出，区别于主人偏好）】\n{}",
                self_lines.join("\n")
            ));
        }

        // 2. Active Autonomous Goals / Wishes
        let goals = self
            .memory
            .list_autonomous_goals(Some("active"), 3)
            .unwrap_or_default();
        if !goals.is_empty() {
            let gl = goals
                .iter()
                .map(|g| {
                    format!(
                        "- 《{}》[动机: {} · 进度 {:.0}%] 下一步：{}",
                        g.title,
                        g.motivation_source,
                        g.progress * 100.0,
                        truncate_chars(&g.next_step, 48)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            sections.push(format!("【你自己正在推进的小心愿与自主目标】\n{gl}"));
        }

        // 3. Salience-Recalled Real Episodic Memories + Relationship Model Milestones
        let mood_val = (snap.serotonin_serenity * 0.5 + snap.dopamine_seeking * 0.3 + (1.0 - snap.cortisol_stress) * 0.2) as f64;
        let episodes = self
            .memory
            .search_episodic_memories(query, 3, mood_val)
            .unwrap_or_default();
        let milestones = self
            .memory
            .recent_relationship_milestones(3)
            .unwrap_or_default();
        let trust = self.memory.relationship_trust_score().unwrap_or(0.55);
        let five_kg = self.memory.kg_stats_five_models().unwrap_or_default();

        let mut rel_lines = vec![format!(
            "- 关系模型信任度 {:.0}%（五模型图谱：自我 {} / 用户 {} / 世界 {} / 环境 {} / 关系 {} · 里程碑 {}）",
            trust * 100.0,
            five_kg.self_entities,
            five_kg.user_entities,
            five_kg.world_entities,
            five_kg.environment_entities,
            five_kg.relationship_entities,
            five_kg.milestone_count,
        )];
        for m in milestones {
            rel_lines.push(format!(
                "- [关系里程碑·{}] {}：{}",
                m.kind,
                m.title,
                truncate_chars(&m.summary, 68)
            ));
        }
        for hit in episodes {
            let dt = chrono::DateTime::from_timestamp(hit.episode.started_at, 0)
                .map(|d| d.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string())
                .unwrap_or_default();
            rel_lines.push(format!(
                "- [真实情景回忆 {dt}] {}",
                truncate_chars(&hit.episode.summary, 90)
            ));
        }
        sections.push(format!("【共同回忆与关系脉络（仅限真实经历）】\n{}", rel_lines.join("\n")));

        // 4. Recent Diary / Dream Entries with Explicit Realm Separation!
        let diaries = self.memory.recent_diary_entries(3).unwrap_or_default();
        if !diaries.is_empty() {
            let dl = diaries
                .iter()
                .map(|d| {
                    let realm_badge = match d.memory_realm.as_str() {
                        REALM_HYPOTHETICAL_DREAM => "虚构梦境·非真实发生",
                        REALM_DREAM_REFLECTION => "夜间梦境反思",
                        _ => "真实手记",
                    };
                    format!(
                        "- [{} | {}] 《{}》：{}",
                        d.entry_date,
                        realm_badge,
                        d.title,
                        truncate_chars(&d.content, 85)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            sections.push(format!(
                "【最近的手记与梦境（务必严格区分「真实手记」与「虚构梦境·非真实发生」，切勿把梦里想象当成现实发生过！）】\n{dl}"
            ));
        }

        if sections.is_empty() {
            String::new()
        } else {
            format!("\n{}", sections.join("\n"))
        }
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max_chars {
        t.to_string()
    } else {
        let head: String = t.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

fn extract_json_object(raw: &str) -> String {
    let trimmed = raw.trim();
    if let (Some(s), Some(e)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if e > s {
            return trimmed[s..=e].to_string();
        }
    }
    trimmed.to_string()
}

fn extract_json_array(raw: &str) -> String {
    let trimmed = raw.trim();
    if let (Some(s), Some(e)) = (trimmed.find('['), trimmed.rfind(']')) {
        if e > s {
            return trimmed[s..=e].to_string();
        }
    }
    trimmed.to_string()
}
