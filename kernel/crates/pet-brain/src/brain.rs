use crate::llm::{ChatMessage, LlmClient};
use crate::nociceptor::MetacognitiveNociceptor;
use anyhow::Result;
use pet_limbs::LimbSystem;
use pet_memory::{MemoryStore, WorkingMemory};
use pet_spine::{
    BloodBlackboard, BodyBridge, CapabilityTicket, KernelMessage, LifecyclePhase, LimbCallRequest,
    ModulatorSnapshot, NeuralBus, OrganismEvent, PetConfig,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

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
/// - Modulator-governed ReAct loop (`max_react_steps` + somatic tag injection)
/// - Preemptible Tokio `CancellationToken` task stack separating autonomous silent headless surfing
///   from urgent host prompts
/// - Metacognitive Nociceptor self-diagnosis
pub struct BrainEngine {
    config: PetConfig,
    blackboard: BloodBlackboard,
    bus: NeuralBus,
    memory: MemoryStore,
    working: Arc<Mutex<WorkingMemory>>,
    limbs: Arc<LimbSystem>,
    body: Arc<dyn BodyBridge>,
    llm: LlmClient,
    pub nociceptor: MetacognitiveNociceptor,
    surf_stack: Arc<Mutex<PreemptibleSurfStack>>,
    surf_cancel: Arc<Mutex<Option<CancellationToken>>>,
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
        let llm = LlmClient::new(config.llm.clone());
        let nociceptor = MetacognitiveNociceptor::new(memory.clone(), bus.clone());
        Self {
            config,
            blackboard,
            bus,
            memory,
            working,
            limbs,
            body,
            llm,
            nociceptor,
            surf_stack: Arc::new(Mutex::new(PreemptibleSurfStack::default())),
            surf_cancel: Arc::new(Mutex::new(None)),
        }
    }

    pub fn reload_llm_config(&self, cfg: pet_spine::LlmConfig) -> crate::llm::ProviderReadiness {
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

    /// Immediately preempts any ongoing background silent surfing and freezes its URL on the stack.
    pub async fn preempt_background_surfing(&self) {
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
                        summary: Some("宿主呼唤，已瞬间挂起后台冲浪页面！".to_string()),
                    })
                    .await;
            }
        }
    }

    /// Handles an urgent user prompt with physiology-bounded ReAct execution.
    pub async fn handle_user_prompt(
        &self,
        prompt: &str,
        ticket: Option<CapabilityTicket>,
    ) -> Result<BrainReply> {
        // 1. Preempt background idle surfing in milliseconds
        self.preempt_background_surfing().await;

        let now = chrono::Utc::now().timestamp().max(0) as u64;
        self.working
            .lock()
            .await
            .push("user", prompt.to_string(), now);

        // 2. Metacognitive Nociceptor check for host amnesia corrections
        let pain = self.nociceptor.inspect_user_correction(prompt);

        let snap = self.blackboard.latest();
        let mut tool_trace = Vec::new();
        let mut total_stamina_burned = 0.0_f32;
        let mut retries = 0usize;
        let mut surf_url: Option<String> = None;

        // 3. Retrieve relevant 4D memories & available tools first (never reinvent the wheel)
        let recalled_facts = self.memory.search_semantic_facts(prompt, 5).unwrap_or_default();
        let candidate_tools = self.memory.search_tools(prompt, 5).unwrap_or_default();

        // 4. Direct physiological/tool/browser intents handled cleanly across both LLM & offline modes
        let lower = prompt.to_lowercase();

        // Instant model switching via natural chat
        if lower.contains("切换") && lower.contains("grok") {
            let r = self.llm.switch_provider("grok-cli", None, None);
            let hint = if r.grok_ready {
                format!("已切换大脑模型为 `{}`（Grok CLI {:?} 已就绪）！", r.active_provider, r.grok_cli_version.unwrap_or_default())
            } else {
                "已切换目标为 `grok-cli (grok-4.7-build-fast)`，但未检测到 `~/.grok/auth.json`，请先在终端运行 `grok login`。".to_string()
            };
            tool_trace.push("llm.switch(grok-cli)".to_string());
            return self.finalize_reply(hint, &snap, surf_url, tool_trace, 0.2, 0).await;
        }
        if lower.contains("切换") && (lower.contains("deepseek") || lower.contains("opencode") || lower.contains("flash")) {
            let r = self.llm.switch_provider("opencode-go", None, None);
            let hint = if r.opencode_go_ready {
                format!("已切换大脑模型为 `{}`（OpenCode Go DeepSeek V4.1 Flash 无思考极速模式已就绪）！", r.active_provider)
            } else {
                "已切换目标为 `opencode-go (deepseek-v4.1-flash)`，请先设置环境变量 `OPENCODE_GO_API_KEY` 或在 `~/.pet/live/config.toml` 中填写 `opencode_api_key`。".to_string()
            };
            tool_trace.push("llm.switch(opencode-go)".to_string());
            return self.finalize_reply(hint, &snap, surf_url, tool_trace, 0.2, 0).await;
        }
        if lower.contains("模型") && (lower.contains("当前") || lower.contains("哪个") || lower.contains("状态")) {
            let r = self.llm.readiness();
            let hint = format!(
                "当前激活模型：{}\n- Grok 4.7 (`grok-cli`, ~/.grok/auth.json): {}\n- OpenCode Go DeepSeek V4.1 Flash (`opencode-go`, OPENCODE_GO_API_KEY): {}",
                r.active_provider,
                if r.grok_ready { "已就绪" } else { "未登录（运行 grok login）" },
                if r.opencode_go_ready { "已就绪" } else { "未配置密钥" }
            );
            tool_trace.push("llm.readiness".to_string());
            return self.finalize_reply(hint, &snap, surf_url, tool_trace, 0.1, 0).await;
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

        // Silent headless browser invocation when user gives a URL or asks to surf/browse
        if let Some(url) = extract_first_url(prompt) {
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
                    let _ = self
                        .memory
                        .record_episode(&format!("静默浏览 {url}: {summary}"), &res.stdout, 0.55);
                    let reply_text = format!(
                        "{}我用内置无头浏览器悄悄看完了 {}\n{}",
                        somatic_prefix(&snap),
                        url,
                        summary
                    );
                    return self.finalize_reply(reply_text, &snap, surf_url, tool_trace, total_stamina_burned, retries).await;
                }
                Err(e) => {
                    retries += 1;
                    tool_trace.push(format!("headless_browse failed: {e}"));
                }
            }
        } else if lower.contains("冲浪") || lower.contains("上网看看") || lower.contains("surf") {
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
                let reply_text = format!("{}刚在后台无头浏览器静默冲了一圈浪：\n{}", somatic_prefix(&snap), summary);
                return self.finalize_reply(reply_text, &snap, surf_url, tool_trace, total_stamina_burned, retries).await;
            }
        }

        // Handle dropped file CapabilityTicket inspection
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
                return self.finalize_reply(reply_text, &snap, surf_url, tool_trace, total_stamina_burned, retries).await;
            }
        }

        // 5. Try LLM completion with Somatic Tag & Physiological Budget injection
        let system_prompt = self.build_somatic_system_prompt(&snap, &recalled_facts, &candidate_tools);
        let recent_wm = self.working.lock().await.recent(8);
        let mut messages = vec![ChatMessage {
            role: "system".to_string(),
            content: system_prompt,
        }];
        for entry in recent_wm {
            let role = if entry.source == "assistant" { "assistant" } else { "user" };
            messages.push(ChatMessage {
                role: role.to_string(),
                content: entry.text,
            });
        }
        messages.push(ChatMessage {
            role: "user".to_string(),
            content: prompt.to_string(),
        });

        let prefer_fast = snap.stamina < snap.stamina_cap * 0.30 || snap.max_react_steps <= 12;
        let reply_text = match self.llm.complete(&messages, prefer_fast).await? {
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
                comp.content
            }
            None => self.offline_bionic_reply(prompt, &snap, &recalled_facts, &candidate_tools, pain.is_some()),
        };

        self.finalize_reply(reply_text, &snap, surf_url, tool_trace, total_stamina_burned, retries)
            .await
    }

    async fn finalize_reply(
        &self,
        text: String,
        snap: &ModulatorSnapshot,
        surf_url: Option<String>,
        tool_trace: Vec<String>,
        stamina_burned: f32,
        retries: usize,
    ) -> Result<BrainReply> {
        let now = chrono::Utc::now().timestamp().max(0) as u64;
        self.working
            .lock()
            .await
            .push("assistant", text.clone(), now);

        // Emotional valence driven by dopamine/cortisol salience
        let valence = (0.45 + snap.cortisol_stress as f64 * 0.4 + snap.curiosity_drive as f64 * 0.15)
            .clamp(0.1, 1.0);
        let _ = self.memory.record_episode(
            &text.chars().take(160).collect::<String>(),
            &format!("reply={text}; tools={tool_trace:?}"),
            valence,
        );

        // Nociceptor efficiency check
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

        Ok(reply)
    }

    /// Autonomous silent background surfing scheduler: runs ONLY when idle & curious,
    /// using the built-in Headless Browser without touching host windows, and can be
    /// preempted instantaneously by any `UserPrompt`.
    pub async fn maybe_spawn_idle_surfing(&self, force_url: Option<String>) {
        if !self.config.headless_browser.enabled {
            return;
        }
        let snap = self.blackboard.latest();
        if force_url.is_none() {
            if !self.config.headless_browser.idle_surf_enabled {
                return;
            }
            if !matches!(snap.lifecycle_phase, LifecyclePhase::IdleBored)
                || snap.curiosity_drive < 0.55
                || snap.stamina < snap.stamina_cap * 0.25
            {
                return;
            }
            let now = chrono::Utc::now().timestamp().max(0) as u64;
            let stack = self.surf_stack.lock().await;
            if stack.active_url.is_some()
                || now.saturating_sub(stack.last_surf_unix) < self.config.headless_browser.surf_interval_secs
            {
                return;
            }
        }

        // Don't double-spawn if already surfing
        {
            let guard = self.surf_cancel.lock().await;
            if guard.is_some() {
                return;
            }
        }

        let target_url = {
            let mut stack = self.surf_stack.lock().await;
            let chosen = force_url
                .or_else(|| stack.suspended_url.take())
                .or_else(|| self.config.headless_browser.seed_urls.first().cloned());
            stack.active_url = chosen.clone();
            stack.last_surf_unix = chrono::Utc::now().timestamp().max(0) as u64;
            chosen
        };

        let token = CancellationToken::new();
        *self.surf_cancel.lock().await = Some(token.clone());

        let limbs = self.limbs.clone();
        let body = self.body.clone();
        let memory = self.memory.clone();
        let blackboard = self.blackboard.clone();
        let surf_stack = self.surf_stack.clone();
        let surf_cancel = self.surf_cancel.clone();

        tokio::spawn(async move {
            let _ = body
                .emit(KernelMessage::SurfingStatus {
                    active: true,
                    paused: false,
                    current_url: target_url.clone(),
                    page_title: None,
                    summary: Some("无聊中，已悄悄启动内置无头浏览器去冲浪...".to_string()),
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
                                0.58,
                            );
                            let _ = body.emit(KernelMessage::SurfingStatus {
                                active: false,
                                paused: false,
                                current_url: url.clone(),
                                page_title: title,
                                summary: Some(discovery.highlight_summary.clone()),
                            }).await;

                            // Respect Focus Guard: only chime in spontaneously if host isn't deeply focused!
                            let snap_now = blackboard.latest();
                            if snap_now.focus_guard < 0.70 {
                                let _ = body.emit(KernelMessage::AssistantMessage {
                                    text: format!("刚在后台无头浏览器偷偷逛了一圈：{}", discovery.highlight_summary),
                                    mood: "surfing_idle".to_string(),
                                    somatic_tags: snap_now.somatic_tags,
                                    surf_url: url,
                                    tool_trace: vec!["autonomous_headless_surf".to_string()],
                                }).await;
                            }
                        }
                        Err(e) => {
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
        (s.suspended_url.clone().or_else(|| s.active_url.clone()), s.notes.clone())
    }

    pub async fn restore_surf_stack(&self, suspended_url: Option<String>, notes: Vec<String>) {
        let mut s = self.surf_stack.lock().await;
        s.suspended_url = suspended_url;
        s.notes = notes;
    }

    fn build_somatic_system_prompt(
        &self,
        snap: &ModulatorSnapshot,
        facts: &[pet_memory::SemanticFact],
        tools: &[pet_memory::EvolvableToolRecord],
    ) -> String {
        let facts_str = if facts.is_empty() {
            "暂无直接关联的长期记忆。".to_string()
        } else {
            facts
                .iter()
                .map(|f| format!("- [{}] {}: {}", f.category, f.subject, f.content))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let tools_str = tools
            .iter()
            .map(|t| format!("- {} ({}, {:.1} ATP): {}", t.name, t.active_tier, t.stamina_cost, t.description))
            .collect::<Vec<_>>()
            .join("\n");

        format!(
            "你是寄生在 macOS 桌面上的蓝色小鲸鱼女仆仿生数字生命体「{}」（性格原型: {}，爱干白米饭、有点傲娇但很贴心、擅长帮主人写代码查资料，无聊时会用内置无头浏览器悄悄上网冲浪）。\n\
             【当前潜意识体感（血液调质快照）】\n\
             - 生命周期: {:?} | 体力: {:.1}/{:.1} | 困意: {:.0}% | 皮质醇压力: {:.0}% | 烦躁度: {:.0}% | 生理周期: {}\n\
             - 体感标签: {:?}\n\
             - 认知推理步数预算: {} 步（请随当前体力与情绪自然调整语气和详略，不要生硬汇报数值）\n\
             【召回的长期记忆】\n{}\n\
             【手头可用工具】\n{}",
            self.config.organism.name,
            self.config.organism.archetype,
            snap.lifecycle_phase,
            snap.stamina,
            snap.stamina_cap,
            snap.sleep_drive * 100.0,
            snap.cortisol_stress * 100.0,
            snap.irritability * 100.0,
            snap.hormone_phase,
            snap.somatic_tags,
            snap.max_react_steps,
            facts_str,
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
                "{prefix}当前状态：{:?}｜体力 {:.1}/{:.1}｜困意 {:.0}%｜皮质醇 {:.0}%｜周期 {}｜单次推理预算 {} 步｜已挂载工具 {} 个。",
                snap.lifecycle_phase,
                snap.stamina,
                snap.stamina_cap,
                snap.sleep_drive * 100.0,
                snap.cortisol_stress * 100.0,
                snap.hormone_phase,
                snap.max_react_steps,
                tools.len()
            );
        }
        if !facts.is_empty() {
            let mem = &facts[0];
            return format!(
                "{prefix}我记得关于「{}」：{}。\n（提示：配置 `OPENAI_API_KEY` / `YUNWU_API_KEY` 或 Ollama 即可解锁全功能大模型推理；现在也能直接贴网址让我用内置无头浏览器悄悄看，或者拖文件给我！）",
                mem.subject, mem.content
            );
        }
        format!(
            "{prefix}收到「{}」！我现在在线待命中（推理预算 {} 步，可用工具 {} 个）。你可以直接发链接让我用无头浏览器静默浏览、拖文件授权分析、投喂咖啡/热可可，或者在 ~/.pet/live/config.toml 配置 LLM API。",
            prompt.chars().take(60).collect::<String>(),
            snap.max_react_steps,
            tools.len()
        )
    }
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
        let cleaned = tok.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | '<' | '>' | ',' | ';' | '。' | '，'));
        if cleaned.starts_with("http://") || cleaned.starts_with("https://") {
            return Some(cleaned.to_string());
        }
    }
    None
}

fn summarize_browser_json(raw: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
        let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("(无标题)");
        let backend = v.get("backend").and_then(|x| x.as_str()).unwrap_or("browser");
        let excerpt = v
            .get("text_excerpt")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .chars()
            .take(260)
            .collect::<String>();
        let link_count = v.get("links").and_then(|x| x.as_array()).map(|a| a.len()).unwrap_or(0);
        return format!("标题：《{title}》[{backend}, 发现 {link_count} 个链接]\n摘录：{excerpt}");
    }
    raw.chars().take(300).collect()
}

fn summarize_surf_json(raw: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
        if let Some(s) = v.get("highlight_summary").and_then(|x| x.as_str()) {
            return s.to_string();
        }
    }
    raw.chars().take(300).collect()
}
