//! Decoupled 3-tier System-1 Decision Engine for DaFeiYu:
//!   Tier 1: TypeSafe Jev (`https://api.typesafe.ai/v1/systemone`, `jev-1.13.0`, ~0.3s)
//!   Tier 2: Active LLM strict closed-set JSON classifier fallback (~1-2s, no Jev key needed)
//!   Tier 3: Deterministic local heuristic rules (0ms, zero network calls)
//!
//! Controlled by `LlmConfig::decision_backend` (`"auto" | "jev" | "llm" | "heuristic"`):
//! - `"auto"`: Remote Jev (if configured) -> Active LLM JSON classifier -> Local heuristic
//! - `"jev"`: Remote Jev -> Local heuristic
//! - `"llm"`: Active LLM JSON classifier -> Local heuristic
//! - `"heuristic"`: Local heuristic only
//!
//! Powers per-turn reflex triage (`complexity`, `emotion`, `intent`, `engagement`,
//! `sycophancy_risk`, `needs_web_search`), idle activity selection, workbench skill selection,
//! headless search candidate & fetched page screening, and autonomous link selection.

use crate::llm::{normalize_decision_backend, ChatMessage, LlmClient};
use pet_spine::LlmConfig;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value as J};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

pub const DEFAULT_JEV_MODEL: &str = "jev-1.13.0";
pub const DEFAULT_JEV_ENDPOINT: &str = "https://api.typesafe.ai/v1/systemone";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionSource {
    RemoteJev,
    LlmFallback,
    LocalHeuristic,
}

impl DecisionSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::RemoteJev => "jev",
            Self::LlmFallback => "llm",
            Self::LocalHeuristic => "heuristic",
        }
    }
}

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

    pub fn score(instructions: impl Into<J>, levels: impl IntoIterator<Item = J>) -> Self {
        Self::Score {
            instructions: instructions.into(),
            levels: levels.into_iter().collect(),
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

    pub fn score(&self, id: &str) -> Option<(f64, f64)> {
        match self.answers.get(id) {
            Some(JevAnswer::Score { score, confidence }) => Some((*score, *confidence)),
            _ => None,
        }
    }
}

fn default_decision_source() -> String {
    DecisionSource::LocalHeuristic.as_str().to_string()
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
    /// Probability (0..1) that answering requires live/current external web information or search
    #[serde(default)]
    pub needs_web_search: f64,
    pub latency_ms: u64,
    pub used_remote_jev: bool,
    #[serde(default = "default_decision_source")]
    pub decision_source: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchCandidateForScreening {
    pub title: String,
    pub domain: String,
    pub snippet: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchScreeningResult {
    pub has_relevant: f64,
    pub picked_indices: Vec<usize>,
    pub scores: Vec<f64>,
    pub source: DecisionSource,
    pub latency_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PageForScreening {
    pub title: String,
    pub url: String,
    pub excerpt: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SkillSelectionResult {
    pub skill_id: Option<String>,
    pub confidence: f64,
    pub needed_prob: f64,
    pub source: DecisionSource,
    pub latency_ms: u64,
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
    backend_mode: RwLock<String>,
    llm_fallback: RwLock<Option<Arc<LlmClient>>>,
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
            backend_mode: RwLock::new(
                normalize_decision_backend(&llm.decision_backend).to_string(),
            ),
            llm_fallback: RwLock::new(None),
        }
    }

    pub fn with_endpoint(self, endpoint: impl Into<String>) -> Self {
        self.cfg.write().unwrap().endpoint = endpoint.into();
        self
    }

    pub fn with_llm_fallback(self, llm: Arc<LlmClient>) -> Self {
        *self.llm_fallback.write().unwrap() = Some(llm);
        self
    }

    pub fn attach_llm_fallback(&self, llm: Arc<LlmClient>) {
        *self.llm_fallback.write().unwrap() = Some(llm);
    }

    pub fn reload_from_llm_config(&self, llm: &LlmConfig) {
        let endpoint = self.cfg.read().unwrap().endpoint.clone();
        *self.cfg.write().unwrap() = resolve_runtime_cfg(llm, &endpoint);
        *self.backend_mode.write().unwrap() =
            normalize_decision_backend(&llm.decision_backend).to_string();
    }

    pub fn is_ready(&self) -> bool {
        !self.cfg.read().unwrap().api_key.trim().is_empty()
    }

    pub fn model_name(&self) -> String {
        self.cfg.read().unwrap().model.clone()
    }

    pub fn backend_mode(&self) -> String {
        self.backend_mode.read().unwrap().clone()
    }

    pub fn effective_backend(&self) -> &'static str {
        let mode = self.backend_mode();
        let jev_ready = self.is_ready();
        let llm_ready = self
            .llm_fallback
            .read()
            .unwrap()
            .as_ref()
            .is_some_and(|l| l.is_any_llm_ready());
        match mode.as_str() {
            "heuristic" => "heuristic",
            "jev" => {
                if jev_ready {
                    "jev"
                } else {
                    "heuristic"
                }
            }
            "llm" => {
                if llm_ready {
                    "llm"
                } else {
                    "heuristic"
                }
            }
            _ => {
                if jev_ready {
                    "jev"
                } else if llm_ready {
                    "llm"
                } else {
                    "heuristic"
                }
            }
        }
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

    /// Sends a batch of closed-set System-1 questions in one parallel request directly to TypeSafe Jev.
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
                Some("noul") => {
                    JevAnswer::Noul(a["noul"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0))
                }
                Some("choice") => JevAnswer::Choice {
                    choice: a["choice"].as_str().unwrap_or("").to_string(),
                    confidence: a["confidence"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0),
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
                    confidence: a["confidence"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0),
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

    /// Executes a decoupled System-1 classification batch across the configured backend tiers:
    /// Remote Jev -> Active LLM strict JSON classifier -> error (caller uses local heuristic).
    pub async fn ask_decoupled(
        &self,
        state: &J,
        questions: &[(String, JevQuestion)],
        jev_timeout: Duration,
        llm_timeout: Duration,
    ) -> anyhow::Result<(JevAnswers, DecisionSource)> {
        let mode = self.backend_mode();
        if mode == "heuristic" {
            anyhow::bail!("decision_backend is set to heuristic");
        }

        if mode == "auto" || mode == "jev" {
            if self.is_ready() {
                match self.ask(state, questions, jev_timeout).await {
                    Ok(ans) => return Ok((ans, DecisionSource::RemoteJev)),
                    Err(e) => {
                        if mode == "jev" {
                            return Err(e);
                        }
                        tracing::debug!(error = %e, "Remote Jev failed in auto mode; trying LLM fallback");
                    }
                }
            } else if mode == "jev" {
                anyhow::bail!("decision_backend is jev but JEV_API_KEY is not configured");
            }
        }

        if mode == "auto" || mode == "llm" {
            let llm_opt = self.llm_fallback.read().unwrap().clone();
            if let Some(llm) = llm_opt {
                if llm.is_any_llm_ready() {
                    let ans = self
                        .ask_via_llm(&llm, state, questions, llm_timeout)
                        .await?;
                    return Ok((ans, DecisionSource::LlmFallback));
                }
            }
            anyhow::bail!("no active LLM provider available for decision fallback");
        }

        anyhow::bail!("unsupported decision_backend mode: {mode}")
    }

    async fn ask_via_llm(
        &self,
        llm: &LlmClient,
        state: &J,
        questions: &[(String, JevQuestion)],
        timeout: Duration,
    ) -> anyhow::Result<JevAnswers> {
        let started = Instant::now();
        let messages = build_llm_classifier_messages(state, questions);
        let max_tokens = ((questions.len() as u32) * 48 + 96).clamp(160, 512);

        let comp = llm
            .complete_fast_json(&messages, max_tokens, timeout)
            .await?
            .ok_or_else(|| anyhow::anyhow!("LLM classifier returned empty or timed out"))?;

        let answers = parse_llm_classifier_json(&comp.content, questions)?;
        Ok(JevAnswers {
            answers,
            latency_ms: started.elapsed().as_millis() as u64,
            input_tokens: comp.tokens_used,
            model: comp.model_used,
        })
    }

    /// Returns `true` when `triage_user_turn(prompt, ...)` will actually invoke the LLM fallback
    /// (useful so callers can emit an immediate thinking indicator before the ~1-2s LLM call).
    pub fn will_use_llm_for_triage(&self, prompt: &str) -> bool {
        if self.effective_backend() != "llm" {
            return false;
        }
        if self.backend_mode() == "auto" && is_trivial_casual_chat(prompt) {
            return false;
        }
        true
    }

    /// Runs DaFeiYu's System-1 reflex pass before the System-2 LLM starts.
    /// Uses Remote Jev -> Active LLM JSON classifier -> deterministic local heuristics.
    pub async fn triage_user_turn(
        &self,
        prompt: &str,
        lovheim_affect: &str,
        autonomy_drive: f32,
    ) -> JevTurnTriage {
        let effective = self.effective_backend();
        if effective == "heuristic" {
            return heuristic_triage(prompt);
        }

        // Latency optimization: skip an extra LLM round-trip for short casual banter in auto mode
        // (while still using LLM fallback for longer/complex/search prompts and all search/skill screening).
        if effective == "llm" && self.backend_mode() == "auto" && is_trivial_casual_chat(prompt) {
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
            (
                "needs_web_search".to_string(),
                JevQuestion::noul(
                    "Does answering this message require live/current external web information, news, latest versions, weather, or an explicit web search?",
                ),
            ),
        ];

        match self
            .ask_decoupled(
                &state,
                &questions,
                Duration::from_millis(1400),
                Duration::from_millis(4500),
            )
            .await
        {
            Ok((ans, source)) => {
                let heuristic_fb = heuristic_triage(prompt);
                let needs_web_search = if ans.answers.contains_key("needs_web_search") {
                    ans.noul("needs_web_search")
                } else {
                    heuristic_fb.needs_web_search
                };
                JevTurnTriage {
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
                    needs_web_search,
                    latency_ms: ans.latency_ms,
                    used_remote_jev: source == DecisionSource::RemoteJev,
                    decision_source: source.as_str().to_string(),
                }
            }
            Err(e) => {
                tracing::debug!(error = %e, "System-1 triage fell back to local heuristic");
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
        if self.effective_backend() == "heuristic" {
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
            .ask_decoupled(
                &state,
                &questions,
                Duration::from_millis(1400),
                Duration::from_millis(4500),
            )
            .await
        {
            Ok((ans, _source)) => ans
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

    /// Selects the single best matching workbench skill (or none) for a user prompt.
    pub async fn select_skill(
        &self,
        prompt: &str,
        skills: &[(String, String)],
    ) -> SkillSelectionResult {
        if skills.is_empty() {
            return SkillSelectionResult {
                skill_id: None,
                confidence: 0.0,
                needed_prob: 0.0,
                source: DecisionSource::LocalHeuristic,
                latency_ms: 0,
            };
        }

        if self.effective_backend() == "heuristic" {
            return heuristic_select_skill(prompt, skills);
        }

        let mut seen = HashSet::new();
        let mut options: Vec<(String, J)> = Vec::with_capacity(skills.len() + 1);
        for (id, desc) in skills {
            let clean_id = id.trim();
            if clean_id.is_empty() || clean_id == "none" || !seen.insert(clean_id.to_string()) {
                continue;
            }
            options.push((clean_id.to_string(), json!(truncate_chars(desc.trim(), 220))));
        }
        if options.is_empty() {
            return SkillSelectionResult {
                skill_id: None,
                confidence: 0.0,
                needed_prob: 0.0,
                source: DecisionSource::LocalHeuristic,
                latency_ms: 0,
            };
        }
        options.push((
            "none".to_string(),
            json!("No specialized skill is needed for this user prompt"),
        ));

        let state = json!({
            "user_prompt": truncate_chars(prompt, 500),
            "skill_count": options.len().saturating_sub(1),
        });

        let questions = vec![
            (
                "skill_needed".to_string(),
                JevQuestion::noul(
                    "Does this user prompt clearly benefit from invoking one of the listed specialized skills rather than normal conversation?",
                ),
            ),
            (
                "skill_choice".to_string(),
                JevQuestion::choice(
                    "Pick the exact skill ID that best matches this user prompt, or 'none' if no skill applies.",
                    options,
                ),
            ),
        ];

        match self
            .ask_decoupled(
                &state,
                &questions,
                Duration::from_millis(1400),
                Duration::from_millis(4500),
            )
            .await
        {
            Ok((ans, source)) => {
                let needed_prob = ans.noul("skill_needed");
                let choice = ans.choice("skill_choice");
                let (skill_id, confidence) = match choice {
                    Some((id, conf))
                        if needed_prob >= 0.52
                            && id != "none"
                            && skills.iter().any(|(sid, _)| sid.trim() == id) =>
                    {
                        (Some(id.to_string()), conf)
                    }
                    Some((_, conf)) => (None, conf),
                    None => (None, 0.0),
                };
                SkillSelectionResult {
                    skill_id,
                    confidence,
                    needed_prob,
                    source,
                    latency_ms: ans.latency_ms,
                }
            }
            Err(e) => {
                tracing::debug!(error = %e, "select_skill fell back to local heuristic");
                heuristic_select_skill(prompt, skills)
            }
        }
    }

    /// Screens search engine result candidates in one parallel System-1 fan-out and selects
    /// up to `max_picks` diverse high-relevance URLs to open via headless browser.
    pub async fn screen_search_candidates(
        &self,
        user_prompt: &str,
        query: &str,
        candidates: &[SearchCandidateForScreening],
        max_picks: usize,
    ) -> SearchScreeningResult {
        if candidates.is_empty() || max_picks == 0 {
            return SearchScreeningResult {
                has_relevant: 0.0,
                picked_indices: Vec::new(),
                scores: vec![0.0; candidates.len()],
                source: DecisionSource::LocalHeuristic,
                latency_ms: 0,
            };
        }

        let capped_len = candidates.len().min(10);
        let capped = &candidates[..capped_len];

        if self.effective_backend() == "heuristic" {
            return heuristic_screen_search_candidates(user_prompt, query, candidates, max_picks);
        }

        let cand_json: Vec<J> = capped
            .iter()
            .enumerate()
            .map(|(i, c)| {
                json!({
                    "id": format!("r_{i}"),
                    "title": truncate_chars(&c.title, 140),
                    "domain": truncate_chars(&c.domain, 80),
                    "snippet": truncate_chars(&c.snippet, 220),
                })
            })
            .collect();

        let state = json!({
            "user_prompt": truncate_chars(user_prompt, 360),
            "search_query": truncate_chars(query, 180),
            "candidates": cand_json,
        });

        let mut questions: Vec<(String, JevQuestion)> = Vec::with_capacity(capped_len + 2);
        questions.push((
            "has_relevant".to_string(),
            JevQuestion::noul(
                "Does at least one of the listed search candidates look relevant, trustworthy, and useful for answering the user's question?",
            ),
        ));

        let mut best_options: Vec<(String, J)> = Vec::with_capacity(capped_len + 1);
        for (i, c) in capped.iter().enumerate() {
            let key = format!("r_{i}");
            let label = format!(
                "{} — {}",
                truncate_chars(&c.domain, 60),
                truncate_chars(&c.title, 90)
            );
            questions.push((
                key.clone(),
                JevQuestion::noul(format!(
                    "Is candidate {key} ({label}) likely to contain accurate, directly relevant information for the user's question rather than spam, SEO clickbait, or a login wall?"
                )),
            ));
            best_options.push((key, json!(label)));
        }
        best_options.push((
            "none".to_string(),
            json!("None of the candidates look relevant or trustworthy"),
        ));
        questions.push((
            "best_pick".to_string(),
            JevQuestion::choice(
                "Pick the single best candidate ID to open first, or 'none' if none are relevant.",
                best_options,
            ),
        ));

        match self
            .ask_decoupled(
                &state,
                &questions,
                Duration::from_millis(1600),
                Duration::from_millis(5000),
            )
            .await
        {
            Ok((ans, source)) => {
                let has_relevant = ans.noul("has_relevant");
                let mut scores = vec![0.0; candidates.len()];
                for (i, slot) in scores.iter_mut().enumerate().take(capped_len) {
                    *slot = ans.noul(&format!("r_{i}"));
                }

                if let Some((pick_key, conf)) = ans.choice("best_pick") {
                    if conf >= 0.5 {
                        if let Some(idx) = pick_key
                            .strip_prefix("r_")
                            .and_then(|s| s.parse::<usize>().ok())
                        {
                            if idx < capped_len {
                                scores[idx] = (scores[idx] + 0.12).min(1.0);
                            }
                        }
                    }
                }

                let picked_indices =
                    select_diverse_candidates(capped, &scores, has_relevant, max_picks);
                SearchScreeningResult {
                    has_relevant,
                    picked_indices,
                    scores,
                    source,
                    latency_ms: ans.latency_ms,
                }
            }
            Err(e) => {
                tracing::debug!(error = %e, "screen_search_candidates fell back to local heuristic");
                heuristic_screen_search_candidates(user_prompt, query, candidates, max_picks)
            }
        }
    }

    /// Screens fetched webpage excerpts: deterministically strips tiny/login-wall/CAPTCHA/403/404 shells,
    /// then runs one parallel Noul batch via `ask_decoupled` to keep substantive, useful pages.
    pub async fn screen_fetched_pages(
        &self,
        user_prompt: &str,
        pages: &[PageForScreening],
    ) -> (Vec<(usize, f64)>, DecisionSource) {
        if pages.is_empty() {
            return (Vec::new(), DecisionSource::LocalHeuristic);
        }

        // Step 1: Deterministic pre-filter rejecting obvious junk/block shells and tiny (<80 chars) pages.
        let mut surviving: Vec<(usize, &PageForScreening, f64)> = Vec::new();
        for (idx, page) in pages.iter().enumerate() {
            if let Some(penalty) = inspect_page_deterministically(page) {
                surviving.push((idx, page, penalty));
            }
        }
        if surviving.is_empty() {
            return (Vec::new(), DecisionSource::LocalHeuristic);
        }
        surviving.truncate(10);

        if self.effective_backend() == "heuristic" {
            return (
                heuristic_score_surviving_pages(user_prompt, &surviving),
                DecisionSource::LocalHeuristic,
            );
        }

        let pages_json: Vec<J> = surviving
            .iter()
            .enumerate()
            .map(|(k, (_, p, _))| {
                json!({
                    "id": format!("p_{k}"),
                    "title": truncate_chars(&p.title, 140),
                    "url": truncate_chars(&p.url, 180),
                    "excerpt": truncate_chars(&p.excerpt, 600),
                })
            })
            .collect();
        let state = json!({
            "user_prompt": truncate_chars(user_prompt, 360),
            "pages": pages_json,
        });

        let questions: Vec<(String, JevQuestion)> = surviving
            .iter()
            .enumerate()
            .map(|(k, (_, p, _))| {
                (
                    format!("p_{k}"),
                    JevQuestion::noul(format!(
                        "Does this extracted webpage text p_{k} ({}) contain real substantive information useful to answer the user's question rather than a login wall, error page, or unrelated boilerplate?",
                        truncate_chars(&p.title, 80)
                    )),
                )
            })
            .collect();

        match self
            .ask_decoupled(
                &state,
                &questions,
                Duration::from_millis(1600),
                Duration::from_millis(5000),
            )
            .await
        {
            Ok((ans, source)) => {
                let mut kept: Vec<(usize, f64)> = Vec::new();
                for (k, (orig_idx, _p, penalty)) in surviving.iter().enumerate() {
                    let score = (ans.noul(&format!("p_{k}")) - *penalty).clamp(0.0, 1.0);
                    if score >= 0.40 {
                        kept.push((*orig_idx, score));
                    }
                }
                kept.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                (kept, source)
            }
            Err(e) => {
                tracing::debug!(error = %e, "screen_fetched_pages fell back to local heuristic");
                (
                    heuristic_score_surviving_pages(user_prompt, &surviving),
                    DecisionSource::LocalHeuristic,
                )
            }
        }
    }

    /// Picks the single most interesting substantive link from a page to follow during autonomous browsing.
    pub async fn pick_interesting_link(
        &self,
        page_title: &str,
        topic_hint: &str,
        links: &[(String, String)],
    ) -> Option<usize> {
        let mut candidates: Vec<(usize, &str, &str)> = Vec::new();
        for (orig_idx, (a, b)) in links.iter().enumerate() {
            let (text, href) = normalize_link_pair(a, b);
            if is_skippable_link(text, href) {
                continue;
            }
            candidates.push((orig_idx, text, href));
            if candidates.len() >= 12 {
                break;
            }
        }
        if candidates.is_empty() {
            return None;
        }

        let fallback_pick = || {
            candidates
                .iter()
                .max_by_key(|(_, text, _)| text.chars().count())
                .map(|(orig_idx, _, _)| *orig_idx)
        };

        if self.effective_backend() == "heuristic" {
            return fallback_pick();
        }

        let link_json: Vec<J> = candidates
            .iter()
            .enumerate()
            .map(|(k, (_, text, href))| {
                json!({
                    "id": format!("l_{k}"),
                    "text": truncate_chars(text, 120),
                    "href": truncate_chars(href, 180),
                })
            })
            .collect();
        let state = json!({
            "page_title": truncate_chars(page_title, 140),
            "topic_hint": truncate_chars(topic_hint, 180),
            "links": link_json,
        });

        let mut options: Vec<(String, J)> = candidates
            .iter()
            .enumerate()
            .map(|(k, (_, text, _))| (format!("l_{k}"), json!(truncate_chars(text, 120))))
            .collect();
        options.push((
            "stop".to_string(),
            json!("Stop exploring; none of these links look substantive or interesting"),
        ));

        let questions = vec![(
            "link_choice".to_string(),
            JevQuestion::choice(
                "Pick the single most interesting substantive content link to follow next given the page and topic hint, or 'stop' if none are worth opening.",
                options,
            ),
        )];

        match self
            .ask_decoupled(
                &state,
                &questions,
                Duration::from_millis(1400),
                Duration::from_millis(4500),
            )
            .await
        {
            Ok((ans, _source)) => match ans.choice("link_choice") {
                Some(("stop", _)) => None,
                Some((key, _)) => key
                    .strip_prefix("l_")
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|k| candidates.get(k).map(|(orig_idx, _, _)| *orig_idx))
                    .or_else(fallback_pick),
                None => fallback_pick(),
            },
            Err(_) => fallback_pick(),
        }
    }
}

fn build_llm_classifier_messages(
    state: &J,
    questions: &[(String, JevQuestion)],
) -> Vec<ChatMessage> {
    let mut spec_lines = Vec::with_capacity(questions.len());
    for (id, q) in questions {
        match q {
            JevQuestion::Choice {
                instructions,
                options,
            } => {
                let allowed_keys: Vec<&str> = options.iter().map(|(k, _)| k.as_str()).collect();
                let descriptions: Vec<String> = options
                    .iter()
                    .map(|(k, v)| format!("{k}: {}", json_compact_str(v, 140)))
                    .collect();
                spec_lines.push(format!(
                    "- \"{id}\" (choice): {} | allowed_keys={:?} | options: [{}]",
                    json_compact_str(instructions, 220),
                    allowed_keys,
                    descriptions.join("; ")
                ));
            }
            JevQuestion::Noul { instructions } => {
                spec_lines.push(format!(
                    "- \"{id}\" (noul float 0.0..1.0): {}",
                    json_compact_str(instructions, 220)
                ));
            }
            JevQuestion::Score {
                instructions,
                levels,
            } => {
                let max_level = levels.len().saturating_sub(1);
                let lvl_desc: Vec<String> = levels
                    .iter()
                    .enumerate()
                    .map(|(idx, v)| format!("{idx}={}", json_compact_str(v, 80)))
                    .collect();
                spec_lines.push(format!(
                    "- \"{id}\" (score number 0..{max_level}): {} | levels: [{}]",
                    json_compact_str(instructions, 220),
                    lvl_desc.join(", ")
                ));
            }
        }
    }

    let state_json = serde_json::to_string(state).unwrap_or_else(|_| "{}".to_string());
    let state_clipped = truncate_chars(&state_json, 4000);

    let system = "You are a strict closed-set JSON classifier. Reply with ONLY one valid JSON object mapping each requested question ID to its answer (no markdown fences, no commentary). Rules:\n\
- For choice questions: value MUST be one of the exact allowed_keys strings (or {\"choice\":\"<allowed_key>\",\"confidence\":0.0..1.0}). Never invent keys.\n\
- For noul questions: value MUST be a float in [0.0, 1.0].\n\
- For score questions: value MUST be a number in [0, max_level].";

    let user = format!(
        "STATE:\n{state_clipped}\n\nQUESTIONS:\n{}\n\nReturn ONLY the JSON object.",
        spec_lines.join("\n")
    );

    vec![
        ChatMessage {
            role: "system".to_string(),
            content: system.to_string(),
        },
        ChatMessage {
            role: "user".to_string(),
            content: user,
        },
    ]
}

fn parse_llm_classifier_json(
    raw: &str,
    questions: &[(String, JevQuestion)],
) -> anyhow::Result<BTreeMap<String, JevAnswer>> {
    let parsed = extract_json_object(raw)
        .ok_or_else(|| anyhow::anyhow!("LLM classifier response did not contain a JSON object"))?;
    let root_map = parsed
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("LLM classifier JSON root is not an object"))?;

    let has_literal_answers_q = questions.iter().any(|(id, _)| id == "answers");
    let ans_map = if !has_literal_answers_q {
        root_map
            .get("answers")
            .and_then(|v| v.as_object())
            .unwrap_or(root_map)
    } else {
        root_map
    };

    let mut out = BTreeMap::new();
    for (id, q) in questions {
        let Some(val) = ans_map.get(id) else {
            continue;
        };
        match q {
            JevQuestion::Choice { options, .. } => {
                if let Some(ans) = parse_choice_value(val, options) {
                    out.insert(id.clone(), ans);
                }
            }
            JevQuestion::Noul { .. } => {
                if let Some(prob) = parse_noul_value(val) {
                    out.insert(id.clone(), JevAnswer::Noul(prob.clamp(0.0, 1.0)));
                }
            }
            JevQuestion::Score { levels, .. } => {
                let max_level = levels.len().saturating_sub(1) as f64;
                if let Some((score, conf)) = parse_score_value(val, max_level, !levels.is_empty()) {
                    out.insert(
                        id.clone(),
                        JevAnswer::Score {
                            score,
                            confidence: conf.clamp(0.0, 1.0),
                        },
                    );
                }
            }
        }
    }

    if !questions.is_empty() && out.is_empty() {
        anyhow::bail!("LLM classifier produced zero valid answers");
    }
    Ok(out)
}

fn extract_json_object(raw: &str) -> Option<J> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Direct parse
    if let Ok(v) = serde_json::from_str::<J>(trimmed) {
        if v.is_object() {
            return Some(v);
        }
    }

    // 2. Strip markdown code fence (```json ... ``` or ``` ... ```)
    if let Some(start_fence) = trimmed.find("```") {
        let after_start = &trimmed[start_fence + 3..];
        let body_start = after_start.find('\n').map(|i| i + 1).unwrap_or(0);
        let body = &after_start[body_start..];
        let inner = match body.rfind("```") {
            Some(end_fence) => body[..end_fence].trim(),
            None => body.trim(),
        };
        if let Ok(v) = serde_json::from_str::<J>(inner) {
            if v.is_object() {
                return Some(v);
            }
        }
    }

    // 3. Extract outermost `{ ... }` slice
    let open = trimmed.find('{')?;
    let close = trimmed.rfind('}')?;
    if close > open {
        if let Ok(v) = serde_json::from_str::<J>(&trimmed[open..=close]) {
            if v.is_object() {
                return Some(v);
            }
        }
    }
    None
}

fn parse_choice_value(val: &J, options: &[(String, J)]) -> Option<JevAnswer> {
    let (raw_choice, confidence, probabilities) = match val {
        J::String(s) => (s.trim().to_string(), 0.85, BTreeMap::new()),
        J::Object(obj) => {
            let choice = obj
                .get("choice")
                .or_else(|| obj.get("value"))
                .or_else(|| obj.get("key"))
                .or_else(|| obj.get("label"))
                .and_then(|v| v.as_str())?
                .trim()
                .to_string();
            let conf = obj
                .get("confidence")
                .or_else(|| obj.get("probability"))
                .or_else(|| obj.get("prob"))
                .and_then(parse_f64_flex)
                .unwrap_or(0.85)
                .clamp(0.0, 1.0);
            let probs = obj
                .get("probabilities")
                .and_then(|v| v.as_object())
                .map(|m| {
                    m.iter()
                        .filter(|(k, _)| options.iter().any(|(ok, _)| ok == *k))
                        .filter_map(|(k, p)| {
                            parse_f64_flex(p).map(|f| (k.clone(), f.clamp(0.0, 1.0)))
                        })
                        .collect()
                })
                .unwrap_or_default();
            (choice, conf, probs)
        }
        _ => return None,
    };

    // Strictly validate against allowed option keys (never accept hallucinated keys!)
    if !options.iter().any(|(k, _)| k == &raw_choice) {
        return None;
    }

    Some(JevAnswer::Choice {
        choice: raw_choice,
        confidence,
        probabilities,
    })
}

fn parse_noul_value(val: &J) -> Option<f64> {
    match val {
        J::Object(obj) => obj
            .get("noul")
            .or_else(|| obj.get("probability"))
            .or_else(|| obj.get("prob"))
            .or_else(|| obj.get("value"))
            .or_else(|| obj.get("score"))
            .and_then(parse_noul_scalar),
        other => parse_noul_scalar(other),
    }
}

fn parse_noul_scalar(val: &J) -> Option<f64> {
    match val {
        J::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        J::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        J::String(s) => {
            let t = s.trim().to_lowercase();
            match t.as_str() {
                "true" | "yes" => Some(1.0),
                "false" | "no" => Some(0.0),
                _ => t.parse::<f64>().ok().filter(|f| f.is_finite()),
            }
        }
        _ => None,
    }
}

fn parse_score_value(val: &J, max_level: f64, has_levels: bool) -> Option<(f64, f64)> {
    let (raw_score, conf) = match val {
        J::Object(obj) => {
            let s = obj
                .get("score")
                .or_else(|| obj.get("value"))
                .and_then(parse_f64_flex)?;
            let c = obj
                .get("confidence")
                .and_then(parse_f64_flex)
                .unwrap_or(0.85);
            (s, c)
        }
        J::Bool(b) => (if *b { max_level } else { 0.0 }, 0.85),
        other => (parse_f64_flex(other)?, 0.85),
    };
    let clamped = if has_levels {
        raw_score.clamp(0.0, max_level)
    } else {
        raw_score.max(0.0)
    };
    Some((clamped, conf.clamp(0.0, 1.0)))
}

fn parse_f64_flex(val: &J) -> Option<f64> {
    match val {
        J::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        J::String(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()),
        _ => None,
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

fn is_trivial_casual_chat(prompt: &str) -> bool {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.chars().count() > 18 {
        return false;
    }
    let lower = trimmed.to_lowercase();
    if lower.contains("http://") || lower.contains("https://") || lower.contains("www.") {
        return false;
    }
    const CUES: &[&str] = &[
        // search / live web cues
        "搜", "查", "新闻", "天气", "最新", "股价", "汇率", "行情", "版本", "价格", "冲浪",
        "arxiv", "论文", "百科", "github", "hacker news", "search", "news", "weather", "latest",
        // profile cues
        "我是", "我的", "职业", "项目", "了解我",
        // status cues
        "干嘛", "在做什么", "状态", "体力", "心情",
        // memory cues
        "记住", "remember",
        // deep / technical analysis cues
        "设计", "架构", "代码", "debug", "报错", "优化", "原理", "对比", "分析",
    ];
    !CUES.iter().any(|c| lower.contains(c))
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
    } else if lower.contains("http://")
        || lower.contains("https://")
        || lower.contains("冲浪")
        || lower.contains("搜一下")
        || lower.contains("帮我搜")
        || lower.contains("搜索")
    {
        "web_research"
    } else {
        "chat"
    };

    let instant_mood = if ["傻", "笨", "蠢", "讨厌", "气死", "坏鱼", "骂", "烦"]
        .iter()
        .any(|k| lower.contains(k))
    {
        "grumpy"
    } else if [
        "电镜", "cryo", "生物", "论文", "pdf", "基因", "dna", "代码", "rust", "图谱", "沙盒",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        "science"
    } else if ["米饭", "饿", "吃", "咖啡", "可可", "零食", "蛋糕"]
        .iter()
        .any(|k| lower.contains(k))
    {
        "foodie"
    } else if ["跑团", "骰子", "游戏", "听歌", "耳机", "画画", "喵"]
        .iter()
        .any(|k| lower.contains(k))
    {
        "playful"
    } else if ["害羞", "脸红", "吓", "卧槽", "抱歉", "对不起"]
        .iter()
        .any(|k| lower.contains(k))
    {
        "shy"
    } else if ["喜欢你", "抱抱", "摸摸", "贴贴", "想你", "陪我"]
        .iter()
        .any(|k| lower.contains(k))
    {
        "affection"
    } else if ["加班", "崩溃", "报错", "累瘫", "头疼"]
        .iter()
        .any(|k| lower.contains(k))
    {
        "stressed"
    } else if ["睡", "困", "哈欠", "晚安", "做梦"]
        .iter()
        .any(|k| lower.contains(k))
    {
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

    let needs_web_search = heuristic_needs_web_search(&lower, intent, char_len);

    let engagement = if lower.contains("别吵")
        || lower.contains("安静")
        || lower.contains("先忙")
        || lower.contains("闭嘴")
        || lower.contains("少说话")
        || lower.contains("别打扰")
    {
        "wants_quiet"
    } else if matches!(
        trimmed,
        "嗯" | "哦" | "好" | "行" | "ok" | "好的" | "嗯嗯" | "收到" | "忙"
    ) || (char_len <= 4 && (lower.contains("忙") || lower.contains("先")))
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
        needs_web_search,
        latency_ms: 0,
        used_remote_jev: false,
        decision_source: DecisionSource::LocalHeuristic.as_str().to_string(),
    }
}

fn heuristic_needs_web_search(lower: &str, intent: &str, char_len: usize) -> f64 {
    const EXPLICIT_SEARCH: &[&str] = &[
        "帮我搜",
        "搜一下",
        "搜索",
        "网上查",
        "上网查",
        "联网查",
        "全网",
        "查一下",
        "冲浪",
        "web search",
        "search for",
        "look up",
        "google ",
    ];
    if EXPLICIT_SEARCH.iter().any(|k| lower.contains(k)) {
        return 0.88;
    }

    const LIVE_INFO: &[&str] = &[
        "天气",
        "新闻",
        "热搜",
        "股价",
        "汇率",
        "行情",
        "最新版本",
        "新版本",
        "发布会",
        "发售",
        "weather",
        "latest news",
        "breaking news",
        "latest version",
        "stock price",
        "exchange rate",
    ];
    if LIVE_INFO.iter().any(|k| lower.contains(k)) {
        return 0.82;
    }

    if intent == "web_research" || lower.contains("http://") || lower.contains("https://") {
        return 0.80;
    }

    const FRESHNESS_CUES: &[&str] = &["最新", "latest", "changelog", "trending", "release notes"];
    if char_len >= 6 && FRESHNESS_CUES.iter().any(|k| lower.contains(k)) {
        return 0.68;
    }

    0.10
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

fn heuristic_select_skill(prompt: &str, skills: &[(String, String)]) -> SkillSelectionResult {
    let prompt_lower = prompt.to_lowercase();
    let prompt_tokens = extract_tokens(&prompt_lower);

    let mut best: Option<(String, f64)> = None;
    for (id, desc) in skills {
        let id_clean = id.trim();
        if id_clean.is_empty() || id_clean == "none" {
            continue;
        }
        let id_lower = id_clean.to_lowercase();
        let id_spaced = id_lower.replace(['-', '_'], " ");

        let mut score = 0.0;
        if prompt_lower.contains(&id_lower)
            || (id_spaced.len() >= 4 && prompt_lower.contains(&id_spaced))
        {
            score += 0.85;
        }

        let skill_tokens = extract_tokens(&format!("{id_spaced} {}", desc.to_lowercase()));
        if !prompt_tokens.is_empty() && !skill_tokens.is_empty() {
            let matches = prompt_tokens
                .iter()
                .filter(|t| skill_tokens.contains(*t))
                .count();
            if matches > 0 {
                let coverage =
                    matches as f64 / (prompt_tokens.len().min(6) as f64).max(1.0);
                score += (0.28 + 0.58 * coverage).min(0.84);
            }
        }

        let score = score.min(0.95);
        if best.as_ref().is_none_or(|(_, b)| score > *b) {
            best = Some((id_clean.to_string(), score));
        }
    }

    match best {
        Some((id, score)) if score >= 0.52 => SkillSelectionResult {
            skill_id: Some(id),
            confidence: (score * 0.95).clamp(0.0, 1.0),
            needed_prob: score,
            source: DecisionSource::LocalHeuristic,
            latency_ms: 0,
        },
        Some((_, score)) => SkillSelectionResult {
            skill_id: None,
            confidence: (1.0 - score).clamp(0.0, 1.0),
            needed_prob: score,
            source: DecisionSource::LocalHeuristic,
            latency_ms: 0,
        },
        None => SkillSelectionResult {
            skill_id: None,
            confidence: 0.0,
            needed_prob: 0.0,
            source: DecisionSource::LocalHeuristic,
            latency_ms: 0,
        },
    }
}

fn heuristic_screen_search_candidates(
    user_prompt: &str,
    query: &str,
    candidates: &[SearchCandidateForScreening],
    max_picks: usize,
) -> SearchScreeningResult {
    let capped_len = candidates.len().min(10);
    let capped = &candidates[..capped_len];
    let query_tokens = extract_tokens(&format!(
        "{} {}",
        user_prompt.to_lowercase(),
        query.to_lowercase()
    ));

    let mut scores = vec![0.0; candidates.len()];
    let mut max_score = 0.0_f64;

    for (i, c) in capped.iter().enumerate() {
        let title_lower = c.title.to_lowercase();
        let snippet_lower = c.snippet.to_lowercase();
        let domain_lower = normalize_domain(&c.domain);

        let title_tokens = extract_tokens(&title_lower);
        let body_tokens = extract_tokens(&format!("{snippet_lower} {domain_lower}"));

        let overlap = if query_tokens.is_empty() {
            0.35
        } else {
            let mut weighted = 0.0;
            for tok in &query_tokens {
                if title_tokens.contains(tok) {
                    weighted += 1.5;
                } else if body_tokens.contains(tok) {
                    weighted += 1.0;
                }
            }
            let denom = (query_tokens.len().min(8) as f64) * 1.2;
            (weighted / denom).min(1.0)
        };

        let domain_adj = domain_quality_adjustment(&domain_lower, &snippet_lower);
        let rank_prior = 0.08 * (1.0 - (i as f64) / 10.0);
        let score = (0.20 + 0.68 * overlap + domain_adj + rank_prior).clamp(0.0, 1.0);
        scores[i] = score;
        if score > max_score {
            max_score = score;
        }
    }

    let picked_indices = select_diverse_candidates(capped, &scores, max_score, max_picks);
    SearchScreeningResult {
        has_relevant: max_score,
        picked_indices,
        scores,
        source: DecisionSource::LocalHeuristic,
        latency_ms: 0,
    }
}

fn select_diverse_candidates(
    capped: &[SearchCandidateForScreening],
    scores: &[f64],
    has_relevant: f64,
    max_picks: usize,
) -> Vec<usize> {
    if capped.is_empty() || max_picks == 0 {
        return Vec::new();
    }

    let mut ranked: Vec<usize> = (0..capped.len()).collect();
    ranked.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]).then_with(|| a.cmp(b)));

    let eligible: Vec<usize> = ranked
        .iter()
        .copied()
        .filter(|&i| scores[i] >= 0.42)
        .collect();

    let (pool, limit) = if !eligible.is_empty() {
        (eligible, max_picks)
    } else if has_relevant >= 0.45 {
        (ranked, 2.min(max_picks))
    } else {
        return Vec::new();
    };

    let mut picked = Vec::with_capacity(limit.min(pool.len()));
    let mut seen_domains = HashSet::new();
    let mut deferred = Vec::new();

    for idx in pool {
        let dom = normalize_domain(&capped[idx].domain);
        if dom.is_empty() || seen_domains.insert(dom) {
            picked.push(idx);
            if picked.len() >= limit {
                return picked;
            }
        } else {
            deferred.push(idx);
        }
    }

    for idx in deferred {
        if picked.len() >= limit {
            break;
        }
        picked.push(idx);
    }

    picked
}

fn domain_quality_adjustment(domain_lower: &str, snippet_lower: &str) -> f64 {
    const HIGH_TRUST: &[&str] = &[
        "github.com",
        "wikipedia.org",
        "arxiv.org",
        "docs.rs",
        "rust-lang.org",
        "mozilla.org",
        "python.org",
        "apple.com",
        "stackoverflow.com",
        "nature.com",
        "science.org",
        "nih.gov",
        "reuters.com",
        "bbc.com",
        "news.ycombinator.com",
    ];
    let mut adj = 0.0;
    if HIGH_TRUST
        .iter()
        .any(|d| domain_lower == *d || domain_lower.ends_with(&format!(".{d}")))
        || domain_lower.ends_with(".gov")
        || domain_lower.ends_with(".edu")
    {
        adj += 0.12;
    }

    const LOW_QUALITY: &[&str] = &[
        "sign in to continue",
        "log in to view",
        "enable javascript",
        "verify you are human",
        "captcha",
        "403 forbidden",
        "404 not found",
    ];
    if LOW_QUALITY.iter().any(|k| snippet_lower.contains(k)) {
        adj -= 0.28;
    }
    adj
}

/// Returns `None` to deterministically reject obvious login walls, CAPTCHA/bot checks,
/// 403/404 shells, or tiny (<80 chars) pages; otherwise returns `Some(soft_penalty)`.
fn inspect_page_deterministically(page: &PageForScreening) -> Option<f64> {
    let trimmed = page.excerpt.trim();
    let char_len = trimmed.chars().count();
    if char_len < 80 {
        return None;
    }

    let title_lower = page.title.to_lowercase();
    let excerpt_lower = trimmed.to_lowercase();
    let combined = format!("{title_lower}\n{excerpt_lower}");

    const CAPTCHA_CUES: &[&str] = &[
        "verify you are human",
        "attention required! | cloudflare",
        "just a moment...",
        "checking your browser",
        "enable javascript and cookies",
        "are you a robot",
        "please complete the security check",
        "ddos-guard",
        "captcha",
        "人机验证",
        "安全验证",
        "请完成验证",
    ];
    if CAPTCHA_CUES.iter().any(|k| combined.contains(k)) {
        if char_len < 1200 {
            return None;
        }
        return Some(0.25);
    }

    const ERROR_SHELL_CUES: &[&str] = &[
        "404 not found",
        "page not found",
        "403 forbidden",
        "access denied",
        "401 unauthorized",
        "502 bad gateway",
        "503 service unavailable",
        "页面不存在",
        "找不到该页面",
        "访问被拒绝",
    ];
    if ERROR_SHELL_CUES
        .iter()
        .any(|k| title_lower.contains(k) || (char_len < 800 && excerpt_lower.contains(k)))
    {
        return None;
    }

    const LOGIN_WALL_CUES: &[&str] = &[
        "sign in to continue",
        "log in to continue",
        "please log in",
        "please sign in",
        "create an account to read",
        "subscribe to continue reading",
        "登录后查看",
        "请先登录",
        "扫码登录",
        "立即登录",
    ];
    if LOGIN_WALL_CUES.iter().any(|k| combined.contains(k)) {
        if char_len < 800 {
            return None;
        }
        return Some(0.22);
    }

    Some(0.0)
}

fn heuristic_score_surviving_pages(
    user_prompt: &str,
    surviving: &[(usize, &PageForScreening, f64)],
) -> Vec<(usize, f64)> {
    let prompt_tokens = extract_tokens(&user_prompt.to_lowercase());
    let mut kept = Vec::new();
    for (orig_idx, page, penalty) in surviving {
        let page_tokens = extract_tokens(&format!(
            "{} {}",
            page.title.to_lowercase(),
            page.excerpt.to_lowercase()
        ));
        let overlap = if prompt_tokens.is_empty() {
            0.45
        } else {
            let hits = prompt_tokens
                .iter()
                .filter(|t| page_tokens.contains(*t))
                .count();
            (hits as f64 / (prompt_tokens.len().min(8) as f64)).min(1.0)
        };
        let richness = ((page.excerpt.trim().chars().count() as f64) / 600.0).min(1.0) * 0.28;
        let score = (0.28 + 0.52 * overlap + richness - *penalty).clamp(0.0, 1.0);
        if score >= 0.32 {
            kept.push((*orig_idx, score));
        }
    }
    kept.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    kept
}

fn normalize_link_pair<'a>(a: &'a str, b: &'a str) -> (&'a str, &'a str) {
    let at = a.trim();
    let bt = b.trim();
    let a_is_url = at.starts_with("http://") || at.starts_with("https://");
    let b_is_url = bt.starts_with("http://") || bt.starts_with("https://");
    if a_is_url && !b_is_url {
        (bt, at)
    } else {
        (at, bt)
    }
}

fn is_skippable_link(text: &str, href: &str) -> bool {
    let char_len = text.chars().count();
    if char_len < 6 {
        return true;
    }
    let lower_text = text.to_lowercase();
    let lower_href = href.to_lowercase();

    if lower_href.starts_with("javascript:") || lower_href.starts_with("mailto:") {
        return true;
    }

    const BAD_HREF_SEGMENTS: &[&str] = &[
        "/login",
        "/signin",
        "/sign-in",
        "/signup",
        "/sign-up",
        "/register",
        "/logout",
        "/account",
        "/privacy",
        "/terms",
        "/cookie",
        "/oauth",
    ];
    if BAD_HREF_SEGMENTS.iter().any(|seg| lower_href.contains(seg)) {
        return true;
    }

    const BAD_EXACT_OR_SHORT_LABELS: &[&str] = &[
        "login",
        "log in",
        "sign in",
        "sign up",
        "register",
        "logout",
        "log out",
        "privacy",
        "privacy policy",
        "terms of service",
        "terms and conditions",
        "cookie policy",
        "about us",
        "contact us",
        "careers",
        "advertise",
        "back to top",
        "skip to content",
        "subscribe",
        "登录",
        "注册",
        "退出登录",
        "隐私政策",
        "服务条款",
        "关于我们",
        "联系我们",
        "返回顶部",
    ];
    if BAD_EXACT_OR_SHORT_LABELS
        .iter()
        .any(|k| lower_text == *k || (char_len <= 18 && lower_text.contains(k)))
    {
        return true;
    }

    false
}

fn normalize_domain(domain: &str) -> String {
    let trimmed = domain.trim().to_lowercase();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(&trimmed);
    let host = without_scheme.split('/').next().unwrap_or(without_scheme);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

fn extract_tokens(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut ascii_buf = String::new();
    let mut cjk_run: Vec<char> = Vec::new();

    let flush_ascii = |buf: &mut String, set: &mut HashSet<String>| {
        if buf.len() >= 2 && !is_ascii_stopword(buf) {
            set.insert(buf.clone());
        }
        buf.clear();
    };
    let flush_cjk = |run: &mut Vec<char>, set: &mut HashSet<String>| {
        if run.len() >= 2 {
            for win in run.windows(2) {
                let mut s = String::with_capacity(6);
                s.push(win[0]);
                s.push(win[1]);
                set.insert(s);
            }
        }
        run.clear();
    };

    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            flush_cjk(&mut cjk_run, &mut out);
            ascii_buf.push(ch.to_ascii_lowercase());
        } else if is_cjk(ch) {
            flush_ascii(&mut ascii_buf, &mut out);
            cjk_run.push(ch);
        } else {
            flush_ascii(&mut ascii_buf, &mut out);
            flush_cjk(&mut cjk_run, &mut out);
        }
    }
    flush_ascii(&mut ascii_buf, &mut out);
    flush_cjk(&mut cjk_run, &mut out);
    out
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF
    )
}

fn is_ascii_stopword(w: &str) -> bool {
    matches!(
        w,
        "the"
            | "and"
            | "for"
            | "with"
            | "from"
            | "that"
            | "this"
            | "are"
            | "was"
            | "were"
            | "have"
            | "has"
            | "had"
            | "not"
            | "but"
            | "you"
            | "your"
            | "what"
            | "how"
            | "why"
            | "can"
            | "about"
            | "into"
            | "com"
            | "org"
            | "www"
            | "http"
            | "https"
    )
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in s.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn json_compact_str(v: &J, max_chars: usize) -> String {
    match v {
        J::String(s) => truncate_chars(s, max_chars),
        other => truncate_chars(&other.to_string(), max_chars),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_openai_server(
        responses: Vec<String>,
    ) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            for content in responses {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut req_buf = vec![0u8; 16384];
                    let _ = sock.read(&mut req_buf).await;
                    let payload = json!({
                        "choices": [{
                            "message": { "content": content }
                        }],
                        "usage": { "total_tokens": 64 }
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        payload.len(),
                        payload
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            }
        });
        (port, handle)
    }

    fn make_llm_backed_jev(port: u16, decision_backend: &str) -> JevClient {
        let mut cfg = LlmConfig::default();
        cfg.provider = "auto".to_string();
        cfg.openai_base_url = format!("http://127.0.0.1:{port}/v1");
        cfg.openai_model = "mock-classifier".to_string();
        cfg.jev_api_key = String::new();
        cfg.decision_backend = decision_backend.to_string();

        let llm = Arc::new(LlmClient::new(cfg.clone()));
        llm.reload_config(cfg.clone());
        let jev = JevClient::from_llm_config(&cfg).with_llm_fallback(llm);
        // Clear any env-inherited JEV_API_KEY in test process so LLM fallback path is exercised deterministically
        jev.cfg.write().unwrap().api_key.clear();
        jev
    }

    #[tokio::test]
    async fn llm_fallback_classifier_handles_triage_screening_skills_and_rejects_hallucinations() {
        let responses = vec![
            // 1. triage_user_turn (wrapped in markdown fence + nested answers object)
            "```json\n{\"answers\":{\"complexity\":\"deep_reasoning\",\"emotion\":{\"choice\":\"curiosity\",\"confidence\":0.91},\"intent\":\"web_research\",\"engagement\":\"eager_to_chat\",\"sycophancy_risk\":0.15,\"needs_web_search\":0.94}}\n```".to_string(),
            // 2. screen_search_candidates
            json!({
                "has_relevant": 0.92,
                "r_0": 0.84,
                "r_1": 0.81,
                "r_2": 0.78,
                "r_3": 0.12,
                "best_pick": { "choice": "r_2", "confidence": 0.88 }
            })
            .to_string(),
            // 3. select_skill (valid skill)
            json!({
                "skill_needed": 0.89,
                "skill_choice": { "choice": "paper-reader", "confidence": 0.93 }
            })
            .to_string(),
            // 4. select_skill (hallucinated choice MUST be rejected!)
            json!({
                "skill_needed": 0.95,
                "skill_choice": { "choice": "nonexistent-hallucinated-skill", "confidence": 0.99 }
            })
            .to_string(),
            // 5. screen_fetched_pages (only 2 surviving pages after deterministic pre-filter)
            json!({
                "p_0": 0.22,
                "p_1": 0.91
            })
            .to_string(),
            // 6. pick_interesting_link
            json!({
                "link_choice": { "choice": "l_1", "confidence": 0.87 }
            })
            .to_string(),
        ];

        let (port, server) = spawn_mock_openai_server(responses).await;
        let jev = make_llm_backed_jev(port, "auto");
        assert_eq!(jev.effective_backend(), "llm");

        // 0. Trivial casual chat short-circuits to heuristic in auto+llm mode (0ms, no HTTP call consumed!)
        let trivial = jev.triage_user_turn("早安呀", "愉悦", 0.5).await;
        assert_eq!(trivial.decision_source, "heuristic");
        assert!(!trivial.used_remote_jev);

        // 1. triage_user_turn hits LLM fallback
        let triage = jev
            .triage_user_turn("帮我查一下 Rust 1.88 最新特性有什么变化？", "好奇", 0.6)
            .await;
        assert_eq!(triage.decision_source, "llm");
        assert!(!triage.used_remote_jev);
        assert_eq!(triage.complexity, "deep_reasoning");
        assert_eq!(triage.instant_mood, "curiosity");
        assert_eq!(triage.intent, "web_research");
        assert_eq!(triage.engagement, "eager_to_chat");
        assert!(triage.needs_web_search > 0.9);
        assert!(triage.sycophancy_risk < 0.2);

        // 2. screen_search_candidates ranks with best_pick boost & domain diversity
        let candidates = vec![
            SearchCandidateForScreening {
                title: "Rust 1.88 Release Notes".into(),
                domain: "blog.rust-lang.org".into(),
                snippet: "Official release announcement for Rust 1.88".into(),
            },
            SearchCandidateForScreening {
                title: "Rust 1.88 Deep Dive".into(),
                domain: "blog.rust-lang.org".into(),
                snippet: "Second post on the same domain".into(),
            },
            SearchCandidateForScreening {
                title: "Rust 1.88 Changelog on GitHub".into(),
                domain: "github.com".into(),
                snippet: "Full changelog and PR list for 1.88".into(),
            },
            SearchCandidateForScreening {
                title: "Buy cheap rust remover".into(),
                domain: "spam.invalid".into(),
                snippet: "Unrelated SEO page".into(),
            },
        ];
        let screen = jev
            .screen_search_candidates("Rust 1.88 最新特性", "Rust 1.88 release notes", &candidates, 2)
            .await;
        assert_eq!(screen.source, DecisionSource::LlmFallback);
        assert!(screen.has_relevant > 0.9);
        // r_2 got boosted from 0.78 -> 0.90 (best_pick), then r_0 (0.84) from another domain; r_1 skipped by domain diversity
        assert_eq!(screen.picked_indices, vec![2, 0]);

        // 3. select_skill picks valid skill
        let skills = vec![
            ("paper-reader".to_string(), "Summarize academic PDF papers".to_string()),
            ("web-search".to_string(), "Search live news and web pages".to_string()),
        ];
        let picked = jev.select_skill("帮我精读这篇 Cryo-ET PDF 论文", &skills).await;
        assert_eq!(picked.source, DecisionSource::LlmFallback);
        assert_eq!(picked.skill_id.as_deref(), Some("paper-reader"));
        assert!(picked.needed_prob >= 0.85);

        // 4. select_skill strictly rejects hallucinated choice key
        let rejected = jev.select_skill("做个神奇操作", &skills).await;
        assert_eq!(rejected.source, DecisionSource::LlmFallback);
        assert_eq!(rejected.skill_id, None);

        // 5. screen_fetched_pages rejects tiny & captcha deterministically before LLM Noul pass
        let pages = vec![
            PageForScreening {
                title: "Short".into(),
                url: "https://tiny.example".into(),
                excerpt: "Too short".into(),
            },
            PageForScreening {
                title: "Attention Required! | Cloudflare".into(),
                url: "https://blocked.example".into(),
                excerpt: "Please verify you are human and enable javascript and cookies to continue reading this protected site.".repeat(2),
            },
            PageForScreening {
                title: "Unrelated Boilerplate".into(),
                url: "https://noise.example".into(),
                excerpt: "Welcome to our general portal with navigation links and sidebar widgets about gardening and cooking recipes for beginners.".repeat(2),
            },
            PageForScreening {
                title: "Rust 1.88 Official Release".into(),
                url: "https://blog.rust-lang.org/2025/rust-1.88".into(),
                excerpt: "Rust 1.88 stabilizes let chains in if and while expressions, naked functions, and automatic Cargo cache garbage collection.".repeat(2),
            },
        ];
        let (kept, page_source) = jev.screen_fetched_pages("Rust 1.88 特性", &pages).await;
        assert_eq!(page_source, DecisionSource::LlmFallback);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].0, 3);
        assert!(kept[0].1 > 0.85);

        // 6. pick_interesting_link filters nav/login links and returns original index
        let links = vec![
            ("Sign in".to_string(), "https://news.ycombinator.com/login".to_string()),
            ("Inside Rust's new async trait solver".to_string(), "https://example.org/rust-async".to_string()),
            ("Deep sea hydrothermal vent biology findings".to_string(), "https://example.org/deep-sea".to_string()),
        ];
        let chosen_link = jev
            .pick_interesting_link("Hacker News", "marine biology", &links)
            .await;
        assert_eq!(chosen_link, Some(2));

        server.await.unwrap();
    }

    #[tokio::test]
    async fn heuristic_backend_mode_never_calls_remote_and_produces_deterministic_results() {
        let mut cfg = LlmConfig::default();
        cfg.provider = "auto".to_string();
        cfg.openai_base_url = "http://127.0.0.1:1/v1".to_string(); // unreachable port
        cfg.jev_api_key = "fake-key".to_string();
        cfg.decision_backend = "heuristic".to_string();

        let llm = Arc::new(LlmClient::new(cfg.clone()));
        llm.reload_config(cfg.clone());
        let jev = JevClient::from_llm_config(&cfg).with_llm_fallback(llm);

        assert_eq!(jev.backend_mode(), "heuristic");
        assert_eq!(jev.effective_backend(), "heuristic");

        // ask_decoupled bails immediately in heuristic mode
        assert!(jev
            .ask_decoupled(
                &json!({}),
                &[("q".into(), JevQuestion::noul("test"))],
                Duration::from_millis(50),
                Duration::from_millis(50)
            )
            .await
            .is_err());

        // triage_user_turn runs in 0ms locally with needs_web_search populated
        let triage = jev
            .triage_user_turn("帮我搜一下今天上海天气怎么样？", "好奇", 0.5)
            .await;
        assert_eq!(triage.decision_source, "heuristic");
        assert!(!triage.used_remote_jev);
        assert!(triage.needs_web_search >= 0.8);

        // screen_search_candidates uses deterministic overlap + domain quality
        let candidates = vec![
            SearchCandidateForScreening {
                title: "Random Gardening Blog".into(),
                domain: "random.invalid".into(),
                snippet: "Growing tomatoes in summer".into(),
            },
            SearchCandidateForScreening {
                title: "Rust Async Book Official Docs".into(),
                domain: "rust-lang.org".into(),
                snippet: "Comprehensive guide to Rust async programming and futures".into(),
            },
        ];
        let screen = jev
            .screen_search_candidates("Rust async programming", "rust async", &candidates, 1)
            .await;
        assert_eq!(screen.source, DecisionSource::LocalHeuristic);
        assert_eq!(screen.picked_indices, vec![1]);

        // select_skill deterministic keyword match
        let skills = vec![
            ("headless-search".to_string(), "search live web pages and news".to_string()),
            ("diary-writer".to_string(), "write personal reflections".to_string()),
        ];
        let skill_res = jev.select_skill("use headless-search to find news", &skills).await;
        assert_eq!(skill_res.source, DecisionSource::LocalHeuristic);
        assert_eq!(skill_res.skill_id.as_deref(), Some("headless-search"));

        // pick_interesting_link picks longest substantive link skipping nav/login
        let links = vec![
            ("Login".to_string(), "https://site.example/login".to_string()),
            ("Short article".to_string(), "https://site.example/a".to_string()),
            ("Comprehensive technical breakdown of deep ocean ecosystems".to_string(), "https://site.example/b".to_string()),
        ];
        assert_eq!(
            jev.pick_interesting_link("Home", "ocean", &links).await,
            Some(2)
        );
    }

    #[test]
    fn parse_llm_classifier_json_strictly_validates_choices_and_clamps_noul() {
        let questions = vec![
            (
                "mode".to_string(),
                JevQuestion::choice("pick", [("fast", json!("f")), ("deep", json!("d"))]),
            ),
            ("prob".to_string(), JevQuestion::noul("likelihood")),
            (
                "rating".to_string(),
                JevQuestion::score("rate", [json!("low"), json!("mid"), json!("high")]),
            ),
        ];

        // Out-of-range noul clamps to [0, 1], valid choice & score parse cleanly
        let raw = r#"{"mode": "fast", "prob": 1.45, "rating": 5}"#;
        let ans = parse_llm_classifier_json(raw, &questions).unwrap();
        assert_eq!(ans.get("mode").and_then(|a| match a {
            JevAnswer::Choice { choice, .. } => Some(choice.as_str()),
            _ => None,
        }), Some("fast"));
        assert!(matches!(ans.get("prob"), Some(JevAnswer::Noul(p)) if (*p - 1.0).abs() < 1e-9));
        assert!(matches!(ans.get("rating"), Some(JevAnswer::Score { score, .. }) if (*score - 2.0).abs() < 1e-9));

        // Hallucinated choice alone yields Err (zero valid answers)
        let bad_only = r#"{"mode": "invented_choice"}"#;
        assert!(parse_llm_classifier_json(bad_only, &questions).is_err());
    }
}
