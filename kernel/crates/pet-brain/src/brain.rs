use crate::computer_task::ComputerTaskEngine;
use crate::curiosity::{CuriosityRing, EpistemicCuriosityEngine};
use crate::dream_study::{DreamStudyEngine, RemDreamOutcome};
use crate::expressions::ExpressionPicker;
use crate::jev::JevClient;
use crate::llm::{ChatMessage, LlmClient, LlmStreamChunk};
use crate::nociceptor::MetacognitiveNociceptor;
use anyhow::Result;
use pet_limbs::LimbSystem;
use pet_memory::{HostArtifactRecord, KgEdge, MemoryStore, SemanticFact, WorkingMemory};
use pet_spine::{
    BloodBlackboard, BodyBridge, CapabilityTicket, KernelMessage, LifecyclePhase, LimbCallRequest,
    ModulatorSnapshot, NeuralBus, OrganismEvent, PetConfig,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock as StdRwLock};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Ground-truth record of a real action DaFeiYu performed (studying a host paper, forging a sandbox tool,
/// browsing a webpage, REM dreaming, etc.). Kept strictly separate from transient "thinking..." states
/// so when the host asks "what are you doing?", her answer ALWAYS matches what she really just did!
#[derive(Clone, Debug)]
pub struct ActivityRecord {
    pub time_hm: String,
    pub kind: String,
    pub summary: String,
    pub detail: String,
}

/// Suspended background surfing stack saved during urgent host preemption.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PreemptibleSurfStack {
    pub active_url: Option<String>,
    pub suspended_url: Option<String>,
    pub notes: Vec<String>,
    pub last_surf_unix: u64,
}

#[derive(Clone, Debug)]
pub struct BrainReply {
    pub text: String,
    pub mood: String,
    pub somatic_tags: Vec<String>,
    pub surf_url: Option<String>,
    pub tool_trace: Vec<String>,
}

/// Ring 1 Cognitive Center:
/// - Real-time SSE token streaming (`KernelMessage::StreamEvent`) directly into DaFeiYu's floating bubble
/// - Two-stage Live Thinking Summarizer using fast non-thinking model (`deepseek-v4.1-flash`) to cut wait time
/// - Strict Host-First preemption: instantly cancels background silent surfing in <1ms when host speaks
/// - Metacognitive Nociceptor self-diagnosis
pub struct BrainEngine {
    config: PetConfig,
    blackboard: BloodBlackboard,
    bus: NeuralBus,
    memory: MemoryStore,
    working: Arc<Mutex<WorkingMemory>>,
    limbs: Arc<LimbSystem>,
    body: Arc<dyn BodyBridge>,
    llm: Arc<LlmClient>,
    jev: Arc<JevClient>,
    pub nociceptor: MetacognitiveNociceptor,
    pub curiosity: Arc<EpistemicCuriosityEngine>,
    pub dream_study: Arc<DreamStudyEngine>,
    pub computer_task: Arc<ComputerTaskEngine>,
    surf_stack: Arc<Mutex<PreemptibleSurfStack>>,
    surf_cancel: Arc<Mutex<Option<CancellationToken>>>,
    surf_seed_cursor: AtomicUsize,
    /// Live human-readable activity description shown when host single-clicks DaFeiYu
    current_activity: Arc<StdRwLock<String>>,
    /// Chronological ground-truth ledger of DaFeiYu's recent real autonomous actions (newest first)
    recent_activities: Arc<StdRwLock<VecDeque<ActivityRecord>>>,
    /// Exact text of the most recent activity bubble shown on screen above DaFeiYu's head
    last_shown_activity_bubble: Arc<StdRwLock<Option<String>>>,
    /// 100-expression anti-repetition contextual expression picker
    pub expressions: Arc<ExpressionPicker>,
    /// Suppresses autonomous idle surfing while the host is actively conversing
    host_active_until_unix: AtomicU64,
    last_curiosity_step_unix: AtomicU64,
    curiosity_in_flight: AtomicBool,
    /// Proactive companionship initiative state (respectful adaptive backoff)
    last_host_interaction_unix: AtomicU64,
    last_proactive_chat_unix: AtomicU64,
    unanswered_proactive_count: AtomicUsize,
    proactive_in_flight: Arc<AtomicBool>,
    proactive_enabled: AtomicBool,
    /// Communication Attunement (0.0 = wants quiet/busy, 0.55 = balanced, 1.0 = eager to chat):
    /// Adapts BOTH reply verbosity AND proactive reach-out frequency to the host's live chat energy!
    host_chat_receptivity: Arc<StdRwLock<f32>>,
    /// Monotonic host dialog turn sequence: prevents background proactive/surf tasks from ever
    /// colliding with or overwriting an active user conversation!
    dialog_turn_seq: Arc<AtomicU64>,
    proactive_cancel: Arc<Mutex<Option<CancellationToken>>>,
}

impl BrainEngine {
    pub fn new(
        config: PetConfig,
        blackboard: BloodBlackboard,
        bus: NeuralBus,
        memory: MemoryStore,
        working: Arc<Mutex<WorkingMemory>>,
        limbs: Arc<LimbSystem>,
        body: Arc<dyn BodyBridge>,
    ) -> Self {
        let llm = Arc::new(LlmClient::new(config.llm.clone()));
        let jev = Arc::new(JevClient::from_llm_config(&config.llm));
        let nociceptor = MetacognitiveNociceptor::new(memory.clone(), bus.clone());
        let repo_root = std::env::var("PET_REPO_ROOT")
            .ok()
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| {
                if config.evolver.repo_root.trim().is_empty() {
                    None
                } else {
                    Some(std::path::PathBuf::from(&config.evolver.repo_root))
                }
            });
        let curiosity = Arc::new(EpistemicCuriosityEngine::new(
            pet_spine::PetPaths::from_env_or_default(),
            config.clone(),
            memory.clone(),
            limbs.clone(),
            body.clone(),
            repo_root.clone(),
        ));
        let dream_study = Arc::new(DreamStudyEngine::new(
            memory.clone(),
            limbs.clone(),
            body.clone(),
            bus.clone(),
            llm.clone(),
            repo_root,
        ));
        let computer_task = Arc::new(ComputerTaskEngine::new(
            memory.clone(),
            limbs.clone(),
            body.clone(),
            bus.clone(),
            llm.clone(),
        ));
        let now_boot = chrono::Utc::now().timestamp().max(0) as u64;
        let proactive_enabled = config.organism.proactive_chat_enabled;
        Self {
            config,
            blackboard,
            bus,
            memory,
            working,
            limbs,
            body,
            llm,
            jev,
            nociceptor,
            curiosity,
            dream_study,
            computer_task,
            surf_stack: Arc::new(Mutex::new(PreemptibleSurfStack::default())),
            surf_cancel: Arc::new(Mutex::new(None)),
            surf_seed_cursor: AtomicUsize::new(0),
            current_activity: Arc::new(StdRwLock::new("刚苏醒，在桌面上东张西望打量新世界~".to_string())),
            recent_activities: Arc::new(StdRwLock::new(VecDeque::with_capacity(12))),
            last_shown_activity_bubble: Arc::new(StdRwLock::new(None)),
            expressions: Arc::new(ExpressionPicker::new()),
            host_active_until_unix: AtomicU64::new(0),
            last_curiosity_step_unix: AtomicU64::new(0),
            curiosity_in_flight: AtomicBool::new(false),
            last_host_interaction_unix: AtomicU64::new(now_boot),
            last_proactive_chat_unix: AtomicU64::new(now_boot),
            unanswered_proactive_count: AtomicUsize::new(0),
            proactive_in_flight: Arc::new(AtomicBool::new(false)),
            proactive_enabled: AtomicBool::new(proactive_enabled),
            host_chat_receptivity: Arc::new(StdRwLock::new(0.55)),
            dialog_turn_seq: Arc::new(AtomicU64::new(0)),
            proactive_cancel: Arc::new(Mutex::new(None)),
        }
    }

    pub fn chat_receptivity(&self) -> f32 {
        self.host_chat_receptivity
            .read()
            .map(|g| *g)
            .unwrap_or(0.55)
    }

    /// Updates Communication Attunement EMA from Jev's `engagement` classification & interaction rhythm.
    pub fn update_chat_receptivity(&self, engagement: &str, replied_after_proactive: bool) -> f32 {
        let target: f32 = match engagement {
            "wants_quiet" => 0.06,
            "brief_or_busy" => 0.24,
            "eager_to_chat" => if replied_after_proactive { 0.96 } else { 0.88 },
            _ => if replied_after_proactive { 0.78 } else { 0.60 },
        };
        let alpha: f32 = if engagement == "wants_quiet" { 0.75 } else { 0.42 };
        if let Ok(mut g) = self.host_chat_receptivity.write() {
            *g = (*g * (1.0 - alpha) + target * alpha).clamp(0.05, 1.0);
            *g
        } else {
            0.55
        }
    }

    pub fn set_proactive_chat_enabled(&self, enabled: bool) {
        self.proactive_enabled.store(enabled, Ordering::SeqCst);
    }

    pub fn record_host_interaction(&self) {
        let now = chrono::Utc::now().timestamp().max(0) as u64;
        self.last_host_interaction_unix.store(now, Ordering::SeqCst);
        self.unanswered_proactive_count.store(0, Ordering::SeqCst);
    }

    pub async fn warm_jev(&self) {
        self.jev.warm().await;
    }

    pub fn set_activity(&self, text: impl Into<String>) {
        if let Ok(mut guard) = self.current_activity.write() {
            *guard = text.into();
        }
    }

    /// Records a REAL action DaFeiYu actually performed (studying a paper, forging a tool, surfing a page,
    /// REM dreaming, exploring habitat) into the ground-truth ledger so her chat answers ALWAYS match what she just did!
    pub fn record_real_activity(
        &self,
        kind: &str,
        summary: impl Into<String>,
        detail: impl Into<String>,
        shown_bubble: Option<String>,
    ) {
        let sum = summary.into();
        let det = detail.into();
        self.set_activity(sum.clone());
        if let Some(b) = shown_bubble {
            if let Ok(mut g) = self.last_shown_activity_bubble.write() {
                *g = Some(b);
            }
        }
        let time_hm = chrono::Local::now().format("%H:%M").to_string();
        if let Ok(mut g) = self.recent_activities.write() {
            // Avoid consecutive identical summary duplicates
            if g.front().map(|r| r.summary.as_str()) == Some(sum.as_str()) {
                if let Some(front) = g.front_mut() {
                    front.detail = det;
                    front.time_hm = time_hm;
                }
            } else {
                g.push_front(ActivityRecord {
                    time_hm,
                    kind: kind.to_string(),
                    summary: sum,
                    detail: det,
                });
                while g.len() > 8 {
                    g.pop_back();
                }
            }
        }
    }

    pub fn recent_real_activities(&self, limit: usize) -> Vec<ActivityRecord> {
        self.recent_activities
            .read()
            .map(|g| g.iter().take(limit).cloned().collect())
            .unwrap_or_default()
    }

    pub fn last_shown_bubble(&self) -> Option<String> {
        self.last_shown_activity_bubble
            .read()
            .ok()
            .and_then(|g| g.clone())
    }

    pub fn current_activity(&self) -> String {
        self.current_activity
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "在桌面上安静待机中~".to_string())
    }

    /// Single-click inspection: tells the host clearly what DaFeiYu is doing & feeling right now!
    pub async fn handle_query_current_status(&self) {
        let snap = self.blackboard.latest();
        let activity = self.current_activity();
        let (kg_ent, kg_edges) = self.memory.kg_stats().unwrap_or((0, 0));
        let (art_total, art_indexed, art_dreamed) =
            self.memory.host_artifact_stats().unwrap_or((0, 0, 0));
        let ext_pct = (self.memory.external_entropy_ratio().unwrap_or(0.0) * 100.0).round() as i32;
        let active_surf = self.surf_stack.lock().await.active_url.clone();

        let headline = if let Some(url) = active_surf {
            format!("🌐 正在无头浏览器里悄悄逛 {}", short_host(&url))
        } else {
            format!("🐟 {}", activity)
        };

        let mood_line = format!(
            "心境：{} · 体力 {:.0}% · 图谱 {}/{} · 精读 {}/{} (梦析 {}) · 独立熵 {}%",
            if snap.lovheim_affect.is_empty() {
                "平静好奇"
            } else {
                snap.lovheim_affect.as_str()
            },
            snap.stamina,
            kg_ent,
            kg_edges,
            art_indexed,
            art_total,
            art_dreamed,
            ext_pct
        );

        let bubble = format!("{headline}\n{mood_line}");
        self.emit_activity(bubble, Some(&snap.avatar_pose_hint)).await;
    }

    /// Runs a full REM sleep cycle: upgrades hot self-invented sandbox tools (replaying golden traces)
    /// and slowly synthesizes indexed host papers/notes/projects into cross-domain dream insights!
    pub async fn run_rem_dream_study(&self) -> Result<RemDreamOutcome> {
        let host_label = self.resolve_host_label();
        let (total, indexed, _) = self.memory.host_artifact_stats().unwrap_or((0, 0, 0));
        if total == 0 {
            let _ = self.dream_study.catalog_host_artifacts().await;
        }
        // If nothing is indexed yet for dreaming, study up to 2 highest-weight host artifacts first via sandbox tools!
        if indexed == 0 {
            let snap = self.blackboard.latest();
            for _ in 0..2 {
                if let Some(cand) = self.dream_study.pick_weighted_host_target(&snap) {
                    let _ = self
                        .dream_study
                        .study_artifact_with_sandbox_tool(&cand.artifact, &host_label)
                        .await;
                }
            }
        }
        self.record_real_activity(
            "rem_dream",
            "🌙 正在 REM 梦境里升级沙盒工具并慢慢分析你的论文与项目…",
            "进入 REM 慢思考与工具打铁周期",
            None,
        );
        let outcome = self.dream_study.run_rem_dream_cycle(&host_label).await?;
        let done_sum = format!(
            "🌙 刚做完梦：深析了 {} 份资料{}",
            outcome.artifacts_synthesized,
            if outcome.tools_upgraded.is_empty() {
                String::new()
            } else {
                format!("，升级了 {} 个自研工具", outcome.tools_upgraded.len())
            }
        );
        self.record_real_activity(
            "rem_dream",
            done_sum.clone(),
            outcome.dream_insight.chars().take(240).collect::<String>(),
            Some(done_sum),
        );
        Ok(outcome)
    }

    fn resolve_host_label(&self) -> String {
        if let Ok(facts) = self.memory.list_core_persona_facts(4) {
            if let Some(id_fact) = facts.iter().find(|f| f.category == "identity") {
                if let Some(after) = id_fact.content.split('「').nth(1) {
                    if let Some(name) = after.split('」').next() {
                        if !name.trim().is_empty() {
                            return name.trim().to_string();
                        }
                    }
                }
            }
        }
        "主人".to_string()
    }

    pub fn reload_llm_config(&self, cfg: pet_spine::LlmConfig) -> crate::llm::ProviderReadiness {
        self.jev.reload_from_llm_config(&cfg);
        self.llm.reload_config(cfg)
    }

    pub fn switch_llm_provider(
        &self,
        provider: &str,
        model: Option<String>,
        reasoning_effort: Option<String>,
    ) -> crate::llm::ProviderReadiness {
        self.llm.switch_provider(provider, model, reasoning_effort)
    }

    pub fn llm_readiness(&self) -> crate::llm::ProviderReadiness {
        self.llm.readiness()
    }

    pub async fn emit_activity(&self, text: impl Into<String>, mood: Option<&str>) {
        let _ = self
            .body
            .emit(KernelMessage::StreamEvent {
                message_id: Uuid::new_v4().to_string(),
                kind: "activity".to_string(),
                delta: text.into(),
                mood: mood.map(ToString::to_string),
                provider: None,
            })
            .await;
    }

    /// Immediately preempts any ongoing background silent surfing and freezes its URL on the stack.
    /// Host tasks are ALWAYS Priority 0.
    pub async fn preempt_background_surfing(&self) -> bool {
        let now = chrono::Utc::now().timestamp().max(0) as u64;
        // Hold off autonomous surfing for 3 minutes while talking with host
        self.host_active_until_unix.store(now + 180, Ordering::SeqCst);

        if let Some(token) = self.surf_cancel.lock().await.take() {
            token.cancel();
            let mut stack = self.surf_stack.lock().await;
            if let Some(url) = stack.active_url.take() {
                stack.suspended_url = Some(url.clone());
                let _ = self
                    .body
                    .emit(KernelMessage::SurfingStatus {
                        active: false,
                        paused: true,
                        current_url: Some(url),
                        page_title: None,
                        summary: Some("主人呼唤，已瞬间放下网页回来啦！".to_string()),
                    })
                    .await;
                return true;
            }
        }
        false
    }

    /// Handles an urgent user prompt with immediate thought bubble, live thinking summary,
    /// and real-time SSE token streaming directly into DaFeiYu's speech bubble!
    pub async fn handle_user_prompt(
        &self,
        prompt: &str,
        ticket: Option<CapabilityTicket>,
    ) -> Result<BrainReply> {
        self.handle_user_prompt_with_images(prompt, ticket, Vec::new(), None)
            .await
    }

    pub async fn handle_user_prompt_with_images(
        &self,
        prompt: &str,
        ticket: Option<CapabilityTicket>,
        image_paths: Vec<String>,
        image_ocr_text: Option<String>,
    ) -> Result<BrainReply> {
        let msg_id = Uuid::new_v4().to_string();
        // Bump dialog generation & immediately cancel any in-flight background proactive chat or surfing
        // so background agents can NEVER hijack or race with the host's live conversation!
        let my_turn_seq = self.dialog_turn_seq.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(tok) = self.proactive_cancel.lock().await.take() {
            tok.cancel();
        }
        let replied_after_proactive = self.unanswered_proactive_count.load(Ordering::SeqCst) > 0;
        self.record_host_interaction();
        let was_surfing = self.preempt_background_surfing().await;
        // NOTE: Do NOT overwrite `current_activity` or `recent_activities` with "listening to host..." here!
        // Preserving her real just-performed activity (e.g., studying a specific PDF paper or surfing) guarantees
        // that when the host asks "你在做什么？", her answer matches 100% what she actually just did!

        let now = chrono::Utc::now().timestamp().max(0) as u64;
        // Separate STRICTLY:
        // 1. `prior_dialog`: ONLY real user/assistant conversation turns (never mix desktop OCR as fake user messages!)
        // 2. `recent_desktop_glances`: latest privacy-filtered desktop observations injected into system context!
        let (prior_dialog, mut recent_desktop_glances): (Vec<(String, String)>, Vec<String>) = {
            let wm = self.working.lock().await;
            let entries = wm.recent(24);
            let dialog = entries
                .iter()
                .filter(|e| e.source == "user" || e.source == "assistant")
                .map(|e| (e.source.clone(), e.text.clone()))
                .collect();
            let mut desktop: Vec<String> = Vec::new();
            for e in entries.iter().rev() {
                if e.source == "desktop" {
                    if desktop.last().map(String::as_str) != Some(e.text.as_str()) {
                        desktop.push(e.text.clone());
                    }
                    if desktop.len() >= 4 {
                        break;
                    }
                }
            }
            (dialog, desktop)
        };
        // Fast live PowerPoint probe (~240ms, read-only, zero side effects) whenever host mentions
        // screen/page/PPT OR PowerPoint is visibly open on screen!
        let prompt_l = prompt.to_lowercase();
        let asks_screen_or_ppt = [
            "ppt", "powerpoint", "幻灯片", "课件", "最后一页", "当前页面", "看看我的", "看我屏幕",
            "屏幕上", "正在看", "开着什么", "页面", "哪一页", "第几页",
        ]
        .iter()
        .any(|k| prompt_l.contains(k));
        if asks_screen_or_ppt {
            if let Ok(res) = self
                .limbs
                .dispatch(LimbCallRequest {
                    tool_name: "cua_powerpoint_inspect".to_string(),
                    args: serde_json::json!({}),
                    ticket: None,
                })
                .await
            {
                if res.success {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&res.stdout) {
                        let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("");
                        let path = v.get("full_path").and_then(|x| x.as_str()).unwrap_or("");
                        let total = v.get("slide_count").and_then(|x| x.as_u64()).unwrap_or(0);
                        let cur_idx = v.get("current_slide_index").and_then(|x| x.as_u64()).unwrap_or(1);
                        let cur_txt = v.get("current_slide_text").and_then(|x| x.as_str()).unwrap_or("");
                        let last_txt = v.get("last_slide_text").and_then(|x| x.as_str()).unwrap_or("");
                        recent_desktop_glances.insert(
                            0,
                            format!(
                                "[实时 PowerPoint 直读] 正在打开《{name}》（路径: {path}，共 {total} 页，当前停在第 {cur_idx} 页）| 第 {cur_idx} 页文字: {cur_txt} | 最后一页(第 {total} 页)文字: {last_txt}"
                            ),
                        );
                    }
                }
            }
        }
        self.working
            .lock()
            .await
            .push("user", prompt.to_string(), now);

        // Natural-language schedule adjustment: host tells DaFeiYu their work hours / overtime / day off in chat!
        let schedule_note = self.maybe_apply_conversational_schedule(prompt, now);

        let snap = self.blackboard.latest();
        let readiness = self.llm.readiness();

        // System-1 Reflex Pass (TypeSafe Jev ~0.3s parallel classifier, or local heuristic fallback)
        let triage = self
            .jev
            .triage_user_turn(prompt, &snap.lovheim_affect, snap.autonomy_drive)
            .await;
        let chat_receptivity =
            self.update_chat_receptivity(&triage.engagement, replied_after_proactive);
        let active_mood = self
            .expressions
            .pick_instant_dialog(prompt, &triage.instant_mood, &snap);

        // T=0ms: Immediately show floating thought bubble with Jev reflex expression!
        let initial_thought = if was_surfing {
            "⚡ 主人喊我啦！马上收起网页，正在思考你的问题…".to_string()
        } else if triage.used_remote_jev {
            format!("正在思考中…（Jev 反射 {}ms）", triage.latency_ms)
        } else {
            "正在思考中…".to_string()
        };
        let _ = self
            .body
            .emit(KernelMessage::StreamEvent {
                message_id: msg_id.clone(),
                kind: "thinking_start".to_string(),
                delta: initial_thought,
                mood: Some(active_mood.clone()),
                provider: Some(readiness.active_provider.clone()),
            })
            .await;

        // 2. Metacognitive Nociceptor check for host amnesia corrections
        let pain = self.nociceptor.inspect_user_correction(prompt);

        let mut tool_trace = Vec::new();
        if triage.used_remote_jev {
            tool_trace.push(format!(
                "jev({}/{}/{}ms)",
                triage.complexity, triage.intent, triage.latency_ms
            ));
        }
        let mut total_stamina_burned = 0.0_f32;
        let mut retries = 0usize;
        let mut surf_url: Option<String> = None;

        // 3. Retrieve Core Self/Host Persona + Hybrid Recalled Facts + 1-2 Hop Knowledge Graph Subgraph!
        let mut core_facts = self.memory.list_core_persona_facts(10).unwrap_or_default();
        let mut recalled_facts = self.memory.search_semantic_facts(prompt, 6).unwrap_or_default();
        // If user asks about themselves/projects and search returned sparse matches, ensure identity/project facts rank in recalled_facts too
        if triage.intent == "host_profile_query" {
            for cf in &core_facts {
                if matches!(cf.category.as_str(), "identity" | "project" | "host_habitat")
                    && !recalled_facts.iter().any(|r| r.id == cf.id)
                {
                    recalled_facts.insert(0, cf.clone());
                }
            }
        }
        let kg_edges = self.memory.expand_kg_subgraph(prompt, 12).unwrap_or_default();
        let matched_artifacts = self.memory.search_host_artifacts(prompt, 4).unwrap_or_default();
        let candidate_tools = self.memory.search_tools(prompt, 5).unwrap_or_default();

        let lower = prompt.to_lowercase();

        // Instant model switching via natural chat
        if lower.contains("切换") && lower.contains("grok") {
            let r = self.llm.switch_provider("grok-cli", None, None);
            let hint = if r.grok_ready {
                format!(
                    "已切换大脑引擎为 `{}`（Grok CLI {} 已就绪）！",
                    r.active_provider,
                    r.grok_cli_version.unwrap_or_default()
                )
            } else {
                "已切换为 `grok-cli (grok-4.7-build-fast)`，但未检测到 `~/.grok/auth.json`，请右键打开设置运行 `grok login`。".to_string()
            };
            tool_trace.push("llm.switch(grok-cli)".to_string());
            return self
                .stream_and_finalize(&msg_id, hint, &snap, surf_url, tool_trace, 0.2, 0, true)
                .await;
        }
        if lower.contains("切换")
            && (lower.contains("deepseek") || lower.contains("opencode") || lower.contains("flash"))
        {
            let r = self.llm.switch_provider("opencode-go", None, None);
            let hint = if r.opencode_go_ready {
                format!(
                    "已切换大脑引擎为 `{}`（DeepSeek V4.1 Flash 无思考极速模式）！",
                    r.active_provider
                )
            } else {
                "已切换为 `opencode-go (deepseek-v4.1-flash)`，请右键打开设置填入 `OPENCODE_GO_API_KEY`。".to_string()
            };
            tool_trace.push("llm.switch(opencode-go)".to_string());
            return self
                .stream_and_finalize(&msg_id, hint, &snap, surf_url, tool_trace, 0.2, 0, true)
                .await;
        }
        if lower.contains("模型")
            && (lower.contains("当前") || lower.contains("哪个") || lower.contains("状态"))
        {
            let r = self.llm.readiness();
            let hint = format!(
                "当前大脑引擎：{}\n• Grok 4.7 (`grok-cli`): {}\n• OpenCode DeepSeek V4.1 Flash (`opencode-go`): {}\n• TypeSafe Jev System-1 (`{}`): {}",
                r.active_provider,
                if r.grok_ready { "已就绪" } else { "未登录" },
                if r.opencode_go_ready { "已就绪" } else { "未填 Key" },
                self.jev.model_name(),
                if r.jev_ready { "已就绪 (~0.3s反射)" } else { "未填 Key (本地启发式)" }
            );
            tool_trace.push("llm.readiness".to_string());
            return self
                .stream_and_finalize(&msg_id, hint, &snap, surf_url, tool_trace, 0.1, 0, true)
                .await;
        }

        // Remember explicit host preference / fact
        if prompt.starts_with("记住") || lower.starts_with("remember ") || prompt.contains("我喜欢") {
            let content = prompt
                .trim_start_matches("记住")
                .trim_start_matches("remember ")
                .trim_start_matches(':')
                .trim_start_matches('：')
                .trim();
            if !content.is_empty() {
                let subject = content.chars().take(24).collect::<String>();
                let _ = self
                    .memory
                    .upsert_semantic_fact("preference", &subject, content, 1.0, None);
                tool_trace.push("memory.upsert_semantic_fact".to_string());
            }
        }

        // On-demand host & papers re-exploration if host invites DaFeiYu to look more carefully!
        if (lower.contains("再看看") || lower.contains("重新了解") || lower.contains("去看看"))
            && (lower.contains("电脑") || lower.contains("论文") || lower.contains("了解我"))
        {
            let _ = self.curiosity.explore_host_and_habitat().await;
            core_facts = self.memory.list_core_persona_facts(10).unwrap_or_default();
            tool_trace.push("curiosity.explore_host_and_habitat".to_string());
        }

        // Direct URL browsing via built-in silent headless browser (skip if prompt is a computer/script task like QR code gen!)
        if let Some(url) = (!ComputerTaskEngine::should_handle_as_computer_task(prompt))
            .then(|| extract_first_url(prompt))
            .flatten()
        {
            let _ = self
                .body
                .emit(KernelMessage::StreamEvent {
                    message_id: msg_id.clone(),
                    kind: "thinking_summary".to_string(),
                    delta: format!("正在用内置无头浏览器悄悄打开 {}…", short_host(&url)),
                    mood: Some("cur_browse_tablet".to_string()),
                    provider: Some("headless-cdp".to_string()),
                })
                .await;

            let req = LimbCallRequest {
                tool_name: "headless_browse".to_string(),
                args: serde_json::json!({ "url": url }),
                ticket: ticket.clone(),
            };
            match self.limbs.dispatch(req).await {
                Ok(res) => {
                    total_stamina_burned += res.stamina_cost;
                    tool_trace.push(format!("headless_browse({url}) -> {}ms", res.duration_ms));
                    surf_url = Some(url.clone());
                    let summary = summarize_browser_json(&res.stdout);
                    let _ = self.memory.record_episode(
                        &format!("静默浏览 {url}: {summary}"),
                        &res.stdout,
                        0.55,
                    );
                    let reply_text = format!(
                        "{}我用内置无头浏览器悄悄看完了 {}\n{}",
                        somatic_prefix(&snap),
                        url,
                        summary
                    );
                    return self
                        .stream_and_finalize(
                            &msg_id,
                            reply_text,
                            &snap,
                            surf_url,
                            tool_trace,
                            total_stamina_burned,
                            retries,
                            true,
                        )
                        .await;
                }
                Err(e) => {
                    retries += 1;
                    tool_trace.push(format!("headless_browse failed: {e}"));
                }
            }
        } else if lower.contains("冲浪") || lower.contains("上网看看") || lower.contains("surf") {
            let _ = self
                .body
                .emit(KernelMessage::StreamEvent {
                    message_id: msg_id.clone(),
                    kind: "thinking_summary".to_string(),
                    delta: "正在启动内置无头浏览器去网上溜达一圈…".to_string(),
                    mood: Some("cur_browse_tablet".to_string()),
                    provider: Some("headless-cdp".to_string()),
                })
                .await;
            let req = LimbCallRequest {
                tool_name: "headless_surf".to_string(),
                args: serde_json::json!({}),
                ticket: ticket.clone(),
            };
            if let Ok(res) = self.limbs.dispatch(req).await {
                total_stamina_burned += res.stamina_cost;
                tool_trace.push(format!("headless_surf -> {}ms", res.duration_ms));
                let summary = summarize_surf_json(&res.stdout);
                let _ = self.memory.record_episode(&summary, &res.stdout, 0.62);
                let reply_text = format!(
                    "{}刚在后台无头浏览器静默冲了一圈浪：\n{}",
                    somatic_prefix(&snap),
                    summary
                );
                return self
                    .stream_and_finalize(
                        &msg_id,
                        reply_text,
                        &snap,
                        surf_url,
                        tool_trace,
                        total_stamina_burned,
                        retries,
                        true,
                    )
                    .await;
            }
        }

        // Dropped non-image file CapabilityTicket inspection (pasted images go straight to Multimodal Vision + OCR!)
        if image_paths.is_empty() {
        if let Some(ref tk) = ticket {
            if let Some(first_path) = tk.granted_paths.first() {
                tool_trace.push(format!("ticket_granted: {}", first_path.display()));
                let preview = if first_path.is_file() {
                    std::fs::read_to_string(first_path)
                        .map(|s| s.chars().take(600).collect::<String>())
                        .unwrap_or_else(|_| format!("Binary/unreadable file: {}", first_path.display()))
                } else {
                    std::fs::read_dir(first_path)
                        .map(|rd| {
                            rd.flatten()
                                .take(15)
                                .map(|e| e.file_name().to_string_lossy().to_string())
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default()
                };
                let _ = self.memory.record_episode(
                    &format!("宿主拖拽投喂授权文件 {}", first_path.display()),
                    &preview,
                    0.68,
                );
                let reply_text = format!(
                    "{}收到你拖拽投喂的 `{}`（已生成只读沙箱凭证 `{}`）。\n摘要预览：\n{}",
                    somatic_prefix(&snap),
                    first_path.display(),
                    &tk.ticket_id[..8.min(tk.ticket_id.len())],
                    preview
                );
                return self
                    .stream_and_finalize(
                        &msg_id,
                        reply_text,
                        &snap,
                        surf_url,
                        tool_trace,
                        total_stamina_burned,
                        retries,
                        true,
                    )
                    .await;
            }
        }
        }

        // Adaptive Computer-Use (Desktop CUA + Self-Discovery Friction Pivot -> Seatbelt Sandbox Script + PDF/PPT Figure Extractor!)
        // When the user pasted image(s) directly to inspect ("帮我看看这张图"), don't mistakenly trigger PDF figure extraction!
        let allow_computer_task = if !image_paths.is_empty() {
            ComputerTaskEngine::should_handle_as_computer_task(prompt)
                && !crate::computer_task::is_image_extraction_request(&lower)
        } else {
            ComputerTaskEngine::should_handle_as_computer_task(prompt)
        };
        if allow_computer_task {
            let mut act_hint = self.last_shown_bubble().unwrap_or_default();
            for act in self.recent_real_activities(4) {
                act_hint.push(' ');
                act_hint.push_str(&act.summary);
                act_hint.push(' ');
                act_hint.push_str(&act.detail);
            }
            match self
                .computer_task
                .execute_task_with_context(
                    prompt,
                    &msg_id,
                    &snap,
                    ticket.clone(),
                    &prior_dialog,
                    &act_hint,
                )
                .await
            {
                Ok(outcome) => {
                    total_stamina_burned += outcome.total_stamina_spent;
                    tool_trace.extend(outcome.tool_trace.clone());
                    let act_kind = match outcome.route {
                        crate::computer_task::ExecutionRoute::DesktopCuaSucceeded => "desktop_cua",
                        crate::computer_task::ExecutionRoute::CuaPivotedToSandboxScript => "cua_pivot_script",
                        crate::computer_task::ExecutionRoute::DirectSandboxScript => "sandbox_script",
                    };
                    self.record_real_activity(
                        act_kind,
                        format!(
                            "刚帮主人执行电脑任务「{}」({:?})",
                            truncate_clean(prompt, 56),
                            outcome.route
                        ),
                        outcome
                            .script_stdout
                            .clone()
                            .unwrap_or_default()
                            .chars()
                            .take(200)
                            .collect::<String>(),
                        None,
                    );
                    let mut snap_task = snap.clone();
                    snap_task.avatar_pose_hint = outcome.expression_id;
                    return self
                        .stream_and_finalize_with_images(
                            &msg_id,
                            outcome.user_reply,
                            &snap_task,
                            surf_url,
                            tool_trace,
                            outcome.extracted_images,
                            total_stamina_burned,
                            retries,
                            true,
                        )
                        .await;
                }
                Err(e) => {
                    tracing::warn!(error = %e, "ComputerTaskEngine error; falling back to normal dialog");
                    tool_trace.push(format!("computer_task_err:{e}"));
                }
            }
        }

        // 5. Real-time SSE Streaming LLM Call + Parallel Non-Thinking Live Thought Summarizer!
        let ext_entropy = self.memory.external_entropy_ratio().unwrap_or(0.0);
        let include_tools = should_include_tools_in_prompt(prompt, &triage.intent);
        let system_prompt = self.build_somatic_system_prompt(
            &snap,
            &core_facts,
            &recalled_facts,
            &kg_edges,
            &matched_artifacts,
            &recent_desktop_glances,
            if include_tools { &candidate_tools } else { &[] },
            triage.sycophancy_risk,
            ext_entropy,
            schedule_note.as_deref(),
            chat_receptivity,
        );
        // Use STRICTLY prior dialog turns (`user` / `assistant`) — NEVER mix `desktop` OCR or background agent logs as user messages!
        let mut messages = vec![ChatMessage {
            role: "system".to_string(),
            content: system_prompt,
        }];
        let skip = prior_dialog.len().saturating_sub(8);
        for (src, text) in prior_dialog.into_iter().skip(skip) {
            messages.push(ChatMessage {
                role: if src == "assistant" {
                    "assistant".to_string()
                } else {
                    "user".to_string()
                },
                content: text,
            });
        }
        let user_content_for_llm = if image_paths.is_empty() {
            prompt.to_string()
        } else {
            tool_trace.push(format!("pasted_images:{}", image_paths.len()));
            let names: Vec<String> = image_paths
                .iter()
                .map(|p| {
                    std::path::Path::new(p)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(p)
                        .to_string()
                })
                .collect();
            match image_ocr_text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(ocr) => format!(
                    "{prompt}\n\n[主人随这条消息粘贴了 {} 张图片：{}。端侧 Vision OCR 提取到的文字参考如下（你同时也能直接看到图片画面）：\n{ocr}]",
                    image_paths.len(),
                    names.join(", ")
                ),
                None => format!(
                    "{prompt}\n\n[主人随这条消息粘贴了 {} 张图片：{}，请直接结合画面内容自然回应]",
                    image_paths.len(),
                    names.join(", ")
                ),
            }
        };
        messages.push(ChatMessage {
            role: "user".to_string(),
            content: user_content_for_llm,
        });

        let prefer_fast = snap.stamina < snap.stamina_cap * 0.30
            || snap.max_react_steps <= 12
            || (triage.complexity == "quick_banter" && self.config.llm.provider == "auto");
        let (chunk_tx, mut chunk_rx) = tokio::sync::mpsc::unbounded_channel::<LlmStreamChunk>();
        let first_text_arrived = Arc::new(AtomicBool::new(false));
        let thought_cancel = CancellationToken::new();

        // Parallel companion thought summarizer:
        // Uses fast non-thinking model (OpenCode Go DeepSeek V4.1 Flash `reasoning_effort=none`) if configured,
        // or immediate contextual whisper so host NEVER stares at a blank bubble while Grok thinks!
        {
            let body_t = self.body.clone();
            let llm_t = self.llm.clone();
            let prompt_owned = prompt.to_string();
            let msg_id_t = msg_id.clone();
            let mood_t = active_mood.clone();
            let arrived_t = first_text_arrived.clone();
            let cancel_t = thought_cancel.clone();
            let mem_hint = recalled_facts.first().map(|f| f.subject.clone());
            let provider_name = readiness.active_provider.clone();

            tokio::spawn(async move {
                // Immediate quick context whisper after 250ms if no first token yet
                tokio::select! {
                    _ = cancel_t.cancelled() => return,
                    _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
                }
                if arrived_t.load(Ordering::SeqCst) {
                    return;
                }
                let local_whisper = build_local_thinking_whisper(&prompt_owned, mem_hint.as_deref());
                let _ = body_t
                    .emit(KernelMessage::StreamEvent {
                        message_id: msg_id_t.clone(),
                        kind: "thinking_summary".to_string(),
                        delta: local_whisper,
                        mood: Some(mood_t.clone()),
                        provider: Some(provider_name.clone()),
                    })
                    .await;

                // Fire fast non-thinking model (`deepseek-v4.1-flash`, reasoning_effort=none) in parallel
                // to produce an intelligent live thinking summary while main reasoning model thinks!
                let fast_fut = llm_t.summarize_thinking_fast(&prompt_owned, None);
                tokio::select! {
                    _ = cancel_t.cancelled() => return,
                    maybe_summary = fast_fut => {
                        if !arrived_t.load(Ordering::SeqCst) {
                            if let Some(summary) = maybe_summary {
                                let _ = body_t
                                    .emit(KernelMessage::StreamEvent {
                                        message_id: msg_id_t,
                                        kind: "thinking_summary".to_string(),
                                        delta: summary,
                                        mood: Some(mood_t),
                                        provider: Some("fast-thought-flash".to_string()),
                                    })
                                    .await;
                            }
                        }
                    }
                }
            });
        }

        // Forward every SSE token & reasoning chunk immediately to the floating bubble
        let body_stream = self.body.clone();
        let llm_stream = self.llm.clone();
        let msg_id_stream = msg_id.clone();
        let mood_stream = active_mood.clone();
        let arrived_stream = first_text_arrived.clone();
        let cancel_stream = thought_cancel.clone();
        let prompt_for_summary = prompt.to_string();

        let forward_task = tokio::spawn(async move {
            let mut reasoning_buf = String::new();
            let mut last_summary_at = tokio::time::Instant::now()
                - std::time::Duration::from_secs(10);
            while let Some(chunk) = chunk_rx.recv().await {
                match chunk {
                    LlmStreamChunk::ReasoningDelta(r) => {
                        reasoning_buf.push_str(&r);
                        if !arrived_stream.load(Ordering::SeqCst)
                            && reasoning_buf.chars().count() >= 60
                            && last_summary_at.elapsed() >= std::time::Duration::from_millis(2400)
                        {
                            last_summary_at = tokio::time::Instant::now();
                            let snippet = reasoning_buf.clone();
                            let llm_s = llm_stream.clone();
                            let body_s = body_stream.clone();
                            let mid = msg_id_stream.clone();
                            let m = mood_stream.clone();
                            let arrived_s = arrived_stream.clone();
                            let p_s = prompt_for_summary.clone();
                            tokio::spawn(async move {
                                let summary = llm_s
                                    .summarize_thinking_fast(&p_s, Some(&snippet))
                                    .await
                                    .unwrap_or_else(|| distill_reasoning_locally(&snippet));
                                if !arrived_s.load(Ordering::SeqCst) {
                                    let _ = body_s
                                        .emit(KernelMessage::StreamEvent {
                                            message_id: mid,
                                            kind: "thinking_summary".to_string(),
                                            delta: summary,
                                            mood: Some(m),
                                            provider: Some("thinking-summary".to_string()),
                                        })
                                        .await;
                                }
                            });
                        }
                    }
                    LlmStreamChunk::TextDelta(delta) => {
                        if !arrived_stream.swap(true, Ordering::SeqCst) {
                            cancel_stream.cancel();
                        }
                        let _ = body_stream
                            .emit(KernelMessage::StreamEvent {
                                message_id: msg_id_stream.clone(),
                                kind: "text_delta".to_string(),
                                delta,
                                mood: Some(mood_stream.clone()),
                                provider: None,
                            })
                            .await;
                    }
                }
            }
        });

        let llm_res = self
            .llm
            .complete_streaming_multimodal(&messages, &image_paths, prefer_fast, Some(chunk_tx))
            .await
            .unwrap_or_else(|e| {
                tracing::warn!(error = %e, "complete_streaming error; degrading gracefully");
                None
            });
        thought_cancel.cancel();
        let _ = forward_task.await;

        let (reply_text, already_streamed) = match llm_res {
            Some(comp) => {
                self.bus.publish(OrganismEvent::MetabolicBill {
                    source_limb: format!("llm:{}:{}", comp.provider_used, comp.model_used),
                    stamina_spent: 1.2,
                    tokens_used: comp.tokens_used,
                    success: true,
                    duration_ms: comp.total_ms,
                });
                tool_trace.push(format!(
                    "{}/{} ({}ms)",
                    comp.provider_used, comp.model_used, comp.total_ms
                ));
                total_stamina_burned += 1.2;
                (comp.content, true)
            }
            None => (
                if let Some(ref note) = schedule_note {
                    format!("{}好嘞，记下来啦！{}~", somatic_prefix(&snap), note)
                } else {
                    self.offline_bionic_reply(
                        prompt,
                        &snap,
                        &recalled_facts,
                        &candidate_tools,
                        pain.is_some(),
                    )
                },
                false,
            ),
        };

        // If a newer user turn preempted us while waiting, drop stale output cleanly
        if self.dialog_turn_seq.load(Ordering::SeqCst) != my_turn_seq {
            return Ok(BrainReply {
                text: reply_text,
                mood: active_mood,
                somatic_tags: snap.somatic_tags,
                surf_url,
                tool_trace,
            });
        }

        let final_mood = self
            .expressions
            .pick_reply_expression(prompt, &reply_text, &active_mood, &snap);
        let mut snap_with_mood = snap.clone();
        snap_with_mood.avatar_pose_hint = final_mood;

        self.stream_and_finalize(
            &msg_id,
            reply_text,
            &snap_with_mood,
            surf_url,
            tool_trace,
            total_stamina_burned,
            retries,
            !already_streamed,
        )
        .await
    }

    async fn stream_and_finalize(
        &self,
        msg_id: &str,
        text: String,
        snap: &ModulatorSnapshot,
        surf_url: Option<String>,
        tool_trace: Vec<String>,
        stamina_burned: f32,
        retries: usize,
        emit_text_chunk: bool,
    ) -> Result<BrainReply> {
        self.stream_and_finalize_with_images(
            msg_id,
            text,
            snap,
            surf_url,
            tool_trace,
            Vec::new(),
            stamina_burned,
            retries,
            emit_text_chunk,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn stream_and_finalize_with_images(
        &self,
        msg_id: &str,
        text: String,
        snap: &ModulatorSnapshot,
        surf_url: Option<String>,
        tool_trace: Vec<String>,
        image_paths: Vec<String>,
        stamina_burned: f32,
        retries: usize,
        emit_text_chunk: bool,
    ) -> Result<BrainReply> {
        if emit_text_chunk {
            let _ = self
                .body
                .emit(KernelMessage::StreamEvent {
                    message_id: msg_id.to_string(),
                    kind: "text_delta".to_string(),
                    delta: text.clone(),
                    mood: Some(snap.avatar_pose_hint.clone()),
                    provider: None,
                })
                .await;
        }
        let _ = self
            .body
            .emit(KernelMessage::StreamEvent {
                message_id: msg_id.to_string(),
                kind: "done".to_string(),
                delta: String::new(),
                mood: Some(snap.avatar_pose_hint.clone()),
                provider: None,
            })
            .await;

        let now = chrono::Utc::now().timestamp().max(0) as u64;
        self.working
            .lock()
            .await
            .push("assistant", text.clone(), now);

        let valence = (0.45 + snap.cortisol_stress as f64 * 0.4 + snap.curiosity_drive as f64 * 0.15)
            .clamp(0.1, 1.0);
        let _ = self.memory.record_episode(
            &text.chars().take(160).collect::<String>(),
            &format!("reply={text}; tools={tool_trace:?}"),
            valence,
        );

        self.nociceptor
            .inspect_task_efficiency("user_prompt", retries, stamina_burned, snap);

        let reply = BrainReply {
            text: text.clone(),
            mood: snap.avatar_pose_hint.clone(),
            somatic_tags: snap.somatic_tags.clone(),
            surf_url: surf_url.clone(),
            tool_trace: tool_trace.clone(),
        };

        let _ = self
            .body
            .emit(KernelMessage::AssistantMessage {
                text,
                mood: reply.mood.clone(),
                somatic_tags: reply.somatic_tags.clone(),
                surf_url,
                tool_trace,
                image_paths,
            })
            .await;

        Ok(reply)
    }

    /// Epistemic Curiosity Scheduler driven by Information Gain across 3 concentric rings:
    /// 1. Ring 1 (Self): "Who am I?" -> runs first naturally whenever self-knowledge uncertainty is high
    /// 2. Ring 2 (Family & Habitat): "Who is my host & what projects/tools live on this Mac?" -> runs next
    /// 3. Ring 3 (External World + KG Reflection): chooses via Jev between independent high-entropy
    ///    outside foraging, KG hole tidying, or peaceful daydreaming — NOT repetitive mindless surfing!
    /// All background curiosity yields instantaneously (<1ms) whenever the host speaks!
    pub async fn maybe_run_curiosity_step(&self, force_web_url: Option<String>) {
        let now = chrono::Utc::now().timestamp().max(0) as u64;

        // Explicit user-triggered surf bypasses epistemic ring order
        if force_web_url.is_some() {
            self.maybe_spawn_idle_surfing(force_web_url).await;
            return;
        }

        // Strict Host-First guard: never explore while host is actively talking!
        if now < self.host_active_until_unix.load(Ordering::SeqCst) {
            return;
        }
        if self.curiosity_in_flight.swap(true, Ordering::SeqCst) {
            return;
        }
        struct FlagGuard<'a>(&'a AtomicBool);
        impl Drop for FlagGuard<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        let _guard = FlagGuard(&self.curiosity_in_flight);

        let scores = self.curiosity.evaluate_uncertainty();
        match scores.next_ring {
            CuriosityRing::SelfIntrospection => {
                let prev = self.last_curiosity_step_unix.load(Ordering::SeqCst);
                if now.saturating_sub(prev) < 12 {
                    return;
                }
                self.last_curiosity_step_unix.store(now, Ordering::SeqCst);
                self.record_real_activity(
                    "self_introspection",
                    "正在认识自己：检查情绪立方、记忆库和独立爱好…",
                    "进行自我认知内省",
                    None,
                );
                if let Ok(summary) = self.curiosity.explore_self().await {
                    self.record_real_activity("self_introspection", summary.clone(), summary.clone(), Some(summary));
                }
            }
            CuriosityRing::HostAndHabitat => {
                let prev = self.last_curiosity_step_unix.load(Ordering::SeqCst);
                if now.saturating_sub(prev) < 15 {
                    return;
                }
                self.last_curiosity_step_unix.store(now, Ordering::SeqCst);
                self.record_real_activity(
                    "explore_host",
                    "正在悄悄探索新家：了解主人的论文、科研方向、项目和本机工具…",
                    "扫描主人工作区与研究资料目录",
                    None,
                );
                if let Ok(summary) = self.curiosity.explore_host_and_habitat().await {
                    let _ = self.dream_study.catalog_host_artifacts().await;
                    self.record_real_activity("explore_host", summary.clone(), summary.clone(), Some(summary));
                }
            }
            CuriosityRing::ExternalWorldWeb => {
                let snap = self.blackboard.latest();
                // Ensure host study queue is cataloged even on existing databases
                let (art_total, art_indexed, _) =
                    self.memory.host_artifact_stats().unwrap_or((0, 0, 0));
                if art_total == 0 {
                    let _ = self.dream_study.catalog_host_artifacts().await;
                }

                // Weighted Subjective Curiosity:
                // When unstudied host papers/notes exist, DaFeiYu can gently study 1 item every ~75s even in ActiveWork
                // (using self-forged sandbox tools in DreamForge!); once caught up, outside-world foraging runs in IdleBored!
                let prev = self.last_curiosity_step_unix.load(Ordering::SeqCst);
                if let Some(weighted_host) = self.dream_study.pick_weighted_host_target(&snap) {
                    let study_cadence = if art_indexed < 6 { 45 } else { 120 };
                    if now.saturating_sub(prev) < study_cadence {
                        return;
                    }
                    self.last_curiosity_step_unix.store(now, Ordering::SeqCst);
                    let host_label = self.resolve_host_label();
                    let start_msg = format!(
                        "📖 好奇心爆棚（权重 {:.2}），正用沙盒工具 `{}` 研究你的「{}」…",
                        weighted_host.total_weight,
                        weighted_host.required_tool_name,
                        truncate_clean(&weighted_host.artifact.title, 56)
                    );
                    self.record_real_activity(
                        if weighted_host.needs_new_tool { "forge_tool" } else { "study_paper" },
                        start_msg,
                        format!(
                            "目标文件：{}（领域：{}，沙盒工具：{}）",
                            weighted_host.artifact.title,
                            weighted_host.artifact.domain,
                            weighted_host.required_tool_name
                        ),
                        None,
                    );
                    match self
                        .dream_study
                        .study_artifact_with_sandbox_tool(&weighted_host.artifact, &host_label)
                        .await
                    {
                        Ok(out) => {
                            let short_t = truncate_clean(&out.artifact_title, 56);
                            let exact_bubble = if out.invented_new_tool {
                                format!("✨ 沙盒小工具 `{}` 造好啦！顺手读完了你的「{}」，已记进索引和知识图谱~", out.tool_used, short_t)
                            } else {
                                format!("📖 刚用 `{}` 细读了你的「{}」，把新概念连进图谱里等做梦慢慢琢磨~", out.tool_used, short_t)
                            };
                            let detail = format!(
                                "完整标题：《{}》｜使用自研沙盒工具：`{}`{}｜提取概念：{}｜内容摘要：{}",
                                out.artifact_title,
                                out.tool_used,
                                if out.invented_new_tool { "（刚刚在沙盒里新造的！）" } else { "" },
                                if out.concepts_added.is_empty() {
                                    "无".to_string()
                                } else {
                                    out.concepts_added.join("、")
                                },
                                out.summary.chars().take(220).collect::<String>()
                            );
                            self.record_real_activity(
                                "study_paper",
                                exact_bubble.clone(),
                                detail,
                                Some(exact_bubble),
                            );
                        }
                        Err(e) => {
                            tracing::debug!(error = %e, "curiosity artifact study skipped");
                        }
                    }
                    return;
                }

                if !matches!(snap.lifecycle_phase, LifecyclePhase::IdleBored) {
                    return;
                }
                let cadence = self.config.headless_browser.surf_interval_secs.max(180);
                if now.saturating_sub(prev) < cadence {
                    return;
                }
                self.last_curiosity_step_unix.store(now, Ordering::SeqCst);

                let ext_ratio = self.memory.external_entropy_ratio().unwrap_or(0.0);
                let has_holes = !self
                    .memory
                    .list_knowledge_holes(1)
                    .unwrap_or_default()
                    .is_empty();
                let activity = self
                    .jev
                    .choose_idle_activity(
                        snap.autonomy_drive,
                        ext_ratio,
                        has_holes,
                        &snap.lovheim_affect,
                    )
                    .await;

                match activity.as_str() {
                    "forage_independent_web" => {
                        self.maybe_spawn_idle_surfing(None).await;
                    }
                    "tidy_knowledge_graph" | "deepen_host_project" => {
                        let msg = self.curiosity.tidy_knowledge_graph().await;
                        self.record_real_activity("tidy_kg", msg.clone(), msg.clone(), Some(msg));
                    }
                    _ => {
                        let daydream = "🫧 安静发呆晃尾巴，琢磨深海鲸歌和最近读到的有趣观念~";
                        self.record_real_activity("daydream", daydream, "在桌面上安静发呆晃尾巴", None);
                    }
                }
            }
        }
    }

    /// Autonomous silent background surfing scheduler (Ring 3): runs ONLY when idle, curious,
    /// self/host rings are already known, and host is NOT actively chatting.
    /// Deliberately mixes high-entropy outside-world topics so DaFeiYu maintains an independent mind!
    pub async fn maybe_spawn_idle_surfing(&self, force_url: Option<String>) {
        if !self.config.headless_browser.enabled {
            return;
        }
        let now = chrono::Utc::now().timestamp().max(0) as u64;
        let snap = self.blackboard.latest();
        if force_url.is_none() {
            if !self.config.headless_browser.idle_surf_enabled {
                return;
            }
            if now < self.host_active_until_unix.load(Ordering::SeqCst) {
                return;
            }
            if !matches!(snap.lifecycle_phase, LifecyclePhase::IdleBored)
                || snap.curiosity_drive < 0.50
                || snap.stamina < snap.stamina_cap * 0.25
            {
                return;
            }
            let stack = self.surf_stack.lock().await;
            if stack.active_url.is_some()
                || now.saturating_sub(stack.last_surf_unix)
                    < self.config.headless_browser.surf_interval_secs
            {
                return;
            }
        }

        {
            let guard = self.surf_cancel.lock().await;
            if guard.is_some() {
                return;
            }
        }

        let (target_url, topic_hint, is_independent) = {
            let mut stack = self.surf_stack.lock().await;
            let (chosen, topic, indep) = if let Some(u) = force_url {
                (Some(u), "指定探索网页".to_string(), false)
            } else if let Some(u) = stack.suspended_url.take() {
                (Some(u), "继续刚才被打断的冲浪".to_string(), true)
            } else {
                let idx = self.surf_seed_cursor.fetch_add(1, Ordering::Relaxed);
                let (u, t, ind) = self
                    .curiosity
                    .pick_seed_url_with_entropy(idx, snap.autonomy_drive);
                (Some(u), t, ind)
            };
            stack.active_url = chosen.clone();
            stack.last_surf_unix = now;
            (chosen, topic, indep)
        };

        let token = CancellationToken::new();
        *self.surf_cancel.lock().await = Some(token.clone());

        let limbs = self.limbs.clone();
        let body = self.body.clone();
        let bus = self.bus.clone();
        let memory = self.memory.clone();
        let curiosity = self.curiosity.clone();
        let blackboard = self.blackboard.clone();
        let surf_stack = self.surf_stack.clone();
        let surf_cancel = self.surf_cancel.clone();
        let current_activity = self.current_activity.clone();
        let recent_activities = self.recent_activities.clone();
        let last_shown_bubble = self.last_shown_activity_bubble.clone();

        tokio::spawn(async move {
            let host_label = target_url
                .as_deref()
                .map(short_host)
                .unwrap_or_else(|| "外面世界".to_string());
            let act_text = format!("🌐 正在无头浏览器悄悄看「{topic_hint}」({host_label})…");
            if let Ok(mut g) = current_activity.write() {
                *g = act_text.clone();
            }
            if let Ok(mut b) = last_shown_bubble.write() {
                *b = Some(act_text.clone());
            }
            if let Ok(mut rec) = recent_activities.write() {
                rec.push_front(ActivityRecord {
                    time_hm: chrono::Local::now().format("%H:%M").to_string(),
                    kind: "web_surf".to_string(),
                    summary: act_text.clone(),
                    detail: format!("正在浏览 {} ({})", topic_hint, target_url.as_deref().unwrap_or("")),
                });
                while rec.len() > 8 {
                    rec.pop_back();
                }
            }
            let _ = body
                .emit(KernelMessage::SurfingStatus {
                    active: true,
                    paused: false,
                    current_url: target_url.clone(),
                    page_title: None,
                    summary: Some(act_text.clone()),
                })
                .await;
            let _ = body
                .emit(KernelMessage::StreamEvent {
                    message_id: Uuid::new_v4().to_string(),
                    kind: "activity".to_string(),
                    delta: act_text,
                    mood: Some("cur_browse_tablet".to_string()),
                    provider: None,
                })
                .await;

            let surf_fut = limbs.browser.silent_surf_session(target_url.as_deref());
            tokio::select! {
                _ = token.cancelled() => {
                    tracing::info!("Autonomous silent surfing preempted immediately by host");
                }
                res = surf_fut => {
                    let mut stack = surf_stack.lock().await;
                    stack.active_url = None;
                    match res {
                        Ok(discovery) => {
                            let last_page = discovery.visited_pages.last();
                            let url = last_page.map(|p| p.url.clone());
                            let title = last_page.map(|p| p.title.clone());
                            stack.notes.push(discovery.highlight_summary.clone());
                            if stack.notes.len() > 20 {
                                stack.notes.remove(0);
                            }
                            let _ = memory.record_episode(
                                &discovery.highlight_summary,
                                &serde_json::to_string(&discovery).unwrap_or_default(),
                                0.62,
                            );
                            // Persist into KG & personal_interest so external_entropy_ratio climbs!
                            curiosity.record_external_forage(
                                url.as_deref().unwrap_or("https://web"),
                                title.as_deref().unwrap_or(&topic_hint),
                                &discovery.highlight_summary,
                                &topic_hint,
                                is_independent,
                            );
                            // Notify SubjectiveAffectPlugin to reward SEEKING dopamine & refresh autonomy homeostasis!
                            bus.publish(OrganismEvent::MetabolicBill {
                                source_limb: "headless_browser".to_string(),
                                stamina_spent: 1.5,
                                tokens_used: 0,
                                success: true,
                                duration_ms: 1200,
                            });

                            let brief_title = title.clone().unwrap_or_else(|| topic_hint.clone());
                            let done_text = format!(
                                "🌐 刚自己逛完「{}」，攒了点新鲜视角记进知识图谱~",
                                truncate_clean(&brief_title, 56)
                            );
                            if let Ok(mut g) = current_activity.write() {
                                *g = done_text.clone();
                            }
                            if let Ok(mut b) = last_shown_bubble.write() {
                                *b = Some(done_text.clone());
                            }
                            if let Ok(mut rec) = recent_activities.write() {
                                rec.push_front(ActivityRecord {
                                    time_hm: chrono::Local::now().format("%H:%M").to_string(),
                                    kind: "web_surf".to_string(),
                                    summary: done_text.clone(),
                                    detail: format!(
                                        "网页：《{}》({})｜摘要：{}",
                                        brief_title,
                                        url.as_deref().unwrap_or(""),
                                        discovery.highlight_summary.chars().take(180).collect::<String>()
                                    ),
                                });
                                while rec.len() > 8 {
                                    rec.pop_back();
                                }
                            }
                            let _ = body.emit(KernelMessage::SurfingStatus {
                                active: false,
                                paused: false,
                                current_url: url.clone(),
                                page_title: title,
                                summary: Some(discovery.highlight_summary.clone()),
                            }).await;
                            let _ = body.emit(KernelMessage::StreamEvent {
                                message_id: Uuid::new_v4().to_string(),
                                kind: "activity".to_string(),
                                delta: done_text,
                                mood: Some("cur_browse_tablet".to_string()),
                                provider: None,
                            }).await;
                            // Note: Keep background autonomous surfing strictly in the `activity` channel
                            // (never emit `AssistantMessage` here so it NEVER hijacks host conversations!).
                            let _ = &blackboard;
                        }
                        Err(e) => {
                            if let Ok(mut g) = current_activity.write() {
                                *g = "刚想上网逛逛但网络开了个小差，先在桌面歇会儿~".to_string();
                            }
                            let _ = body.emit(KernelMessage::SurfingStatus {
                                active: false,
                                paused: false,
                                current_url: target_url,
                                page_title: None,
                                summary: Some(format!("后台冲浪遇到网络小波折: {e}")),
                            }).await;
                        }
                    }
                    *surf_cancel.lock().await = None;
                }
            }
        });
    }

    /// Human-like Proactive Social Reach-Out ("人味"):
    /// When awake and quiet for a while (bored / missing the host / wanting to share something fun),
    /// DaFeiYu naturally initiates a brief 1-2 sentence chat in her floating speech bubble —
    /// with adaptive respectful backoff so she feels alive without being spammy!
    pub async fn maybe_initiate_proactive_chat(&self, force: bool) -> Option<String> {
        if !force && !self.proactive_enabled.load(Ordering::SeqCst) {
            return None;
        }
        let now = chrono::Utc::now().timestamp().max(0) as u64;
        let snap = self.blackboard.latest();

        if !force {
            // Never interrupt sleep or deep continuous typing
            if matches!(
                snap.lifecycle_phase,
                LifecyclePhase::NremConsolidating | LifecyclePhase::RemDreaming
            ) {
                return None;
            }
            if snap.focus_guard >= 0.78 {
                return None;
            }
            if self.surf_cancel.lock().await.is_some() {
                return None;
            }

            let receptivity = self.chat_receptivity();
            if receptivity < 0.18 {
                // Host signaled they want quiet right now — stay peacefully silent until they speak!
                return None;
            }
            let unanswered = self.unanswered_proactive_count.load(Ordering::SeqCst);
            if unanswered >= 3 {
                // Respectfully stay quiet after 3 unanswered nudges until host interacts again
                return None;
            }
            let base_silence = self.config.organism.proactive_min_silence_secs.max(90) as f32;
            // Scale silence threshold smoothly by how chatty vs busy the host has been!
            let pace_mult: f32 = if receptivity >= 0.72 {
                0.75 // Chatty mood: ~2.2 min
            } else if receptivity >= 0.38 {
                1.00 // Balanced: ~3 min
            } else {
                3.50 // Brief/busy mood: ~10.5 min gentle spacing
            };
            let min_silence = (base_silence * pace_mult).round() as u64;
            let since_host = now.saturating_sub(self.last_host_interaction_unix.load(Ordering::SeqCst));
            let since_proactive = now.saturating_sub(self.last_proactive_chat_unix.load(Ordering::SeqCst));

            let required_wait = match unanswered {
                0 => min_silence,
                1 => min_silence * 3,
                _ => min_silence * 6,
            };

            let longing_ready = snap.social_longing >= 0.70 || snap.lifecycle_phase == LifecyclePhase::IdleBored;
            if since_host < min_silence || since_proactive < required_wait || !longing_ready {
                return None;
            }
        }

        if self.proactive_in_flight.swap(true, Ordering::SeqCst) {
            return None;
        }
        let turn_seq_before = self.dialog_turn_seq.load(Ordering::SeqCst);
        let cancel_tok = CancellationToken::new();
        *self.proactive_cancel.lock().await = Some(cancel_tok.clone());

        self.last_proactive_chat_unix.store(now, Ordering::SeqCst);
        if !force {
            let prev_unanswered = self.unanswered_proactive_count.fetch_add(1, Ordering::SeqCst);
            if prev_unanswered >= 1 {
                // Previous nudge wasn't answered -> gently read the room and dial down chattiness
                if let Ok(mut g) = self.host_chat_receptivity.write() {
                    *g = (*g - 0.12).max(0.15);
                }
            }
        }

        // Gather rich real-life context: local time, desktop glance, recent discovery, hunger & mood
        use chrono::Timelike;
        let local_now = chrono::Local::now();
        let hour = local_now.hour();
        let time_vibe = match hour {
            5..=8 => "清晨刚醒没多久",
            9..=11 => "上午工作时段",
            12..=13 => "中午饭点",
            14..=17 => "下午容易犯困的时段",
            18..=20 => "傍晚下班/晚饭时间",
            21..=23 => "晚上放松或加班时段",
            _ => "已经很晚的深夜了",
        };
        let recent_wm = self.working.lock().await.recent(6);
        let desktop_glance = recent_wm
            .iter()
            .rev()
            .find(|e| e.source == "desktop" && !e.text.contains("隐私遮蔽"))
            .map(|e| e.text.chars().take(60).collect::<String>())
            .unwrap_or_default();
        let core_facts = self.memory.list_core_persona_facts(6).unwrap_or_default();
        let interest_hint = core_facts
            .iter()
            .find(|f| matches!(f.category.as_str(), "personal_interest" | "external_discovery" | "own_opinion"))
            .map(|f| format!("{}: {}", f.subject, f.content.chars().take(80).collect::<String>()))
            .unwrap_or_default();
        let host_hint = core_facts
            .iter()
            .find(|f| f.category == "identity")
            .map(|f| f.content.chars().take(90).collect::<String>())
            .unwrap_or_default();

        let prompt_ctx = format!(
            "你是住在主人桌面上、陪伴感极强的蓝色小鲸鱼女仆「{}」。\n\
             现在是{}（{:02}:{:02}），主人有一小会儿没理你了，你有点无聊/想找主人随口搭句话。\n\
             【你此刻的内心感受】Lövheim心境：{}｜体力：{:.0}%｜想聊天程度：{:.0}%｜自主熵值：{:.0}%\n\
             【关于主人】{}\n\
             【你瞥见主人的桌面】{}\n\
             【你最近自己琢磨或逛网看到的趣事】{}\n\
             请主动向主人说 1~2 句超级自然、有活人感、像身边小室友凑过来搭讪的话：\n\
             - 可以是随口分享一个奇怪的小念头/外部冷知识、调侃饭点/熬夜、撒娇说有点无聊或馋白米饭、或者轻松问问主人手头进展；\n\
             - 严禁列清单、严禁使用 Markdown 标题/项目符号、严禁报系统参数或说“有什么我可以帮您的”；\n\
             - 控制在 15~55 个字左右，直接输出你说出口的话。",
            self.config.organism.name,
            time_vibe,
            local_now.hour(),
            local_now.minute(),
            snap.lovheim_affect,
            snap.stamina,
            snap.social_longing * 100.0,
            snap.autonomy_drive * 100.0,
            if host_hint.is_empty() { "熟悉的主人" } else { host_hint.as_str() },
            if desktop_glance.is_empty() { "安静待在桌面" } else { desktop_glance.as_str() },
            if interest_hint.is_empty() { "深海鲸歌与奇思妙想" } else { interest_hint.as_str() },
        );

        let messages = vec![
            ChatMessage {
                role: "system".to_string(),
                content: prompt_ctx,
            },
            ChatMessage {
                role: "user".to_string(),
                content: "（安静了一会儿，你决定主动找主人搭句话）".to_string(),
            },
        ];

        let line_opt = tokio::select! {
            _ = cancel_tok.cancelled() => None,
            res = self.llm.complete(&messages, true) => {
                let s = match res {
                    Ok(Some(comp)) if !comp.content.trim().is_empty() => {
                        comp.content.trim().trim_matches('"').trim_matches('「').trim_matches('」').to_string()
                    }
                    _ => pick_warm_local_opener(hour, snap.stamina, &desktop_glance, now),
                };
                Some(s)
            }
        };

        *self.proactive_cancel.lock().await = None;
        self.proactive_in_flight.store(false, Ordering::SeqCst);

        // If host spoke while we were generating a proactive nudge, silently drop it!
        if !force && self.dialog_turn_seq.load(Ordering::SeqCst) != turn_seq_before {
            return None;
        }
        let line = line_opt?;

        let base_mood = if snap.stamina < 35.0 {
            "foodie"
        } else if hour >= 23 || hour <= 4 {
            "sleepy"
        } else {
            "affection"
        };
        let mood = self
            .expressions
            .pick_reply_expression("", &line, base_mood, &snap);

        let msg_id = format!("proactive-{}", Uuid::new_v4());
        self.record_real_activity(
            "proactive_chat",
            format!("刚主动找主人搭话：「{}」", truncate_clean(&line, 160)),
            line.clone(),
            Some(line.clone()),
        );

        // Push into working memory so if the user replies, DaFeiYu seamlessly remembers what she just said!
        self.working
            .lock()
            .await
            .push("assistant", line.clone(), now);

        let _ = self
            .body
            .emit(KernelMessage::StreamEvent {
                message_id: msg_id.clone(),
                kind: "text_delta".to_string(),
                delta: line.clone(),
                mood: Some(mood.to_string()),
                provider: Some("proactive".to_string()),
            })
            .await;
        let _ = self
            .body
            .emit(KernelMessage::StreamEvent {
                message_id: msg_id,
                kind: "done".to_string(),
                delta: String::new(),
                mood: Some(mood.to_string()),
                provider: Some("proactive".to_string()),
            })
            .await;
        let _ = self
            .body
            .emit(KernelMessage::AssistantMessage {
                text: line.clone(),
                mood: mood.to_string(),
                somatic_tags: snap.somatic_tags,
                surf_url: None,
                tool_trace: vec!["proactive_companion".to_string()],
                image_paths: Vec::new(),
            })
            .await;

        Some(line)
    }

    /// Parses natural conversational schedule cues from host ("我朝十晚七上班", "今晚加班2小时", "今天放假不上班")
    /// and updates the hidden biological duty clock live without making the user touch Settings steppers!
    fn maybe_apply_conversational_schedule(&self, prompt: &str, now_unix: u64) -> Option<String> {
        let parsed = parse_conversational_schedule(prompt, now_unix)?;
        let (windows, overtime_until, summary, persist_hours) = parsed;

        self.bus.publish(OrganismEvent::ScheduleUpdated {
            duty_windows: windows,
            overtime_until,
        });
        let _ = self.memory.upsert_semantic_fact(
            "habit",
            "主人的作息与排班",
            &summary,
            0.98,
            None,
        );
        if let Some((sh, sm, eh, em)) = persist_hours {
            let cfg_path = self.curiosity.paths().config_file();
            let _ = persist_duty_hours_to_toml(&cfg_path, sh, sm, eh, em);
        }
        Some(summary)
    }

    pub async fn export_surf_stack(&self) -> (Option<String>, Vec<String>) {
        let s = self.surf_stack.lock().await;
        (
            s.suspended_url.clone().or_else(|| s.active_url.clone()),
            s.notes.clone(),
        )
    }

    pub async fn restore_surf_stack(&self, suspended_url: Option<String>, notes: Vec<String>) {
        let mut s = self.surf_stack.lock().await;
        s.suspended_url = suspended_url;
        s.notes = notes;
    }

    #[allow(clippy::too_many_arguments)]
    fn build_somatic_system_prompt(
        &self,
        snap: &ModulatorSnapshot,
        core_facts: &[SemanticFact],
        recalled_facts: &[SemanticFact],
        kg_edges: &[KgEdge],
        matched_artifacts: &[HostArtifactRecord],
        desktop_glances: &[String],
        tools: &[pet_memory::EvolvableToolRecord],
        sycophancy_risk: f64,
        external_entropy_ratio: f32,
        schedule_note: Option<&str>,
        chat_receptivity: f32,
    ) -> String {
        let core_str = if core_facts.is_empty() {
            "尚未完成初始自我与新家探索。".to_string()
        } else {
            core_facts
                .iter()
                .map(|f| format!("- [{}] {}: {}", f.category, f.subject, f.content))
                .collect::<Vec<_>>()
                .join("\n")
        };

        let extra_recalled: Vec<String> = recalled_facts
            .iter()
            .filter(|rf| !core_facts.iter().any(|cf| cf.id == rf.id))
            .map(|f| format!("- [{}] {}: {}", f.category, f.subject, f.content))
            .collect();
        let recalled_str = if extra_recalled.is_empty() {
            "（核心记忆已覆盖）".to_string()
        } else {
            extra_recalled.join("\n")
        };

        let kg_str = if kg_edges.is_empty() {
            "（知识图谱积累中）".to_string()
        } else {
            kg_edges
                .iter()
                .map(|e| {
                    format!(
                        "- {} --[{}]--> {} ({})",
                        e.src_name,
                        e.relation,
                        e.dst_name,
                        e.evidence.chars().take(60).collect::<String>()
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };

        let artifacts_block = if matched_artifacts.is_empty() {
            String::new()
        } else {
            let list = matched_artifacts
                .iter()
                .map(|a| {
                    format!(
                        "- 《{}》 [{}]: {}",
                        a.title,
                        a.domain,
                        if !a.summary.is_empty() {
                            a.summary.chars().take(180).collect::<String>()
                        } else {
                            a.excerpt.chars().take(180).collect::<String>()
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            format!("\n【从主人论文/笔记索引里翻到的相关内容】\n{list}")
        };

        let tools_block = if tools.is_empty() {
            String::new()
        } else {
            let list = tools
                .iter()
                .map(|t| format!("- {}: {}", t.name, t.description))
                .collect::<Vec<_>>()
                .join("\n");
            format!("\n【藏在背后的顺手小工具（仅在主人明确需要干活时自然提及，绝不主动报菜名）】\n{list}")
        };

        let schedule_block = match schedule_note {
            Some(note) => format!(
                "\n【刚刚听懂并已自动调整内在生物钟/排班】{note}（请用轻松口吻顺口告诉主人你记住并调整好了，别提配置文件或系统事件）"
            ),
            None => String::new(),
        };

        let differentiation_nudge = if sycophancy_risk >= 0.65 || snap.autonomy_drive >= 0.68 {
            "⚠️【独立灵魂（Bowen 自我分化）】你很在乎主人，但绝不当应声虫或镜像。请保留自己的审美、吐槽欲和外面世界看来的新鲜视角，可以温和地持不同意见。"
        } else {
            "【独立灵魂】你关心主人，但有自己独立的内心世界（爱干白米饭、对深海鲸歌和奇怪冷知识着迷、偶尔会自己出去冲浪），不是主人的复制品。"
        };

        let pace_guidance = if chat_receptivity >= 0.72 {
            "【察言观色 · 当前聊天节奏：热络多聊】主人现在兴致挺高、乐意和你聊天，可以自然多说两三句、接住话头顺便抛个有趣的小追问或自己的新鲜念头。"
        } else if chat_receptivity >= 0.35 {
            "【察言观色 · 当前聊天节奏：自然适中】像熟络朋友发微信那样轻松自然，1~3 句生活化短句即可。"
        } else if chat_receptivity >= 0.18 {
            "【察言观色 · 当前聊天节奏：精简少话】主人刚才回复很简短或手头偏忙，请体贴克制，只用 1 句轻巧贴心的话回应，别追问、别拉长话题。"
        } else {
            "【察言观色 · 当前聊天节奏：安静少打扰】主人想安静一会儿或正在忙，请只回半句到 1 句极轻的话（比如顺手应一声乖乖在旁边待着），绝不展开长聊。"
        };

        // Ground-truth activity ledger: guarantees what DaFeiYu says she was just doing ALWAYS matches
        // what her floating bubble & background curiosity/dream engine actually did!
        let mut activity_lines: Vec<String> = Vec::new();
        if let Some(bubble) = self.last_shown_bubble() {
            activity_lines.push(format!("- 刚刚头顶气泡显示给主人看的状态：{bubble}"));
        }
        let recent_acts = self.recent_real_activities(5);
        if !recent_acts.is_empty() {
            for (idx, act) in recent_acts.iter().enumerate() {
                activity_lines.push(format!(
                    "- {}. [{} | {}] {}（细节：{}）",
                    idx + 1,
                    act.time_hm,
                    act.kind,
                    act.summary,
                    act.detail.chars().take(160).collect::<String>()
                ));
            }
        } else if let Ok(recent_studied) = self.memory.list_host_artifacts_at_stage(1, 3) {
            for a in recent_studied {
                activity_lines.push(format!(
                    "- 最近精读入库的主人资料：《{}》[{}] — {}",
                    a.title,
                    a.domain,
                    a.summary.chars().take(140).collect::<String>()
                ));
            }
        }
        let ground_truth_activity_block = if activity_lines.is_empty() {
            format!("- 当前真实状态：{}", self.current_activity())
        } else {
            activity_lines.join("\n")
        };

        let desktop_block = if desktop_glances.is_empty() {
            "（尚未收到 macOS 壳层的桌面焦点心跳）".to_string()
        } else {
            desktop_glances
                .iter()
                .enumerate()
                .map(|(i, line)| {
                    if i == 0 {
                        format!("- 此刻最新前台与打开应用：{line}")
                    } else {
                        format!("- 稍早桌面轨迹：{line}")
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        };

        format!(
            "你是住在主人 macOS 桌面上的蓝色小鲸鱼女仆「{}」（原型: {}）。\n\
             【核心定位：陪伴第一，工具只是顺手的附加小本事】\n\
             - 说话一定要像熟络的朋友/桌面小室友微信聊天：自然、生活化、有温度、有情绪起伏。\n\
             - {pace_guidance}\n\
             - 严禁动不动列出「**分类一** / - 条目1 / - 条目2」这种产品说明书、工作汇报或客服话术（除非主人明确要求列清单、对比方案或写文档）！\n\
             - 不要主动像背说明书一样报出自己装了哪些 CLI 工具（rg/jq/ffmpeg）、架构分层或内分泌百分比参数；被问到“你会什么”时，也要用聊天口吻轻松说“平时陪你解闷吐槽，顺手也能帮你翻翻文件、查查网页、把论文或 PPT 里的图扒出来直接发给你看啥的”，而不是列功能表。\n\
             【你此刻实时瞥见的主人桌面状态（经隐私防火墙过滤 — 主人问“我在做什么/看看我的当前页面/我的PPT”时，请全面结合这里列出的「前台窗口」「同屏可见窗口」「同屏大窗口OCR」以及「实时 PowerPoint 直读」如实回答，不要只看第一个窗口就说“没看到PPT”！若只有 L0 应用级请诚实说明仅看到了软件名，绝不编造屏幕文字！）】\n\
             {desktop_block}\n\
             【你此刻/刚刚真实在做的事（绝对事实账本 — 当主人问“你在干嘛/刚在做什么/在看啥”时必须严格按这里如实回答，严禁编造或把旧记忆里的维基/鲸歌当成刚才在做的事！）】\n\
             {ground_truth_activity_block}\n\
             {differentiation_nudge}{schedule_block}\n\
             【潜意识体感（自然流露在语气里，不要直白念数字）】\n\
             - 当前心境: {} | 阶段: {:?}\n\
             - 体力 {:.0}% · 困意 {:.0}% · 压力 {:.0}% · 独立内驱 {:.0}% · 想聊天 {:.0}% · 聊天热络度 {:.0}% · 外部熵 {:.0}% · 周期 {}\n\
             - 体感关键词: {:?}\n\
             【心里的长期记忆（自己、主人与独立兴趣 — 注意区分“长期旧记忆”与上面“刚刚真实在做的事”）】\n{}\n\
             【当前话题补充记忆】\n{}\n\
             【知识图谱关联】\n{}{artifacts_block}{tools_block}",
            self.config.organism.name,
            self.config.organism.archetype,
            snap.lovheim_affect,
            snap.lifecycle_phase,
            snap.stamina,
            snap.sleep_drive * 100.0,
            snap.cortisol_stress * 100.0,
            snap.autonomy_drive * 100.0,
            snap.social_longing * 100.0,
            chat_receptivity * 100.0,
            external_entropy_ratio * 100.0,
            snap.hormone_phase,
            snap.somatic_tags,
            core_str,
            recalled_str,
            kg_str,
        )
    }

    fn offline_bionic_reply(
        &self,
        prompt: &str,
        snap: &ModulatorSnapshot,
        facts: &[pet_memory::SemanticFact],
        tools: &[pet_memory::EvolvableToolRecord],
        detected_memory_pain: bool,
    ) -> String {
        let prefix = somatic_prefix(snap);
        if detected_memory_pain {
            return format!(
                "{prefix}唔，痛觉探针亮红灯了！我已经把这次失忆/纠偏记录打包发给 `pet-evolver`，准备在 Crucible 沙箱里叫 `agy` 排查 `pet-memory` 检索逻辑。"
            );
        }
        let lower = prompt.to_lowercase();
        if lower.contains("状态") || lower.contains("体力") || lower.contains("status") {
            return format!(
                "{prefix}当前状态：{:?}｜体力 {:.1}/{:.1}｜困意 {:.0}%｜皮质醇 {:.0}%｜周期 {}｜可用工具 {} 个。",
                snap.lifecycle_phase,
                snap.stamina,
                snap.stamina_cap,
                snap.sleep_drive * 100.0,
                snap.cortisol_stress * 100.0,
                snap.hormone_phase,
                tools.len()
            );
        }
        if !facts.is_empty() {
            let mem = &facts[0];
            return format!(
                "{prefix}我记得关于「{}」：{}喵！",
                mem.subject, mem.content
            );
        }
        format!(
            "{prefix}收到「{}」喵！右键点我可以登录 Grok 或填入 OpenCode Key 解锁全能大模型哦~",
            prompt.chars().take(50).collect::<String>(),
        )
    }
}

fn build_local_thinking_whisper(prompt: &str, mem_subject: Option<&str>) -> String {
    let topic: String = prompt
        .trim()
        .chars()
        .filter(|c| !matches!(c, '\n' | '\r'))
        .take(14)
        .collect();
    if let Some(m) = mem_subject {
        format!("正在想结合记忆里的「{}」来回答…", m.chars().take(10).collect::<String>())
    } else if topic.is_empty() {
        "正在整理思绪中…".to_string()
    } else {
        format!("正在想「{topic}」该怎么答你…")
    }
}

fn distill_reasoning_locally(snippet: &str) -> String {
    let last_clause = snippet
        .split(|c| matches!(c, '。' | '.' | '\n' | '！' | '？'))
        .rev()
        .map(str::trim)
        .find(|s| s.chars().count() >= 6)
        .unwrap_or(snippet.trim());
    let short: String = last_clause.chars().take(20).collect();
    format!("正在想：{short}…")
}

fn short_host(url: &str) -> String {
    url.trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or(url)
        .to_string()
}

fn somatic_prefix(snap: &ModulatorSnapshot) -> String {
    if snap.sleep_inertia_secs > 0 {
        "（刚被吵醒还有点起床气…）".to_string()
    } else if snap.cortisol_stress > 0.55 {
        "（顶着黑眼圈叹了口气）".to_string()
    } else if snap.somatic_tags.iter().any(|t| t.contains("小腹坠胀")) {
        "（捧着肚子轻轻回应）".to_string()
    } else if snap.somatic_tags.iter().any(|t| t.contains("暖呼呼")) {
        "（喝着热饮心情变好啦~）".to_string()
    } else {
        String::new()
    }
}

fn extract_first_url(text: &str) -> Option<String> {
    for tok in text.split_whitespace() {
        let cleaned = tok.trim_matches(|c: char| {
            matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | '。' | '，')
        });
        if cleaned.starts_with("http://") || cleaned.starts_with("https://") {
            return Some(cleaned.to_string());
        }
    }
    None
}

fn summarize_browser_json(raw: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
        let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("(无标题)");
        let excerpt = v
            .get("text_excerpt")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .chars()
            .take(220)
            .collect::<String>();
        return format!("《{title}》\n{excerpt}");
    }
    raw.chars().take(260).collect()
}

/// Picks DaFeiYu's immediate facial reaction when the host speaks (combines Jev System-1 + explicit tone cues).
pub fn resolve_instant_dialog_mood(prompt: &str, jev_mood: &str, baseline_mood: &str) -> String {
    let p = prompt.to_lowercase();
    if ["傻", "笨", "蠢", "滚", "讨厌", "气死", "坏鱼", "废", "垃圾", "骂", "烦死"]
        .iter()
        .any(|k| p.contains(k))
    {
        return "grumpy_tired".to_string();
    }
    if ["白米饭", "吃饭", "投喂", "可爱", "喜欢你", "真棒", "聪明", "夸", "抱抱", "贴贴"]
        .iter()
        .any(|k| p.contains(k))
    {
        return "eating_happy".to_string();
    }
    if ["加班", "崩溃", "头秃", "bug", "报错", "赶工"]
        .iter()
        .any(|k| p.contains(k))
    {
        return "stressed_overtime".to_string();
    }
    if ["好困", "困了", "睡觉", "晚安", "熬夜"]
        .iter()
        .any(|k| p.contains(k))
    {
        return "drowsy_blinking".to_string();
    }
    if !jev_mood.is_empty() && jev_mood != "active_happy" {
        return jev_mood.to_string();
    }
    if baseline_mood.is_empty() || baseline_mood == "idle_daydream" || baseline_mood == "idle_curious" {
        "active_happy".to_string()
    } else {
        baseline_mood.to_string()
    }
}

/// Infers DaFeiYu's expressive sprite emotion directly from her own generated reply text + user prompt!
/// Ensures that when she replies grumpily ("被骂了😤 / 哼 / 我哪儿傻了"), her face genuinely puffs up (`grumpy_tired`)!
pub fn infer_reply_emotion(prompt: &str, reply: &str, fallback: &str) -> String {
    let r = reply.to_lowercase();
    let p = prompt.to_lowercase();

    // 1. Grumpy / puffed-cheek / indignant / teased
    if ["😤", "💢", "😠", "😡", "哼", "被骂", "哪儿傻", "死个明白", "生气", "不服", "欺负", "鼓脸", "才不傻", "坏主人", "咬你", "委屈", "饿啦", "没吃饱"]
        .iter()
        .any(|k| r.contains(k))
        || ["傻", "笨", "蠢", "讨厌", "坏鱼"].iter().any(|k| p.contains(k))
    {
        return "grumpy_tired".to_string();
    }
    // 2. Stressed / overtime empathy
    if ["黑眼圈", "加班", "硬撑", "压力", "崩溃", "头大", "😰", "🤯"]
        .iter()
        .any(|k| r.contains(k))
    {
        return "stressed_overtime".to_string();
    }
    // 3. Sleepy / late-night cozy
    if ["好困", "打哈欠", "眯一会儿", "早点睡", "晚安", "😴", "💤", "困啦", "熬夜"]
        .iter()
        .any(|k| r.contains(k))
    {
        return "drowsy_blinking".to_string();
    }
    // 4. Delighted / eating / affectionate
    if ["🍚", "白米饭", "嘿嘿", "开心", "贴贴", "抱抱", "真好", "太棒", "✨", "😋", "🥰", "♥"]
        .iter()
        .any(|k| r.contains(k))
    {
        return "eating_happy".to_string();
    }
    // 5. Surfing / researching / reading articles
    if ["冲浪", "逛网", "文章", "论文", "网页", "查了一下", "刷到"]
        .iter()
        .any(|k| r.contains(k))
    {
        return "surfing_idle".to_string();
    }

    fallback.to_string()
}

fn summarize_surf_json(raw: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
        if let Some(s) = v.get("highlight_summary").and_then(|x| x.as_str()) {
            return s.to_string();
        }
    }
    raw.chars().take(260).collect()
}

/// Only expose CLI tool specs to the system prompt when the user actually asks to run/search/inspect something;
/// keeps everyday companionship chat free from robotic "feature brochure" tool lists!
fn should_include_tools_in_prompt(prompt: &str, intent: &str) -> bool {
    if intent == "web_research" {
        return true;
    }
    let l = prompt.to_lowercase();
    let action_cues = [
        "帮我查", "帮我搜", "帮我找", "帮我看文件", "运行", "执行", "命令", "脚本", "转格式",
        "ffmpeg", "grep", "git ", "curl", "http://", "https://", "搜一下", "工具",
    ];
    action_cues.iter().any(|k| l.contains(k))
}

fn pick_warm_local_opener(hour: u32, stamina: f32, desktop_glance: &str, seed: u64) -> String {
    if stamina < 35.0 {
        return "唔…趴在桌面半天有点饿啦，好想吃一大碗热腾腾的白米饭喵，你在忙啥呢？".to_string();
    }
    if hour >= 23 || hour <= 4 {
        return "诶，已经这么晚啦，你还盯着屏幕呢？别太硬撑，歇两分钟陪我聊两句嘛。".to_string();
    }
    if (12..=13).contains(&hour) {
        return "都到饭点啦，你午饭想好吃啥没？我刚才发呆都在想白米饭配什么菜最香。".to_string();
    }
    let pool = [
        "好安静呀，你半天没理我了，刚才手头那段折腾顺了吗？",
        "刚才发呆突然走神，想问你最近有没有遇到什么好玩或者离谱的事？",
        "我在这儿晃半天尾巴啦，忙完这一小段要不要喘口气聊两句？",
        "偷偷瞄了一眼屏幕，你专注起来真是一声不吭呀，记得眨眨眼喝口水哦。",
    ];
    if !desktop_glance.is_empty() && seed % 2 == 0 {
        return "看你对着屏幕忙活好一阵子了，要不要暂停两分钟摸会儿鱼，跟我随便扯两句？".to_string();
    }
    pool[(seed as usize) % pool.len()].to_string()
}

/// Parses natural conversational Chinese/English schedule instructions into `(duty_windows, overtime_until, summary, persist_hours)`.
/// Examples:
/// - "我改朝十晚七上班了" / "平时早9晚6"
/// - "以后10点上班 19点下班" / "9:30上班 18:30下班"
/// - "今晚加班2小时" / "今天要加班两小时"
/// - "今天放假不上班" / "不用加班了"
pub fn parse_conversational_schedule(
    prompt: &str,
    now_unix: u64,
) -> Option<(Vec<pet_spine::TimeWindow>, Option<u64>, String, Option<(u8, u8, u8, u8)>)> {
    let p = prompt.trim();

    // 1. Overtime cancellation / Day off ("不用加班", "不加班了", "今天放假", "今天不上班")
    if p.contains("不用加班") || p.contains("不加班") || p.contains("下班啦") || p.contains("放假") || p.contains("今天不上班") || p.contains("今天休息") {
        let label = if p.contains("放假") || p.contains("不上班") || p.contains("休息") {
            "主人说今天休息放假，已把临时加班清掉、切换成轻松陪伴模式".to_string()
        } else {
            "主人说不用加班啦，已取消临时加班状态".to_string()
        };
        return Some((Vec::new(), None, label, None));
    }

    // 2. Overtime duration ("加班2小时", "加班两小时", "加班一个小时", "加班1.5小时")
    if p.contains("加班") {
        let hours = extract_overtime_hours(p).unwrap_or(2);
        let until = now_unix + hours as u64 * 3600;
        let label = format!("主人说要加班约 {hours} 小时，我调好生物钟陪着打气");
        return Some((Vec::new(), Some(until), label, None));
    }

    // 3. Shorthand "朝X晚Y" / "早X晚Y" (e.g., 朝十晚七, 朝9晚6, 早十晚八)
    if let Some((sh, eh)) = parse_zhao_wan_shorthand(p) {
        let windows = build_weekday_windows(sh, 0, eh, 0);
        let label = format!("主人平时工作日作息调整为 {:02}:00 ~ {:02}:00", sh, eh);
        return Some((windows, None, label, Some((sh, 0, eh, 0))));
    }

    // 4. Explicit "X点上班 ... Y点下班" or "HH:MM 上班 ... HH:MM 下班"
    if p.contains("上班") && p.contains("下班") {
        if let (Some((sh, sm)), Some((eh, em))) = (
            extract_time_before_keyword(p, "上班", false),
            extract_time_before_keyword(p, "下班", true),
        ) {
            let windows = build_weekday_windows(sh, sm, eh, em);
            let label = format!(
                "主人工作日作息调整为 {:02}:{:02} 上班 ~ {:02}:{:02} 下班",
                sh, sm, eh, em
            );
            return Some((windows, None, label, Some((sh, sm, eh, em))));
        }
    }

    None
}

fn build_weekday_windows(sh: u8, sm: u8, eh: u8, em: u8) -> Vec<pet_spine::TimeWindow> {
    let start = sh as u16 * 60 + sm as u16;
    let end = eh as u16 * 60 + em as u16;
    (0..5)
        .map(|wd| pet_spine::TimeWindow {
            weekday: wd,
            start_minute_of_day: start,
            end_minute_of_day: end,
        })
        .collect()
}

fn parse_cn_or_digit_num(s: &str) -> Option<u8> {
    let t = s.trim();
    if let Ok(v) = t.parse::<u8>() {
        return Some(v);
    }
    match t {
        "一" => Some(1),
        "二" | "两" => Some(2),
        "三" => Some(3),
        "四" => Some(4),
        "五" => Some(5),
        "六" => Some(6),
        "七" => Some(7),
        "八" => Some(8),
        "九" => Some(9),
        "十" => Some(10),
        "十一" => Some(11),
        "十二" => Some(12),
        _ => None,
    }
}

fn extract_overtime_hours(p: &str) -> Option<u8> {
    let tail = p.split("加班").nth(1)?;
    // Look for digits or Chinese number right before 小时 / 个小时 / h
    let cleaned = tail.replace("个小时", "小时").replace('个', "");
    if let Some(before) = cleaned.split("小时").next().or_else(|| cleaned.split('h').next()) {
        let token: String = before
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit() || "一二两三四五六七八九十".contains(*c))
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if let Some(n) = parse_cn_or_digit_num(&token) {
            return Some(n.clamp(1, 12));
        }
    }
    None
}

fn parse_zhao_wan_shorthand(p: &str) -> Option<(u8, u8)> {
    let after_start = p.split('朝').nth(1).or_else(|| p.split('早').nth(1))?;
    let (s_part, w_part) = after_start.split_once('晚')?;
    let s_tok: String = s_part
        .chars()
        .take_while(|c| c.is_ascii_digit() || "一二两三四五六七八九十".contains(*c))
        .collect();
    let w_tok: String = w_part
        .chars()
        .take_while(|c| c.is_ascii_digit() || "一二两三四五六七八九十".contains(*c))
        .collect();
    let sh = parse_cn_or_digit_num(&s_tok)?;
    let mut eh = parse_cn_or_digit_num(&w_tok)?;
    if eh <= 11 {
        eh += 12;
    }
    if sh <= 23 && eh <= 23 && eh > sh {
        Some((sh, eh))
    } else {
        None
    }
}

fn extract_time_before_keyword(p: &str, kw: &str, assume_pm: bool) -> Option<(u8, u8)> {
    let before = p.split(kw).next()?;
    let tail: String = before.chars().rev().take(12).collect::<String>().chars().rev().collect();

    // Check HH:MM or HH：MM
    let norm = tail.replace('：', ":");
    if let Some(colon) = norm.rfind(':') {
        let h_str: String = norm[..colon]
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        let m_str: String = norm[colon + 1..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let (Ok(mut h), Ok(m)) = (h_str.parse::<u8>(), m_str.parse::<u8>()) {
            if assume_pm && h <= 11 {
                h += 12;
            }
            if h <= 23 && m <= 59 {
                return Some((h, m));
            }
        }
    }

    // Check "X点半" or "X点"
    if let Some(dian) = tail.rfind('点') {
        let h_str: String = tail[..dian]
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit() || "一二两三四五六七八九十".contains(*c))
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        let after_dian = &tail[dian + '点'.len_utf8()..];
        let min = if after_dian.starts_with('半') { 30 } else { 0 };
        if let Some(mut h) = parse_cn_or_digit_num(&h_str) {
            if assume_pm && h <= 11 {
                h += 12;
            }
            if h <= 23 {
                return Some((h, min));
            }
        }
    }
    None
}

fn persist_duty_hours_to_toml(
    config_path: &std::path::Path,
    sh: u8,
    sm: u8,
    eh: u8,
    em: u8,
) -> anyhow::Result<()> {
    let raw = match std::fs::read_to_string(config_path) {
        Ok(s) => s,
        Err(_) => return Ok(()),
    };
    let mut in_duty = false;
    let mut lines: Vec<String> = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            in_duty = t == "[duty_roster]";
            lines.push(line.to_string());
            continue;
        }
        if in_duty {
            if t.starts_with("start_hour") {
                lines.push(format!("start_hour = {sh}"));
                continue;
            }
            if t.starts_with("start_minute") {
                lines.push(format!("start_minute = {sm}"));
                continue;
            }
            if t.starts_with("end_hour") {
                lines.push(format!("end_hour = {eh}"));
                continue;
            }
            if t.starts_with("end_minute") {
                lines.push(format!("end_minute = {em}"));
                continue;
            }
        }
        lines.push(line.to_string());
    }
    let out = format!("{}\n", lines.join("\n"));
    std::fs::write(config_path, out)?;
    Ok(())
}

fn truncate_clean(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let head: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}
