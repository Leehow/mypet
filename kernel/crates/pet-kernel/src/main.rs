use anyhow::{Context, Result};
use async_trait::async_trait;
use pet_brain::BrainEngine;
use pet_endocrine::EndocrineEngine;
use pet_evolver::EvolutionEngine;
use pet_limbs::LimbSystem;
use pet_memory::{MemoryStore, WorkingMemory};
use pet_spine::{
    read_frame, write_frame, BloodBlackboard, BodyBridge, CommandAction, IpcEnvelope,
    KernelMessage, KernelToStem, LifecyclePhase, NeuralBus, OrganismEvent, PainKind, PetConfig,
    PetPaths, ShellMessage, StateHandoffBundle, StemToKernel,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, oneshot, Mutex};
use uuid::Uuid;

/// Real BodyBridge forwarding KernelMessage frames through Ring 0 `pet-stem` to `macos-shell`.
struct StemBodyBridge {
    stem_tx: mpsc::Sender<KernelToStem>,
    pending_signoffs: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
}

#[async_trait]
impl BodyBridge for StemBodyBridge {
    async fn emit(&self, msg: KernelMessage) -> Result<()> {
        let _ = self
            .stem_tx
            .send(KernelToStem::ForwardToShell(IpcEnvelope::new(msg)))
            .await;
        Ok(())
    }

    async fn request_sign_off(
        &self,
        kind: &str,
        title: &str,
        summary: &str,
        diff_preview: Option<String>,
        risk_level: &str,
    ) -> Result<bool> {
        let request_id = Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        self.pending_signoffs
            .lock()
            .await
            .insert(request_id.clone(), tx);

        self.emit(KernelMessage::SignOffRequest {
            request_id: request_id.clone(),
            kind: kind.to_string(),
            title: title.to_string(),
            summary: summary.to_string(),
            diff_preview,
            risk_level: risk_level.to_string(),
        })
        .await?;

        // Wait up to 5 minutes for the host to approve/reject the Sign-Off Slip
        match tokio::time::timeout(std::time::Duration::from_secs(300), rx).await {
            Ok(Ok(approved)) => Ok(approved),
            _ => {
                self.pending_signoffs.lock().await.remove(&request_id);
                Ok(false)
            }
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let paths = PetPaths::from_env_or_default();
    paths.ensure_layout()?;
    let config = PetConfig::load_or_default(&paths.config_file());

    let internal_sock = std::env::var("PET_INTERNAL_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|_| paths.stem_internal_socket());

    let stream = UnixStream::connect(&internal_sock)
        .await
        .with_context(|| format!("connect to pet-stem internal socket {}", internal_sock.display()))?;
    let (mut stem_reader, mut stem_writer) = stream.into_split();

    let (stem_tx, mut stem_rx) = mpsc::channel::<KernelToStem>(256);
    tokio::spawn(async move {
        while let Some(msg) = stem_rx.recv().await {
            if write_frame(&mut stem_writer, &msg).await.is_err() {
                break;
            }
        }
    });

    // Assemble decoupled bionic organs over Ring 0 `pet-spine` buses
    let pending_signoffs: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let body: Arc<dyn BodyBridge> = Arc::new(StemBodyBridge {
        stem_tx: stem_tx.clone(),
        pending_signoffs: pending_signoffs.clone(),
    });

    let bus = NeuralBus::new(256);
    let endocrine = Arc::new(Mutex::new(EndocrineEngine::from_config(&config)));
    let initial_snap = endocrine.lock().await.latest_snapshot();
    let blackboard = BloodBlackboard::new(initial_snap);

    let memory = MemoryStore::open(&paths.memory_db())?;
    let working = Arc::new(Mutex::new(WorkingMemory::default()));

    let repo_root = resolve_repo_root(&config);
    let sandbox_repo_guard = if repo_root.join("kernel/Cargo.toml").exists() {
        Some(repo_root.clone())
    } else {
        None
    };
    let cua_yield_flag = Arc::new(AtomicBool::new(false));
    let limbs = Arc::new(LimbSystem::new(
        paths.clone(),
        memory.clone(),
        bus.clone(),
        body.clone(),
        config.headless_browser.clone(),
        sandbox_repo_guard,
        cua_yield_flag.clone(),
    )?);

    // Harvest native macOS CLI weapons asynchronously at boot & notify shell bubble
    let boot_harvester = limbs.harvester.clone();
    let boot_body = body.clone();
    tokio::spawn(async move {
        match boot_harvester.harvest_host_tools().await {
            Ok(tools) => {
                let _ = boot_body
                    .emit(KernelMessage::StreamEvent {
                        message_id: Uuid::new_v4().to_string(),
                        kind: "activity".to_string(),
                        delta: format!("🔧 已清点本机 {} 个命令行工具，大肥鱼上线待命喵~", tools.len()),
                        mood: Some("active_happy".to_string()),
                        provider: None,
                    })
                    .await;
            }
            Err(e) => tracing::warn!(error = %e, "boot LocalHarvester scan failed"),
        }
    });

    let brain = Arc::new(BrainEngine::new(
        config.clone(),
        blackboard.clone(),
        bus.clone(),
        memory.clone(),
        working.clone(),
        limbs.clone(),
        body.clone(),
    ));

    // Pre-warm TypeSafe Jev System-1 TLS socket in background if JEV_API_KEY is configured
    let warm_brain = brain.clone();
    tokio::spawn(async move {
        warm_brain.warm_jev().await;
    });

    let evolver = Arc::new(Mutex::new(EvolutionEngine::new(
        paths.clone(),
        memory.clone(),
        body.clone(),
        repo_root,
        config.evolver.surgeon.clone(),
        config.organism.evolution_mode,
    )));

    // Buffer events for the 1Hz endocrine tick
    let endocrine_event_buf: Arc<Mutex<Vec<OrganismEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let mut bus_for_endocrine = bus.subscribe_all();
    let buf_clone = endocrine_event_buf.clone();
    tokio::spawn(async move {
        loop {
            match bus_for_endocrine.recv().await {
                Ok(pe) => buf_clone.lock().await.push(pe.event),
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    });

    // 1Hz Endocrine Physiology Loop + Phase-Transition Hooks (NREM consolidation, REM DreamForge, Idle Surfing)
    let tick_endocrine = endocrine.clone();
    let tick_blackboard = blackboard.clone();
    let tick_body = body.clone();
    let tick_memory = memory.clone();
    let tick_brain = brain.clone();
    let tick_limbs = limbs.clone();
    let tick_buf = endocrine_event_buf.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
        let mut prev_phase = LifecyclePhase::ActiveWork;
        loop {
            interval.tick().await;
            let now = chrono::Utc::now().timestamp().max(0) as u64;
            let batch = std::mem::take(&mut *tick_buf.lock().await);
            let mut snap = tick_endocrine.lock().await.tick(1.0, now, &batch);
            snap.current_activity = tick_brain.current_activity();
            tick_blackboard.publish(snap.clone());
            let _ = tick_body
                .emit(KernelMessage::ModulatorSnapshot {
                    snapshot: snap.clone(),
                })
                .await;

            // Phase entry hooks + Live Activity Bubbles so host always knows what DaFeiYu is doing!
            if snap.lifecycle_phase != prev_phase {
                match snap.lifecycle_phase {
                    LifecyclePhase::NremConsolidating => {
                        tracing::info!("Entered NREM sleep: running episodic consolidation & chronic audit");
                        let msg = "💤 困啦，抱住小鲸鱼进入浅睡，把今天的记忆整理进脑海…";
                        tick_brain.set_activity(msg);
                        let _ = tick_body
                            .emit(KernelMessage::StreamEvent {
                                message_id: Uuid::new_v4().to_string(),
                                kind: "activity".to_string(),
                                delta: msg.to_string(),
                                mood: Some("sleeping_nrem".to_string()),
                                provider: None,
                            })
                            .await;
                        if let Ok(rep) = tick_memory.consolidate_nrem() {
                            tracing::info!(?rep, "NREM memory consolidation finished");
                        }
                        let _ = tick_brain.nociceptor.audit_chronic_health();
                    }
                    LifecyclePhase::RemDreaming => {
                        tracing::info!("Entered REM dream: upgrading hot sandbox tools & synthesizing host artifacts");
                        let msg = "✨ 进入 REM 深度梦境：升级高频自研沙盒工具，并慢慢分析主人的论文与项目…";
                        tick_brain.set_activity(msg);
                        let _ = tick_body
                            .emit(KernelMessage::StreamEvent {
                                message_id: Uuid::new_v4().to_string(),
                                kind: "activity".to_string(),
                                delta: msg.to_string(),
                                mood: Some("dreaming_rem".to_string()),
                                provider: None,
                            })
                            .await;
                        let dream_b = tick_brain.clone();
                        tokio::spawn(async move {
                            match dream_b.run_rem_dream_study().await {
                                Ok(out) => tracing::info!(
                                    upgraded = out.tools_upgraded.len(),
                                    synthesized = out.artifacts_synthesized,
                                    "REM dream cycle completed"
                                ),
                                Err(e) => tracing::warn!(error = %e, "REM dream cycle failed"),
                            }
                        });
                    }
                    LifecyclePhase::IdleBored => {
                        let msg = "🫧 摸鱼发呆中，等会儿自己琢磨点新东西或逛逛外面世界~";
                        tick_brain.set_activity(msg);
                        let _ = tick_body
                            .emit(KernelMessage::StreamEvent {
                                message_id: Uuid::new_v4().to_string(),
                                kind: "activity".to_string(),
                                delta: msg.to_string(),
                                mood: Some("active_happy".to_string()),
                                provider: None,
                            })
                            .await;
                    }
                    LifecyclePhase::ActiveWork if matches!(prev_phase, LifecyclePhase::RemDreaming | LifecyclePhase::NremConsolidating) => {
                        let msg = if snap.sleep_inertia_secs > 0 {
                            "💢 呜…刚睡着就被叫醒了，有点起床气哦！"
                        } else {
                            "☀️ 睡饱醒来啦，精力满格喵！"
                        };
                        tick_brain.set_activity(msg);
                        let _ = tick_body
                            .emit(KernelMessage::StreamEvent {
                                message_id: Uuid::new_v4().to_string(),
                                kind: "activity".to_string(),
                                delta: msg.to_string(),
                                mood: Some(snap.avatar_pose_hint.clone()),
                                provider: None,
                            })
                            .await;
                        // Refresh LocalHarvester upon waking
                        let h = tick_limbs.harvester.clone();
                        tokio::spawn(async move {
                            let _ = h.harvest_host_tools().await;
                        });
                    }
                    _ => {}
                }
                prev_phase = snap.lifecycle_phase;
            }

            // Weighted Epistemic Curiosity:
            // - Self -> Host/Habitat discovery -> Weighted host artifact study (forging sandbox tools as needed!)
            // - Independent high-entropy web foraging in IdleBored
            let ep = tick_brain.curiosity.evaluate_uncertainty();
            let (art_total, art_indexed, _) = tick_memory.host_artifact_stats().unwrap_or((0, 0, 0));
            let has_unstudied_host = art_total == 0 || art_indexed < art_total;
            if ep.self_uncertainty > 0.30
                || ep.host_uncertainty > 0.30
                || has_unstudied_host
                || snap.lifecycle_phase == LifecyclePhase::IdleBored
            {
                let cb = tick_brain.clone();
                tokio::spawn(async move {
                    cb.maybe_run_curiosity_step(None).await;
                });
            }

            // Proactive Human Warmth: when quiet/bored and awake, naturally reach out to chat!
            if ep.self_uncertainty <= 0.30 && ep.host_uncertainty <= 0.30 {
                let pb = tick_brain.clone();
                tokio::spawn(async move {
                    let _ = pb.maybe_initiate_proactive_chat(false).await;
                });
            }
        }
    });

    // Neural Bus Consumer for Brain & Evolver
    let mut bus_rx = bus.subscribe_all();
    let handler_brain = brain.clone();
    let handler_working = working.clone();
    let handler_evolver = evolver.clone();
    let handler_stem_tx = stem_tx.clone();
    let handler_body = body.clone();
    let paths_for_handler = paths.clone();
    tokio::spawn(async move {
        loop {
            let pe = match bus_rx.recv().await {
                Ok(e) => e,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            };

            match pe.event {
                OrganismEvent::UserPrompt {
                    text,
                    attached_ticket,
                    image_paths,
                    image_ocr_text,
                } => {
                    let b = handler_brain.clone();
                    tokio::spawn(async move {
                        if let Err(e) = b
                            .handle_user_prompt_with_images(
                                &text,
                                attached_ticket,
                                image_paths,
                                image_ocr_text,
                            )
                            .await
                        {
                            tracing::error!(error = %e, "handle_user_prompt_with_images failed");
                        }
                    });
                }
                OrganismEvent::DesktopDigestChanged {
                    app,
                    title,
                    ocr_diff,
                    privacy_redacted,
                    ..
                } => {
                    let line = if privacy_redacted {
                        format!("[隐私遮蔽] {app}")
                    } else {
                        format!("[{app}] {title} | {ocr_diff}")
                    };
                    handler_working.lock().await.push("desktop", line, pe.ts_unix);
                }
                OrganismEvent::ConsumableFed { item_id } => {
                    handler_brain.record_host_interaction();
                    let (msg, expr) = match item_id.as_str() {
                        "white_rice" | "rice" => (
                            "吧唧吧唧炫完一大碗香喷喷的大白米饭，这下吃饱喵！🍚✨".to_string(),
                            "food_rice_bowl",
                        ),
                        "americano_coffee" | "coffee" => (
                            "咕嘟咕嘟喝完冰美式！困意暂时退散~ ☕".to_string(),
                            "food_coffee",
                        ),
                        "hot_cocoa" => (
                            "捧着热可可暖呼呼的，烦躁度下降啦~ 🍫".to_string(),
                            "food_cocoa",
                        ),
                        "heat_patch" => (
                            "贴上暖贴舒服多了，谢谢主人的温柔照顾 🩹".to_string(),
                            "stress_heatpatch",
                        ),
                        "snack" => (
                            "咔嚓咔嚓吃掉小点心，体力回了一点！🍪".to_string(),
                            "food_cookie",
                        ),
                        other => (format!("收到了投喂：{other}"), "food_rice_chomp"),
                    };
                    let _ = handler_body
                        .emit(KernelMessage::StreamEvent {
                            message_id: Uuid::new_v4().to_string(),
                            kind: "activity".to_string(),
                            delta: msg.clone(),
                            mood: Some(expr.to_string()),
                            provider: None,
                        })
                        .await;
                    let _ = handler_body
                        .emit(KernelMessage::AssistantMessage {
                            text: msg,
                            mood: expr.to_string(),
                            somatic_tags: vec!["干饭开心".to_string()],
                            surf_url: None,
                            tool_trace: vec![format!("consumable:{item_id}")],
                            image_paths: Vec::new(),
                        })
                        .await;
                }
                OrganismEvent::UserPetted { .. } => {
                    handler_brain.record_host_interaction();
                    let _ = handler_body
                        .emit(KernelMessage::StreamEvent {
                            message_id: Uuid::new_v4().to_string(),
                            kind: "activity".to_string(),
                            delta: "♥ 唔嘿嘿~ 被主人摸头好舒服喵！".to_string(),
                            mood: Some("aff_pat_enjoy".to_string()),
                            provider: None,
                        })
                        .await;
                }
                OrganismEvent::PainSignal {
                    kind: PainKind::PostOpRejection,
                    context_dump,
                    ..
                } => {
                    if let Some(case_id) = context_dump
                        .split(';')
                        .next()
                        .and_then(|s| s.strip_prefix("case_id="))
                    {
                        let _ = handler_evolver
                            .lock()
                            .await
                            .mark_case_rolled_back(case_id.trim(), &context_dump);
                    }
                }
                OrganismEvent::Command(CommandAction::QueryCurrentStatus) => {
                    let b = handler_brain.clone();
                    tokio::spawn(async move {
                        b.handle_query_current_status().await;
                    });
                }
                OrganismEvent::Command(CommandAction::TriggerProactiveChat) => {
                    let b = handler_brain.clone();
                    tokio::spawn(async move {
                        let _ = b.maybe_initiate_proactive_chat(true).await;
                    });
                }
                OrganismEvent::Command(CommandAction::TriggerDreamAnalysis) => {
                    let b = handler_brain.clone();
                    let body_d = handler_body.clone();
                    tokio::spawn(async move {
                        match b.run_rem_dream_study().await {
                            Ok(out) => {
                                let text = if out.tools_upgraded.is_empty() {
                                    out.dream_insight
                                } else {
                                    format!(
                                        "🔧 梦里升级了工具：{}\n\n{}",
                                        out.tools_upgraded.join("；"),
                                        out.dream_insight
                                    )
                                };
                                let _ = body_d
                                    .emit(KernelMessage::AssistantMessage {
                                        text,
                                        mood: "dreaming_rem".to_string(),
                                        somatic_tags: vec!["REM梦境深析".to_string()],
                                        surf_url: None,
                                        tool_trace: vec!["rem_dream_study".to_string()],
                                        image_paths: Vec::new(),
                                    })
                                    .await;
                            }
                            Err(e) => {
                                tracing::warn!(error = %e, "TriggerDreamAnalysis failed");
                            }
                        }
                    });
                }
                OrganismEvent::Command(CommandAction::TriggerSilentSurf { url }) => {
                    handler_brain.maybe_spawn_idle_surfing(url).await;
                }
                OrganismEvent::Command(CommandAction::SetEvolutionMode { autonomous }) => {
                    let mode = if autonomous {
                        pet_spine::EvolutionMode::Autonomous
                    } else {
                        pet_spine::EvolutionMode::Conservative
                    };
                    handler_evolver.lock().await.set_evolution_mode(mode);
                }
                OrganismEvent::Command(CommandAction::ReloadConfig) => {
                    let fresh_cfg = PetConfig::load_or_default(&paths_for_handler.config_file());
                    let r = handler_brain.reload_llm_config(fresh_cfg.llm.clone());
                    handler_brain.set_proactive_chat_enabled(fresh_cfg.organism.proactive_chat_enabled);
                    handler_evolver
                        .lock()
                        .await
                        .set_evolution_mode(fresh_cfg.organism.evolution_mode);
                    let reload_msg = format!(
                        "⚙ 配置已生效：{}（Grok: {} · DeepSeek: {} · Jev: {}）",
                        r.active_provider,
                        if r.grok_ready { "就绪" } else { "未登录" },
                        if r.opencode_go_ready { "就绪" } else { "未填Key" },
                        if r.jev_ready { "就绪" } else { "未填Key" }
                    );
                    let _ = handler_body
                        .emit(KernelMessage::StreamEvent {
                            message_id: Uuid::new_v4().to_string(),
                            kind: "activity".to_string(),
                            delta: reload_msg.clone(),
                            mood: Some("active_happy".to_string()),
                            provider: None,
                        })
                        .await;
                    let _ = handler_body
                        .emit(KernelMessage::AssistantMessage {
                            text: reload_msg,
                            mood: "active_happy".to_string(),
                            somatic_tags: vec!["配置已更新".to_string()],
                            surf_url: None,
                            tool_trace: vec!["config.reload".to_string()],
                            image_paths: Vec::new(),
                        })
                        .await;
                }
                OrganismEvent::Command(CommandAction::SwitchLlmProvider {
                    provider,
                    model,
                    reasoning_effort,
                }) => {
                    let r = handler_brain.switch_llm_provider(&provider, model, reasoning_effort);
                    let status_text = format!(
                        "🧠 已切换大脑为：{}（Grok: {} · DeepSeek Flash: {}）",
                        r.active_provider,
                        if r.grok_ready { "就绪" } else { "需登录" },
                        if r.opencode_go_ready { "就绪" } else { "需Key" }
                    );
                    let _ = handler_body
                        .emit(KernelMessage::StreamEvent {
                            message_id: Uuid::new_v4().to_string(),
                            kind: "activity".to_string(),
                            delta: status_text.clone(),
                            mood: Some("active_happy".to_string()),
                            provider: None,
                        })
                        .await;
                    let _ = handler_body
                        .emit(KernelMessage::AssistantMessage {
                            text: status_text,
                            mood: "active_happy".to_string(),
                            somatic_tags: vec!["切换思考引擎".to_string()],
                            surf_url: None,
                            tool_trace: vec![format!("llm.switch:{provider}")],
                            image_paths: Vec::new(),
                        })
                        .await;
                }
                OrganismEvent::Command(CommandAction::TriggerEvolution {
                    target_crate,
                    description,
                }) => {
                    let evo = handler_evolver.clone();
                    let stx = handler_stem_tx.clone();
                    let b = handler_body.clone();
                    tokio::spawn(async move {
                        let res = {
                            let guard = evo.lock().await;
                            guard
                                .run_clinical_surgery(
                                    PainKind::MemoryRecallRanking,
                                    &target_crate,
                                    &description,
                                )
                                .await
                        };
                        match res {
                            Ok(outcome) if outcome.approved_for_hotswap => {
                                if let Some(next_bin) = outcome.next_binary_path {
                                    let _ = stx
                                        .send(KernelToStem::EvolutionReady {
                                            case_id: outcome.case_id,
                                            next_binary_path: next_bin,
                                            target_crate,
                                            trial_report_json: serde_json::to_string(
                                                &outcome.trial_report,
                                            )
                                            .unwrap_or_default(),
                                        })
                                        .await;
                                }
                            }
                            Ok(outcome) => {
                                let _ = b
                                    .emit(KernelMessage::EvolutionStatus {
                                        case_id: outcome.case_id,
                                        stage: "halted".to_string(),
                                        target_crate,
                                        message: outcome.trial_report.summary,
                                    })
                                    .await;
                            }
                            Err(e) => {
                                let _ = b
                                    .emit(KernelMessage::EvolutionStatus {
                                        case_id: "err".to_string(),
                                        stage: "failed".to_string(),
                                        target_crate,
                                        message: format!("进化手术流程异常: {e}"),
                                    })
                                    .await;
                            }
                        }
                    });
                }
                _ => {}
            }
        }
    });

    tracing::info!("Ring 1 pet-kernel attached to pet-stem and online");

    // Main Stem <-> Kernel control loop
    loop {
        match read_frame::<_, StemToKernel>(&mut stem_reader).await? {
            Some(StemToKernel::ForwardShellMessage(env)) => match env.message {
                ShellMessage::Hello { client_name, .. } => {
                    tracing::info!(client = %client_name, "shell client connected");
                    let snap = blackboard.latest();
                    let _ = body
                        .emit(KernelMessage::ModulatorSnapshot { snapshot: snap })
                        .await;
                }
                ShellMessage::OrganismEvent { event } => {
                    bus.publish(event);
                }
                ShellMessage::SignOffDecision {
                    request_id,
                    approved,
                    ..
                } => {
                    if let Some(tx) = pending_signoffs.lock().await.remove(&request_id) {
                        let _ = tx.send(approved);
                    }
                }
                ShellMessage::CuaUserYield { reason } => {
                    tracing::info!(reason = %reason, "human moved physical mouse; yielding CUA");
                    cua_yield_flag.store(true, Ordering::SeqCst);
                }
                ShellMessage::WindowSnapshotReply {
                    request_id,
                    redacted,
                    ..
                } => {
                    tracing::debug!(request_id, redacted, "received L2 ScreenCaptureKit reply");
                }
            },
            Some(StemToKernel::HeartbeatPing { seq }) => {
                let _ = stem_tx
                    .send(KernelToStem::HeartbeatAck {
                        seq,
                        rss_bytes: current_process_rss_bytes(),
                        active_tasks: 1,
                    })
                    .await;
            }
            Some(StemToKernel::PrepareHandoff) => {
                tracing::info!("PrepareHandoff received: draining & exporting live physiological state");
                brain.preempt_background_surfing().await;
                let (endo_core, gland_states) = endocrine.lock().await.export_states();
                let (suspended_surf_url, suspended_surf_notes) = brain.export_surf_stack().await;
                let working_memory_lines = working.lock().await.export_lines();
                let bundle = StateHandoffBundle {
                    schema_version: 1,
                    exported_at_unix: chrono::Utc::now().timestamp().max(0) as u64,
                    endocrine_core: endo_core,
                    gland_states,
                    suspended_surf_url,
                    suspended_surf_notes,
                    pending_prompts: Vec::new(),
                    working_memory_lines,
                };
                let _ = stem_tx.send(KernelToStem::HandoffReady(bundle)).await;
            }
            Some(StemToKernel::RestoreHandoff(bundle)) => {
                tracing::info!("RestoreHandoff received: hydrating physiology & surfing stack");
                let now = chrono::Utc::now().timestamp().max(0) as u64;
                endocrine
                    .lock()
                    .await
                    .import_states(bundle.endocrine_core, &bundle.gland_states);
                brain
                    .restore_surf_stack(bundle.suspended_surf_url, bundle.suspended_surf_notes)
                    .await;
                working
                    .lock()
                    .await
                    .import_lines(&bundle.working_memory_lines, now);
            }
            Some(StemToKernel::Shutdown) | None => {
                tracing::info!("pet-kernel shutting down cleanly");
                limbs.browser.shutdown().await;
                break;
            }
        }
    }

    Ok(())
}

fn resolve_repo_root(cfg: &PetConfig) -> PathBuf {
    if let Ok(env_root) = std::env::var("PET_REPO_ROOT") {
        if !env_root.trim().is_empty() {
            return PathBuf::from(env_root);
        }
    }
    if !cfg.evolver.repo_root.trim().is_empty() {
        return PathBuf::from(&cfg.evolver.repo_root);
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn current_process_rss_bytes() -> u64 {
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        if libc::getrusage(libc::RUSAGE_SELF, &mut usage) == 0 {
            // On macOS ru_maxrss is in bytes
            return usage.ru_maxrss.max(0) as u64;
        }
    }
    0
}
