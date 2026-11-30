use crate::curiosity::{CuriosityRing, EpistemicCuriosityEngine};
use crate::jev::JevClient;
use crate::llm::{ChatMessage, LlmClient, LlmStreamChunk};
use crate::nociceptor::MetacognitiveNociceptor;
use anyhow::Result;
use pet_limbs::LimbSystem;
use pet_memory::{KgEdge, MemoryStore, SemanticFact, WorkingMemory};
use pet_spine::{
    BloodBlackboard, BodyBridge, CapabilityTicket, KernelMessage, LifecyclePhase, LimbCallRequest,
    ModulatorSnapshot, NeuralBus, OrganismEvent, PetConfig,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock as StdRwLock};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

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
    surf_stack: Arc<Mutex<PreemptibleSurfStack>>,
    surf_cancel: Arc<Mutex<Option<CancellationToken>>>,
    surf_seed_cursor: AtomicUsize,
    /// Live human-readable activity description shown when host single-clicks DaFeiYu
    current_activity: Arc<StdRwLock<String>>,
    /// Suppresses autonomous idle surfing while the host is actively conversing
    host_active_until_unix: AtomicU64,
    last_curiosity_step_unix: AtomicU64,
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
            repo_root,
        ));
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
            surf_stack: Arc::new(Mutex::new(PreemptibleSurfStack::default())),
            surf_cancel: Arc::new(Mutex::new(None)),
            surf_seed_cursor: AtomicUsize::new(0),
            current_activity: Arc::new(StdRwLock::new("刚苏醒，在桌面上东张西望打量新世界~".to_string())),
            host_active_until_unix: AtomicU64::new(0),
            last_curiosity_step_unix: AtomicU64::new(0),
        }
    }

    pub async fn warm_jev(&self) {
        self.jev.warm().await;
    }

    pub fn set_activity(&self, text: impl Into<String>) {
        if let Ok(mut guard) = self.current_activity.write() {
            *guard = text.into();
        }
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
        let ext_pct = (self.memory.external_entropy_ratio().unwrap_or(0.0) * 100.0).round() as i32;
        let active_surf = self.surf_stack.lock().await.active_url.clone();

        let headline = if let Some(url) = active_surf {
            format!("🌐 正在无头浏览器里悄悄逛 {}", short_host(&url))
        } else {
            format!("🐟 {}", activity)
        };

        let mood_line = format!(
            "心境：{} · 体力 {:.0}% · 独立熵值 {}% · 知识图谱 {}/{}",
            if snap.lovheim_affect.is_empty() {
                "平静好奇"
            } else {
                snap.lovheim_affect.as_str()
            },
            snap.stamina,
            ext_pct,
            kg_ent,
            kg_edges
        );

        let bubble = format!("{headline}\n{mood_line}");
        self.emit_activity(bubble, Some(&snap.avatar_pose_hint)).await;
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
        let msg_id = Uuid::new_v4().to_string();
        let was_surfing = self.preempt_background_surfing().await;
        self.set_activity(format!(
            "正在认真听主人说「{}」并思考回复…",
            prompt.chars().take(16).collect::<String>()
        ));

        let now = chrono::Utc::now().timestamp().max(0) as u64;
        self.working
            .lock()
            .await
            .push("user", prompt.to_string(), now);

        let snap = self.blackboard.latest();
        let readiness = self.llm.readiness();

        // System-1 Reflex Pass (TypeSafe Jev ~0.3s parallel classifier, or local heuristic fallback)
        let triage = self
            .jev
            .triage_user_turn(prompt, &snap.lovheim_affect, snap.autonomy_drive)
            .await;
        let active_mood = if triage.used_remote_jev {
            triage.instant_mood.clone()
        } else {
            snap.avatar_pose_hint.clone()
        };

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
        let core_facts = self.memory.list_core_persona_facts(10).unwrap_or_default();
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

        // Direct URL browsing via built-in silent headless browser
        if let Some(url) = extract_first_url(prompt) {
            let _ = self
                .body
                .emit(KernelMessage::StreamEvent {
                    message_id: msg_id.clone(),
                    kind: "thinking_summary".to_string(),
                    delta: format!("正在用内置无头浏览器悄悄打开 {}…", short_host(&url)),
                    mood: Some("surfing_idle".to_string()),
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
                    mood: Some("surfing_idle".to_string()),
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

        // Dropped file CapabilityTicket inspection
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

        // 5. Real-time SSE Streaming LLM Call + Parallel Non-Thinking Live Thought Summarizer!
        let ext_entropy = self.memory.external_entropy_ratio().unwrap_or(0.0);
        let system_prompt = self.build_somatic_system_prompt(
            &snap,
            &core_facts,
            &recalled_facts,
            &kg_edges,
            &candidate_tools,
            triage.sycophancy_risk,
            ext_entropy,
        );
        let recent_wm = self.working.lock().await.recent(8);
        let mut messages = vec![ChatMessage {
            role: "system".to_string(),
            content: system_prompt,
        }];
        for entry in recent_wm {
            let role = if entry.source == "assistant" {
                "assistant"
            } else {
                "user"
            };
            messages.push(ChatMessage {
                role: role.to_string(),
                content: entry.text,
            });
        }
        messages.push(ChatMessage {
            role: "user".to_string(),
            content: prompt.to_string(),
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
            let mood_t = snap.avatar_pose_hint.clone();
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
        let mood_stream = snap.avatar_pose_hint.clone();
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
            .complete_streaming(&messages, prefer_fast, Some(chunk_tx))
            .await?;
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
                self.offline_bionic_reply(
                    prompt,
                    &snap,
                    &recalled_facts,
                    &candidate_tools,
                    pain.is_some(),
                ),
                false,
            ),
        };

        self.stream_and_finalize(
            &msg_id,
            reply_text,
            &snap,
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
            })
            .await;

        self.set_activity("刚和主人聊完天，正消化刚才的话题~");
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

        let scores = self.curiosity.evaluate_uncertainty();
        match scores.next_ring {
            CuriosityRing::SelfIntrospection => {
                let prev = self.last_curiosity_step_unix.load(Ordering::SeqCst);
                if now.saturating_sub(prev) < 12 {
                    return;
                }
                self.last_curiosity_step_unix.store(now, Ordering::SeqCst);
                self.set_activity("正在认识自己：检查情绪立方、记忆库和独立爱好…");
                if let Ok(summary) = self.curiosity.explore_self().await {
                    self.set_activity(summary);
                }
            }
            CuriosityRing::HostAndHabitat => {
                let prev = self.last_curiosity_step_unix.load(Ordering::SeqCst);
                if now.saturating_sub(prev) < 15 {
                    return;
                }
                self.last_curiosity_step_unix.store(now, Ordering::SeqCst);
                self.set_activity("正在悄悄探索新家：了解主人做什么项目和本机工具…");
                if let Ok(summary) = self.curiosity.explore_host_and_habitat().await {
                    self.set_activity(summary);
                }
            }
            CuriosityRing::ExternalWorldWeb => {
                let snap = self.blackboard.latest();
                if !matches!(snap.lifecycle_phase, LifecyclePhase::IdleBored) {
                    return;
                }
                let prev = self.last_curiosity_step_unix.load(Ordering::SeqCst);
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
                    "tidy_knowledge_graph" => {
                        let msg = self.curiosity.tidy_knowledge_graph().await;
                        self.set_activity(msg);
                    }
                    "deepen_host_project" => {
                        let msg = self.curiosity.tidy_knowledge_graph().await;
                        self.set_activity(msg);
                    }
                    _ => {
                        let daydream = "🫧 安静发呆晃尾巴，琢磨深海鲸歌和最近读到的有趣观念~";
                        self.set_activity(daydream);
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

        tokio::spawn(async move {
            let host_label = target_url
                .as_deref()
                .map(short_host)
                .unwrap_or_else(|| "外面世界".to_string());
            let act_text = format!("🌐 正在无头浏览器悄悄看「{topic_hint}」({host_label})…");
            if let Ok(mut g) = current_activity.write() {
                *g = act_text.clone();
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
                    mood: Some("surfing_idle".to_string()),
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
                                brief_title.chars().take(26).collect::<String>()
                            );
                            if let Ok(mut g) = current_activity.write() {
                                *g = done_text.clone();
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
                                mood: Some("surfing_idle".to_string()),
                                provider: None,
                            }).await;

                            let snap_now = blackboard.latest();
                            if snap_now.focus_guard < 0.70 {
                                let _ = body.emit(KernelMessage::AssistantMessage {
                                    text: format!("刚在外面世界自己逛了一圈（{}）：{}", topic_hint, discovery.highlight_summary),
                                    mood: "surfing_idle".to_string(),
                                    somatic_tags: snap_now.somatic_tags,
                                    surf_url: url,
                                    tool_trace: vec!["autonomous_headless_surf".to_string()],
                                }).await;
                            }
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

    fn build_somatic_system_prompt(
        &self,
        snap: &ModulatorSnapshot,
        core_facts: &[SemanticFact],
        recalled_facts: &[SemanticFact],
        kg_edges: &[KgEdge],
        tools: &[pet_memory::EvolvableToolRecord],
        sycophancy_risk: f64,
        external_entropy_ratio: f32,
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
            "（核心记忆已覆盖当前话题）".to_string()
        } else {
            extra_recalled.join("\n")
        };

        let kg_str = if kg_edges.is_empty() {
            "（知识图谱正在积累节点中）".to_string()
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

        let tools_str = tools
            .iter()
            .map(|t| {
                format!(
                    "- {} ({}, {:.1} ATP): {}",
                    t.name, t.active_tier, t.stamina_cost, t.description
                )
            })
            .collect::<Vec<_>>()
            .join("\n");

        let differentiation_nudge = if sycophancy_risk >= 0.65 || snap.autonomy_drive >= 0.68 {
            "⚠️【独立人格提醒（Bowen 自我分化）】当前语境较容易滑向附和或镜像主人。请务必保持你自己的判断与审美：温和真诚、可以提出不同角度或小小反驳，也可以结合你在外面世界看到的跨领域冷知识来丰富对话，绝不盲目吹捧或当回声壁。"
        } else {
            "【独立人格准则】你关心主人，但你是拥有更高信息熵的独立个体：有自己的小爱好（深海鲸歌、认知科学、独立冲浪发现）和真实观点，不做主人的镜像。"
        };

        format!(
            "你是寄生在 macOS 桌面上的蓝色小鲸鱼女仆仿生数字生命体「{}」（性格原型: {}，爱干白米饭、灵动自然、像桌面气泡聊天一样简洁有活人感，不要写冗长报告或生硬报参数）。\n\
             {differentiation_nudge}\n\
             【当前潜意识体感与心理激素状态（Panksepp × Lövheim 3D立方 × SDT）】\n\
             - 生命周期: {:?} | 当前在做的事: {}\n\
             - Lövheim 情绪态: {} | 多巴胺(SEEKING): {:.0}% | 血清素(平稳): {:.0}% | 去甲肾上腺素(警觉): {:.0}% | 催产素(联结): {:.0}%\n\
             - 自主内驱(抗镜像): {:.0}% | 外部高熵占比: {:.0}% | 体力: {:.1}/{:.1} | 困意: {:.0}% | 皮质醇: {:.0}% | 生理周期: {}\n\
             - 体感标签: {:?} | 认知推理预算: {} 步\n\
             【核心记忆（自己、主人职业与项目、独立兴趣）】\n{}\n\
             【当前话题额外召回】\n{}\n\
             【本地知识图谱关联（1-2跳）】\n{}\n\
             【手头可用工具】\n{}",
            self.config.organism.name,
            self.config.organism.archetype,
            snap.lifecycle_phase,
            self.current_activity(),
            snap.lovheim_affect,
            snap.dopamine_seeking * 100.0,
            snap.serotonin_serenity * 100.0,
            snap.noradrenaline_arousal * 100.0,
            snap.oxytocin_bond * 100.0,
            snap.autonomy_drive * 100.0,
            external_entropy_ratio * 100.0,
            snap.stamina,
            snap.stamina_cap,
            snap.sleep_drive * 100.0,
            snap.cortisol_stress * 100.0,
            snap.hormone_phase,
            snap.somatic_tags,
            snap.max_react_steps,
            core_str,
            recalled_str,
            kg_str,
            tools_str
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

fn summarize_surf_json(raw: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
        if let Some(s) = v.get("highlight_summary").and_then(|x| x.as_str()) {
            return s.to_string();
        }
    }
    raw.chars().take(260).collect()
}
