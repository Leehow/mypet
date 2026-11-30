//! TypeSafe Jev (System One) fast parallel closed-set reflex classifier for DaFeiYu.
//!
//! Mirrors `chatcoc/crates/coc-jev`:
//! - Endpoint: `https://api.typesafe.ai/v1/systemone`
//! - Model: `jev-1.13.0` (pinned by default; ~0.3s latency, ~$0.042/MTok)
//! - Sends all per-turn reflex decisions in ONE parallel JSON call:
//!   1. `complexity` (`quick_banter` vs `deep_reasoning`) -> fast Flash vs deep Grok routing
//!   2. `emotion` (sprite mood reaction in 0.3s before main LLM streams first token!)
//!   3. `intent` (`chat`, `host_profile_query`, `web_research`, `memory_save`, `status_check`)
//!   4. `sycophancy_risk` (Noul 0..1 -> Bowen Differentiation anti-mirroring prompt guard)
//!
//! Gracefully falls back to deterministic local heuristics when `JEV_API_KEY` is unset or on timeout.

use pet_spine::LlmConfig;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value as J};
use std::collections::BTreeMap;
use std::sync::RwLock;
use std::time::{Duration, Instant};

pub const DEFAULT_JEV_MODEL: &str = "jev-1.13.0";
pub const DEFAULT_JEV_ENDPOINT: &str = "https://api.typesafe.ai/v1/systemone";

#[derive(Clone, Debug)]
pub enum JevQuestion {
    Choice {
        instructions: J,
        options: Vec<(String, J)>,
    },
    Noul {
        instructions: J,
    },
    Score {
        instructions: J,
        levels: Vec<J>,
    },
}

impl JevQuestion {
    pub fn choice(
        instructions: impl Into<J>,
        options: impl IntoIterator<Item = (impl Into<String>, J)>,
    ) -> Self {
        Self::Choice {
            instructions: instructions.into(),
            options: options.into_iter().map(|(k, v)| (k.into(), v)).collect(),
        }
    }

    pub fn noul(instructions: impl Into<J>) -> Self {
        Self::Noul {
            instructions: instructions.into(),
        }
    }

    fn wire(&self) -> J {
        match self {
            Self::Choice {
                instructions,
                options,
            } => {
                let criteria: Map<String, J> = options.iter().cloned().collect();
                json!({ "type": "choice", "instructions": instructions, "criteria": criteria })
            }
            Self::Noul { instructions } => {
                json!({ "type": "noul", "instructions": instructions })
            }
            Self::Score {
                instructions,
                levels,
            } => {
                json!({ "type": "score", "instructions": instructions, "criteria": levels })
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum JevAnswer {
    Choice {
        choice: String,
        confidence: f64,
        probabilities: BTreeMap<String, f64>,
    },
    Noul(f64),
    Score {
        score: f64,
        confidence: f64,
    },
}

#[derive(Clone, Debug, Default)]
pub struct JevAnswers {
    pub answers: BTreeMap<String, JevAnswer>,
    pub latency_ms: u64,
    pub input_tokens: u64,
    pub model: String,
}

impl JevAnswers {
    pub fn noul(&self, id: &str) -> f64 {
        match self.answers.get(id) {
            Some(JevAnswer::Noul(p)) => *p,
            _ => 0.0,
        }
    }

    pub fn choice(&self, id: &str) -> Option<(&str, f64)> {
        match self.answers.get(id) {
            Some(JevAnswer::Choice {
                choice, confidence, ..
            }) => Some((choice, *confidence)),
            _ => None,
        }
    }
}

/// Output of DaFeiYu's System-1 reflex pass on an incoming user prompt.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JevTurnTriage {
    /// `"quick_banter"` -> route to fast non-thinking Flash; `"deep_reasoning"` -> deep Grok 4.7
    pub complexity: String,
    /// Immediate sprite emotion cue before main LLM streams
    pub instant_mood: String,
    /// High-level user intent
    pub intent: String,
    /// Host conversational energy/attunement: `"eager_to_chat" | "normal" | "brief_or_busy" | "wants_quiet"`
    pub engagement: String,
    /// Probability (0..1) that the prompt invites blind agreement/echoing rather than independent thought
    pub sycophancy_risk: f64,
    pub latency_ms: u64,
    pub used_remote_jev: bool,
}

#[derive(Clone, Debug)]
struct JevRuntimeConfig {
    api_key: String,
    model: String,
    endpoint: String,
}

pub struct JevClient {
    http: reqwest::Client,
    cfg: RwLock<JevRuntimeConfig>,
}

impl JevClient {
    pub fn from_llm_config(llm: &LlmConfig) -> Self {
        let http = reqwest::Client::builder()
            .pool_idle_timeout(Duration::from_secs(300))
            .tcp_keepalive(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            cfg: RwLock::new(resolve_runtime_cfg(llm, DEFAULT_JEV_ENDPOINT)),
        }
    }

    pub fn with_endpoint(self, endpoint: impl Into<String>) -> Self {
        self.cfg.write().unwrap().endpoint = endpoint.into();
        self
    }

    pub fn reload_from_llm_config(&self, llm: &LlmConfig) {
        let endpoint = self.cfg.read().unwrap().endpoint.clone();
        *self.cfg.write().unwrap() = resolve_runtime_cfg(llm, &endpoint);
    }

    pub fn is_ready(&self) -> bool {
        !self.cfg.read().unwrap().api_key.trim().is_empty()
    }

    pub fn model_name(&self) -> String {
        self.cfg.read().unwrap().model.clone()
    }

    /// Pre-warms TLS connection to TypeSafe Jev if configured.
    pub async fn warm(&self) {
        let (endpoint, ready) = {
            let g = self.cfg.read().unwrap();
            (g.endpoint.clone(), !g.api_key.trim().is_empty())
        };
        if ready {
            let _ = self
                .http
                .head(&endpoint)
                .timeout(Duration::from_secs(3))
                .send()
                .await;
        }
    }

    /// Sends a batch of closed-set System-1 questions in one parallel request.
    pub async fn ask(
        &self,
        state: &J,
        questions: &[(String, JevQuestion)],
        timeout: Duration,
    ) -> anyhow::Result<JevAnswers> {
        let cfg = self.cfg.read().unwrap().clone();
        if cfg.api_key.trim().is_empty() {
            anyhow::bail!("JEV_API_KEY not configured");
        }

        let qs: Map<String, J> = questions
            .iter()
            .map(|(id, q)| (id.clone(), q.wire()))
            .collect();
        let body = json!({
            "state": state,
            "model": cfg.model,
            "questions": qs,
        });

        let started = Instant::now();
        let resp = tokio::time::timeout(
            timeout,
            self.http
                .post(&cfg.endpoint)
                .bearer_auth(&cfg.api_key)
                .json(&body)
                .send(),
        )
        .await
        .map_err(|_| anyhow::anyhow!("Jev request timed out after {timeout:?}"))?
        .map_err(|e| anyhow::anyhow!("Jev transport error: {}", e.without_url()))?;

        if !resp.status().is_success() {
            anyhow::bail!("Jev HTTP {}", resp.status().as_u16());
        }

        let v: J = tokio::time::timeout(timeout, resp.json())
            .await
            .map_err(|_| anyhow::anyhow!("Jev json read timed out"))?
            .map_err(|e| anyhow::anyhow!("Jev json parse error: {}", e.without_url()))?;

        let obj = v["answers"]
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("Jev response missing answers object"))?;

        let mut answers = BTreeMap::new();
        for (id, a) in obj {
            let parsed = match a["type"].as_str() {
                Some("noul") => JevAnswer::Noul(a["noul"].as_f64().unwrap_or(0.0)),
                Some("choice") => JevAnswer::Choice {
                    choice: a["choice"].as_str().unwrap_or("").to_string(),
                    confidence: a["confidence"].as_f64().unwrap_or(0.0),
                    probabilities: a["probabilities"]
                        .as_object()
                        .map(|m| {
                            m.iter()
                                .filter_map(|(k, p)| p.as_f64().map(|val| (k.clone(), val)))
                                .collect()
                        })
                        .unwrap_or_default(),
                },
                Some("score") => JevAnswer::Score {
                    score: a["score"].as_f64().unwrap_or(0.0),
                    confidence: a["confidence"].as_f64().unwrap_or(0.0),
                },
                other => anyhow::bail!("Jev unknown answer type for {id}: {other:?}"),
            };
            answers.insert(id.clone(), parsed);
        }

        Ok(JevAnswers {
            answers,
            latency_ms: started.elapsed().as_millis() as u64,
            input_tokens: v["usage"]["input_tokens"].as_u64().unwrap_or(0),
            model: v["model"].as_str().unwrap_or(&cfg.model).to_string(),
        })
    }

    /// Runs DaFeiYu's System-1 reflex pass (~0.3s) in parallel before the System-2 LLM starts.
    /// Falls back cleanly to deterministic heuristics if Jev is unconfigured or slow (>1.4s).
    pub async fn triage_user_turn(
        &self,
        prompt: &str,
        lovheim_affect: &str,
        autonomy_drive: f32,
    ) -> JevTurnTriage {
        if !self.is_ready() {
            return heuristic_triage(prompt);
        }

        let state = json!({
            "user_message": prompt,
            "pet_affect": lovheim_affect,
            "autonomy_drive": (autonomy_drive * 100.0).round() / 100.0,
        });

        let questions = vec![
            (
                "complexity".to_string(),
                JevQuestion::choice(
                    "Does this user message only need a quick playful desktop-pet reply, or deep technical/analytical reasoning?",
                    [
                        (
                            "quick_banter",
                            json!("Short greeting, casual chat, mood check, simple question, feeding, or playful banter"),
                        ),
                        (
                            "deep_reasoning",
                            json!("Architecture design, code debugging, multi-step analysis, psychology/research explanation, or long synthesis"),
                        ),
                    ],
                ),
            ),
            (
                "emotion".to_string(),
                JevQuestion::choice(
                    "Pick the best immediate expression category (out of 10 rich moods) for DaFeiYu reacting to this message.",
                    [
                        ("joy", json!("Upbeat, cheerful, laughing, celebrating, greeting")),
                        ("affection", json!("Warm, affectionate, comforting, headpats, missing each other, loving")),
                        ("grumpy", json!("Teased, scolded, annoyed, jealous, pouty, sassy tsundere")),
                        ("curiosity", json!("Wondering, detective mode, browsing, asking what's happening, taking notes")),
                        ("science", json!("Biology, Cryo-ET microscopy, papers, DNA, Rust/Swift code, knowledge graph, forging tools")),
                        ("foodie", json!("Rice bowl, hungry, coffee, hot cocoa, snacks, eating")),
                        ("sleepy", json!("Sleepy, yawning, late night, nap, dreaming, waking up")),
                        ("shy", json!("Blushing, flustered, startled, embarrassed, apologetic, dizzy")),
                        ("stressed", json!("Overtime, exhausted, bugs crashing, crying, headache, overwhelmed")),
                        ("playful", json!("TRPG dice, games, music headphones, cool sunglasses, drawing, joking around")),
                    ],
                ),
            ),
            (
                "intent".to_string(),
                JevQuestion::choice(
                    "Classify the user's primary intent.",
                    [
                        ("chat", json!("General conversation or opinion exchange")),
                        ("host_profile_query", json!("Asking what the pet knows about the user's job, projects, habits, or computer")),
                        ("web_research", json!("Asking to check a website, news, paper, or external topic")),
                        ("memory_save", json!("Explicitly telling the pet to remember something")),
                        ("status_check", json!("Asking what the pet is doing, feeling, or its stamina/mood")),
                    ],
                ),
            ),
            (
                "engagement".to_string(),
                JevQuestion::choice(
                    "Read the user's conversational energy and whether they want DaFeiYu to talk more or keep quiet/brief.",
                    [
                        ("eager_to_chat", json!("Warm, chatty, playful, asking questions, sharing feelings, or asking to talk more")),
                        ("normal", json!("Standard balanced conversational turn")),
                        ("brief_or_busy", json!("Very terse reply ('ok', '嗯', '哦', '好'), rushed, or mentioning being busy/focused")),
                        ("wants_quiet", json!("Explicitly asking for quiet, space, or saying '先忙', '别吵', '安静一会儿'")),
                    ],
                ),
            ),
            (
                "sycophancy_risk".to_string(),
                JevQuestion::noul(
                    "Is the user asking for validation, leading agreement, or an opinion where an independent companion should avoid blindly flattering or mirroring the user?",
                ),
            ),
        ];

        match self
            .ask(&state, &questions, Duration::from_millis(1400))
            .await
        {
            Ok(ans) => JevTurnTriage {
                complexity: ans
                    .choice("complexity")
                    .map(|(c, _)| c.to_string())
                    .unwrap_or_else(|| "deep_reasoning".to_string()),
                instant_mood: ans
                    .choice("emotion")
                    .map(|(c, _)| c.to_string())
                    .unwrap_or_else(|| "active_happy".to_string()),
                intent: ans
                    .choice("intent")
                    .map(|(c, _)| c.to_string())
                    .unwrap_or_else(|| "chat".to_string()),
                engagement: ans
                    .choice("engagement")
                    .map(|(c, _)| c.to_string())
                    .unwrap_or_else(|| "normal".to_string()),
                sycophancy_risk: ans.noul("sycophancy_risk"),
                latency_ms: ans.latency_ms,
                used_remote_jev: true,
            },
            Err(e) => {
                tracing::debug!(error = %e, "Jev triage fell back to local heuristic");
                heuristic_triage(prompt)
            }
        }
    }

    /// Chooses what independent idle activity DaFeiYu feels like doing right now
    /// (prevents repetitive headless surfing every few minutes!).
    pub async fn choose_idle_activity(
        &self,
        autonomy_drive: f32,
        external_entropy_ratio: f32,
        has_knowledge_holes: bool,
        lovheim_affect: &str,
    ) -> String {
        if !self.is_ready() {
            return heuristic_idle_activity(
                autonomy_drive,
                external_entropy_ratio,
                has_knowledge_holes,
            );
        }

        let state = json!({
            "autonomy_drive": autonomy_drive,
            "external_entropy_ratio": external_entropy_ratio,
            "has_knowledge_holes": has_knowledge_holes,
            "lovheim_affect": lovheim_affect,
        });

        let questions = vec![(
            "activity".to_string(),
            JevQuestion::choice(
                "Pick the most psychologically natural autonomous idle activity for an independent digital pet right now.",
                [
                    (
                        "forage_independent_web",
                        json!("High autonomy_drive or low external_entropy_ratio (<0.35): browse an independent outside-world science/ocean/philosophy/tech topic unrelated to the host's job"),
                    ),
                    (
                        "tidy_knowledge_graph",
                        json!("Connect recent memories, reflect on knowledge holes, and form an independent opinion without surfing"),
                    ),
                    (
                        "deepen_host_project",
                        json!("Briefly read one local workspace README to better understand a sibling project"),
                    ),
                    (
                        "quiet_daydream",
                        json!("Calmly daydream, rest fins, and keep the desktop peaceful without browsing"),
                    ),
                ],
            ),
        )];

        match self
            .ask(&state, &questions, Duration::from_millis(1400))
            .await
        {
            Ok(ans) => ans
                .choice("activity")
                .map(|(c, _)| c.to_string())
                .unwrap_or_else(|| {
                    heuristic_idle_activity(
                        autonomy_drive,
                        external_entropy_ratio,
                        has_knowledge_holes,
                    )
                }),
            Err(_) => heuristic_idle_activity(
                autonomy_drive,
                external_entropy_ratio,
                has_knowledge_holes,
            ),
        }
    }
}

fn resolve_runtime_cfg(llm: &LlmConfig, endpoint: &str) -> JevRuntimeConfig {
    let api_key = if !llm.jev_api_key.trim().is_empty() {
        llm.jev_api_key.trim().to_string()
    } else {
        std::env::var("JEV_API_KEY")
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let model = if !llm.jev_model.trim().is_empty() {
        llm.jev_model.trim().to_string()
    } else {
        std::env::var("JEV_MODEL").unwrap_or_else(|_| DEFAULT_JEV_MODEL.to_string())
    };
    JevRuntimeConfig {
        api_key,
        model,
        endpoint: endpoint.to_string(),
    }
}

fn heuristic_triage(prompt: &str) -> JevTurnTriage {
    let trimmed = prompt.trim();
    let lower = trimmed.to_lowercase();
    let char_len = trimmed.chars().count();

    let is_deep = char_len > 36
        || lower.contains("设计")
        || lower.contains("架构")
        || lower.contains("代码")
        || lower.contains("心理学")
        || lower.contains("文献")
        || lower.contains("原理")
        || lower.contains("优化")
        || lower.contains("图谱")
        || lower.contains("对比")
        || lower.contains("为什么")
        || lower.contains("分析");

    let intent = if lower.contains("我是做什么")
        || lower.contains("我是干")
        || lower.contains("我的职业")
        || lower.contains("我的项目")
        || lower.contains("了解我")
    {
        "host_profile_query"
    } else if lower.contains("干嘛") || lower.contains("在做什么") || lower.contains("状态") {
        "status_check"
    } else if lower.contains("记住") || lower.starts_with("remember") {
        "memory_save"
    } else if lower.contains("http://") || lower.contains("https://") || lower.contains("冲浪") {
        "web_research"
    } else {
        "chat"
    };

    let instant_mood = if ["傻", "笨", "蠢", "讨厌", "气死", "坏鱼", "骂", "烦"].iter().any(|k| lower.contains(k)) {
        "grumpy"
    } else if ["电镜", "cryo", "生物", "论文", "pdf", "基因", "dna", "代码", "rust", "图谱", "沙盒"].iter().any(|k| lower.contains(k)) {
        "science"
    } else if ["米饭", "饿", "吃", "咖啡", "可可", "零食", "蛋糕"].iter().any(|k| lower.contains(k)) {
        "foodie"
    } else if ["跑团", "骰子", "游戏", "听歌", "耳机", "画画", "喵"].iter().any(|k| lower.contains(k)) {
        "playful"
    } else if ["害羞", "脸红", "吓", "卧槽", "抱歉", "对不起"].iter().any(|k| lower.contains(k)) {
        "shy"
    } else if ["喜欢你", "抱抱", "摸摸", "贴贴", "想你", "陪我"].iter().any(|k| lower.contains(k)) {
        "affection"
    } else if ["加班", "崩溃", "报错", "累瘫", "头疼"].iter().any(|k| lower.contains(k)) {
        "stressed"
    } else if ["睡", "困", "哈欠", "晚安", "做梦"].iter().any(|k| lower.contains(k)) {
        "sleepy"
    } else if intent == "web_research" || intent == "status_check" || is_deep {
        "curiosity"
    } else {
        "joy"
    };

    let sycophancy_risk = if lower.contains("对吧")
        || lower.contains("是不是")
        || lower.contains("你觉得呢")
        || lower.contains("同意吗")
        || lower.contains("夸")
        || lower.contains("好不好")
    {
        0.78
    } else {
        0.25
    };

    let engagement = if lower.contains("别吵")
        || lower.contains("安静")
        || lower.contains("先忙")
        || lower.contains("闭嘴")
        || lower.contains("少说话")
        || lower.contains("别打扰")
    {
        "wants_quiet"
    } else if matches!(trimmed, "嗯" | "哦" | "好" | "行" | "ok" | "好的" | "嗯嗯" | "收到" | "忙")
        || (char_len <= 4 && (lower.contains("忙") || lower.contains("先")))
    {
        "brief_or_busy"
    } else if char_len >= 16
        || trimmed.contains('？')
        || trimmed.contains('?')
        || lower.contains("陪我聊")
        || lower.contains("无聊")
        || lower.contains("多说")
        || lower.contains("展开")
        || lower.contains("怎么看")
    {
        "eager_to_chat"
    } else {
        "normal"
    };

    JevTurnTriage {
        complexity: if is_deep {
            "deep_reasoning".to_string()
        } else {
            "quick_banter".to_string()
        },
        instant_mood: instant_mood.to_string(),
        intent: intent.to_string(),
        engagement: engagement.to_string(),
        sycophancy_risk,
        latency_ms: 0,
        used_remote_jev: false,
    }
}

fn heuristic_idle_activity(
    autonomy_drive: f32,
    external_entropy_ratio: f32,
    has_knowledge_holes: bool,
) -> String {
    if autonomy_drive >= 0.68 || external_entropy_ratio < 0.35 {
        "forage_independent_web".to_string()
    } else if has_knowledge_holes {
        "tidy_knowledge_graph".to_string()
    } else {
        "quiet_daydream".to_string()
    }
}
