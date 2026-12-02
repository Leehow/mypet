mod persistence;
mod remote;
mod shop_wallet;
mod sleep_history;

use anyhow::{Context, Result};
use async_trait::async_trait;
use pet_brain::BrainEngine;
use pet_endocrine::{BioGenome, EndocrineEngine};
use pet_evolver::EvolutionEngine;
use pet_limbs::LimbSystem;
use pet_memory::{MemoryStore, WorkingMemory};
use pet_spine::{
    find_shop_item, read_frame, write_frame, BloodBlackboard, BodyBridge, CommandAction,
    IpcEnvelope, KernelMessage, KernelToStem, LifecyclePhase, NeuralBus, OrganismEvent, PainKind,
    PetConfig, PetPaths, ShellMessage, StateHandoffBundle, StemToKernel,
};
use remote::{PendingSignOffCard, RemoteBridge, RemoteContext};
use shop_wallet::{AutonomousShopAction, ShopWallet};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::net::UnixStream;
use tokio::sync::{broadcast, mpsc, oneshot, Mutex};
use uuid::Uuid;

/// Real BodyBridge forwarding KernelMessage frames through Ring 0 `pet-stem` to `macos-shell`
/// and mirroring them on a broadcast channel for the DeepWood remote bridge.
struct StemBodyBridge {
    stem_tx: mpsc::Sender<KernelToStem>,
    kernel_events_tx: broadcast::Sender<KernelMessage>,
    pending_signoffs: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    pending_signoff_cards: Arc<Mutex<HashMap<String, PendingSignOffCard>>>,
}

#[async_trait]
impl BodyBridge for StemBodyBridge {
    async fn emit(&self, msg: KernelMessage) -> Result<()> {
        let _ = self.kernel_events_tx.send(msg.clone());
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
        self.pending_signoff_cards.lock().await.insert(
            request_id.clone(),
            PendingSignOffCard {
                request_id: request_id.clone(),
                kind: kind.to_string(),
                title: title.to_string(),
                summary: summary.to_string(),
                diff_preview: diff_preview.clone(),
                risk_level: risk_level.to_string(),
                created_at_unix: chrono::Utc::now().timestamp().max(0) as u64,
            },
        );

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
            Ok(Ok(approved)) => {
                self.pending_signoff_cards.lock().await.remove(&request_id);
                Ok(approved)
            }
            _ => {
                self.pending_signoffs.lock().await.remove(&request_id);
                self.pending_signoff_cards.lock().await.remove(&request_id);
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
    // Editable curiosity sources (hot-reloaded); writes the default file on first run.
    pet_brain::interest_catalog::init(&paths);
    pet_brain::knowledge_recall::init(&paths);
    pet_brain::workstreams::init(&paths);
    pet_brain::surf_digest::init(&paths);
    pet_brain::paperca::init(&paths);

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
    let (kernel_events_tx, _) = broadcast::channel::<KernelMessage>(256);
    let pending_signoffs: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let pending_signoff_cards: Arc<Mutex<HashMap<String, PendingSignOffCard>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let body: Arc<dyn BodyBridge> = Arc::new(StemBodyBridge {
        stem_tx: stem_tx.clone(),
        kernel_events_tx: kernel_events_tx.clone(),
        pending_signoffs: pending_signoffs.clone(),
        pending_signoff_cards: pending_signoff_cards.clone(),
    });

    let bus = NeuralBus::new(256);
    let memory = MemoryStore::open(&paths.memory_db())?;
    pet_brain::paperca::spawn_periodic_import(memory.clone());
    let working = Arc::new(Mutex::new(WorkingMemory::default()));
    let wallet = Arc::new(Mutex::new(ShopWallet::load_or_default(
        paths.live_dir().join("wallet_shop.json"),
    )));
    let sleep_history = Arc::new(Mutex::new(sleep_history::SleepHistoryLog::load_or_default(
        paths.live_dir().join("sleep_history.json"),
    )));
    let endocrine = Arc::new(Mutex::new(EndocrineEngine::from_config(&config)));

    // 1. Load or generate persistent unique `BioGenome` (individual biological traits!)
    let bio_genome: BioGenome = match memory.get_self_state_json("bio_genome_v1").ok().flatten() {
        Some((raw, _)) => serde_json::from_str(&raw).unwrap_or_else(|_| BioGenome::default()),
        None => {
            let seed = format!(
                "{}-{}",
                config.organism.name,
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or(1)
            );
            let generated = BioGenome::generate_unique(&seed);
            if let Ok(json) = serde_json::to_string_pretty(&generated) {
                let _ = memory.set_self_state_json("bio_genome_v1", &json);
            }
            generated
        }
    };

    // 2. Restore latest physiological checkpoint & run offline elapsed-time biological catch-up!
    let mut restored_surf: Option<(Option<String>, Vec<String>)> = None;
    let boot_now = chrono::Utc::now().timestamp().max(0) as u64;
    {
        let mut endo = endocrine.lock().await;
        endo.apply_genome(bio_genome.clone());
        if let Ok(trust) = memory.relationship_trust_score() {
            endo.set_relationship_trust(trust);
        }
        if let Some(mut ckpt) = persistence::load_latest_life_checkpoint(&memory, &paths) {
            if let Some(note) = persistence::apply_offline_biological_catchup(&mut ckpt, boot_now) {
                tracing::info!(note = %note, "Restored continuous digital-life state with offline biological catch-up");
            }
            endo.import_states(ckpt.endocrine_core, &ckpt.gland_states);
            // Re-ensure unique genome persists on top of older checkpoints
            endo.apply_genome(bio_genome);
            restored_surf = Some((ckpt.suspended_surf_url, ckpt.suspended_surf_notes));
            working
                .lock()
                .await
                .import_lines(&ckpt.working_memory_lines, boot_now);
        }
        // One-time backfill of SQLite `dialog_turns` from SwiftUI chat-history.json if empty,
        // and warm WorkingMemory's dialog lane so continuity survives upgrades & restarts!
        let seeded_turns = persistence::seed_dialog_turns_from_chat_history(&memory, &paths, 40);
        if seeded_turns > 0 {
            tracing::info!(
                seeded_turns,
                "Backfilled persistent dialog_turns from chat-history.json"
            );
        }
        if let Ok(recent_turns) = memory.recent_dialog_turns(16) {
            if !recent_turns.is_empty() {
                let mut wm = working.lock().await;
                if wm.recent_dialog(1).is_empty() {
                    for turn in recent_turns {
                        wm.push_with_ts(
                            turn.role,
                            turn.content,
                            turn.created_at.max(0) as u64,
                            boot_now,
                        );
                    }
                }
            }
        }
        // Restore permanent wishlist keepsake perks into endocrine plugins on boot
        let owned = wallet.lock().await.state.owned_keepsakes.clone();
        if !owned.is_empty() {
            let boot_events: Vec<OrganismEvent> = owned
                .into_iter()
                .map(|item_id| OrganismEvent::KeepsakeUnlocked { item_id })
                .collect();
            endo.tick(0.0, boot_now, &boot_events);
        } else {
            endo.tick(0.0, boot_now, &[]);
        }
    }
    let mut initial_snap = endocrine.lock().await.latest_snapshot();
    wallet.lock().await.apply_to_snapshot(&mut initial_snap);
    let blackboard = BloodBlackboard::new(initial_snap);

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
    if let Some((surf_url, surf_notes)) = restored_surf {
        brain.restore_surf_stack(surf_url, surf_notes).await;
    }

    // Pre-warm TypeSafe Jev System-1 TLS socket in background if JEV_API_KEY is configured
    let warm_brain = brain.clone();
    tokio::spawn(async move {
        warm_brain.warm_jev().await;
    });

    // DeepWood Host API v2 Remote Bridge (`remote.deepwood.cn`)
    let remote = RemoteBridge::new(RemoteContext {
        paths: paths.clone(),
        config: Arc::new(StdMutex::new(config.remote.clone())),
        blackboard: blackboard.clone(),
        bus: bus.clone(),
        memory: memory.clone(),
        brain: brain.clone(),
        body: body.clone(),
        kernel_events_tx: kernel_events_tx.clone(),
        pending_signoffs: pending_signoffs.clone(),
        pending_signoff_cards: pending_signoff_cards.clone(),
    });
    remote.resume_if_enabled().await;

    let evolver = Arc::new(Mutex::new(EvolutionEngine::new(
        paths.clone(),
        memory.clone(),
        body.clone(),
        repo_root,
        config.evolver.surgeon.clone(),
        config.organism.evolution_mode,
    )));
    let evolver_busy = Arc::new(AtomicBool::new(false));
    let rem_dream_in_flight = Arc::new(AtomicBool::new(false));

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
    let tick_wallet = wallet.clone();
    let tick_sleep_history = sleep_history.clone();
    let tick_bus = bus.clone();
    let tick_blackboard = blackboard.clone();
    let tick_body = body.clone();
    let tick_memory = memory.clone();
    let tick_brain = brain.clone();
    let tick_limbs = limbs.clone();
    let tick_buf = endocrine_event_buf.clone();
    let tick_evolver_busy = evolver_busy.clone();
    let tick_rem_in_flight = rem_dream_in_flight.clone();
    let tick_working = working.clone();
    let tick_paths = paths.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
        let mut prev_phase = LifecyclePhase::ActiveWork;
        let mut prev_sleep_stage = "Wake".to_string();
        let mut tick_counter: u64 = 0;
        loop {
            interval.tick().await;
            tick_counter = tick_counter.wrapping_add(1);
            let now = chrono::Utc::now().timestamp().max(0) as u64;
            let mut batch = std::mem::take(&mut *tick_buf.lock().await);
            let (mut wl_load, mut wl_tasks, mut wl_label) = tick_brain.sample_agent_workload();
            if tick_evolver_busy.load(Ordering::Relaxed) {
                wl_load = (wl_load + 0.88).clamp(0.0, 1.0);
                wl_tasks = wl_tasks.saturating_add(1);
                wl_label = if wl_tasks > 1 {
                    format!("进化沙盒临床手术 (+{}并行)", wl_tasks - 1)
                } else {
                    "进化沙盒临床手术".to_string()
                };
            }
            batch.push(OrganismEvent::AgentWorkloadSample {
                load: wl_load,
                active_tasks: wl_tasks,
                label: wl_label,
            });
            let mut snap = tick_endocrine.lock().await.tick(1.0, now, &batch);
            snap.current_activity = tick_brain.current_activity();
            let shop_action = {
                let w = tick_wallet.lock().await;
                w.apply_to_snapshot(&mut snap);
                // Co-watching a video: defer autonomous shopping / coin-begging speeches.
                if tick_brain.is_co_watching_video() {
                    AutonomousShopAction::None
                } else {
                    w.decide_tick_action(&snap, now)
                }
            };
            tick_sleep_history.lock().await.record_if_due(now, &snap);
            tick_blackboard.publish(snap.clone());
            let _ = tick_body
                .emit(KernelMessage::ModulatorSnapshot {
                    snapshot: snap.clone(),
                })
                .await;

            // Autonomous Shell Coin Shopper & Hungry Coin-Asking (`1A` + `2A` + `3要`):
            // Respects sleep stages (never buys/begs while N1/N2/N3/REM asleep!).
            match shop_action {
                AutonomousShopAction::AutoBuy { item, reason } => {
                    let buy_res = {
                        let mut w = tick_wallet.lock().await;
                        w.purchase(item.id, true, reason.clone(), now)
                            .map(|(r, s)| (r, s, w.state.shell_coins))
                    };
                    if let Ok((receipt, spec, remaining)) = buy_res {
                        if spec.is_keepsake {
                            tick_bus.publish(OrganismEvent::KeepsakeUnlocked {
                                item_id: spec.id.to_string(),
                            });
                        } else {
                            tick_bus.publish(OrganismEvent::ConsumableFed {
                                item_id: spec.id.to_string(),
                            });
                        }
                        let _ = tick_memory.upsert_semantic_fact(
                            "self",
                            "自主消费记录",
                            &format!(
                                "我用自己攒的 {} 枚贝壳币买了 {} {}（原因：{}，余额 {} 🐚）",
                                receipt.price_paid, spec.emoji, spec.name, reason, remaining
                            ),
                            0.85,
                            Some("self_shop"),
                        );
                        // Generate a spontaneous, hormone- & personality-colored remark off-tick so
                        // DaFeiYu never repeats robotic shop templates and never blocks the 1Hz loop!
                        let b_shop = tick_brain.clone();
                        let w_shop = tick_working.clone();
                        let m_shop = tick_memory.clone();
                        let body_shop = tick_body.clone();
                        let snap_shop = snap.clone();
                        let price_paid = receipt.price_paid as u64;
                        let rem_coins = remaining as u64;
                        tokio::spawn(async move {
                            let msg = b_shop
                                .compose_shop_speech(
                                    false,
                                    spec.is_keepsake,
                                    spec.emoji,
                                    spec.name,
                                    price_paid,
                                    rem_coins,
                                    &reason,
                                    &snap_shop,
                                )
                                .await;
                            b_shop.set_activity(msg.clone());
                            w_shop.lock().await.push("assistant", msg.clone(), now);
                            let _ = m_shop.record_dialog_turn("assistant", &msg, now);
                            let mid = Uuid::new_v4().to_string();
                            let _ = body_shop
                                .emit(KernelMessage::StreamEvent {
                                    message_id: mid.clone(),
                                    kind: "text_delta".to_string(),
                                    delta: msg.clone(),
                                    mood: Some(spec.expression_id.to_string()),
                                    provider: Some("proactive".to_string()),
                                })
                                .await;
                            let _ = body_shop
                                .emit(KernelMessage::StreamEvent {
                                    message_id: mid,
                                    kind: "done".to_string(),
                                    delta: String::new(),
                                    mood: Some(spec.expression_id.to_string()),
                                    provider: Some("proactive".to_string()),
                                })
                                .await;
                            let _ = body_shop
                                .emit(KernelMessage::AssistantMessage {
                                    text: msg,
                                    mood: spec.expression_id.to_string(),
                                    somatic_tags: vec!["自主逛小卖部".to_string()],
                                    surf_url: None,
                                    tool_trace: vec![format!("shop.auto_buy:{}", spec.id)],
                                    image_paths: Vec::new(),
                                })
                                .await;
                        });
                    }
                }
                AutonomousShopAction::BegForCoins {
                    target_item,
                    needed_price,
                    reason,
                } => {
                    let coins = {
                        let mut w = tick_wallet.lock().await;
                        w.mark_begged(now);
                        w.state.shell_coins
                    };
                    let b_beg = tick_brain.clone();
                    let w_beg = tick_working.clone();
                    let m_beg = tick_memory.clone();
                    let body_beg = tick_body.clone();
                    let snap_beg = snap.clone();
                    tokio::spawn(async move {
                        let beg_msg = b_beg
                            .compose_shop_speech(
                                true,
                                target_item.is_keepsake,
                                target_item.emoji,
                                target_item.name,
                                needed_price as u64,
                                coins as u64,
                                &reason,
                                &snap_beg,
                            )
                            .await;
                        b_beg.set_activity(beg_msg.clone());
                        w_beg.lock().await.push("assistant", beg_msg.clone(), now);
                        let _ = m_beg.record_dialog_turn("assistant", &beg_msg, now);
                        let mid = Uuid::new_v4().to_string();
                        let _ = body_beg
                            .emit(KernelMessage::StreamEvent {
                                message_id: mid.clone(),
                                kind: "text_delta".to_string(),
                                delta: beg_msg.clone(),
                                mood: Some("food_empty_bowl".to_string()),
                                provider: Some("proactive".to_string()),
                            })
                            .await;
                        let _ = body_beg
                            .emit(KernelMessage::StreamEvent {
                                message_id: mid,
                                kind: "done".to_string(),
                                delta: String::new(),
                                mood: Some("food_empty_bowl".to_string()),
                                provider: Some("proactive".to_string()),
                            })
                            .await;
                        let _ = body_beg
                            .emit(KernelMessage::AssistantMessage {
                                text: beg_msg,
                                mood: "food_empty_bowl".to_string(),
                                somatic_tags: vec!["饿肚子求投币".to_string()],
                                surf_url: None,
                                tool_trace: vec![format!("shop.beg_coins:{}", target_item.id)],
                                image_paths: Vec::new(),
                            })
                            .await;
                    });
                }
                AutonomousShopAction::None => {}
            }

            // Fine-grained sleep-stage milestone whisper inside NREM (N1/N2 -> deep N3 slow-wave sleep!)
            if snap.sleep_stage != prev_sleep_stage {
                if snap.sleep_stage == "N3" && prev_phase == LifecyclePhase::NremConsolidating {
                    let msg = format!(
                        "🌙 沉入 N3 慢波深睡，心跳放缓到 {:.0} bpm（HRV {:.0}ms），全力修复体力与睡眠债…",
                        snap.heart_rate_bpm, snap.hrv_rmssd_ms
                    );
                    tick_brain.set_activity(msg.clone());
                    let _ = tick_body
                        .emit(KernelMessage::StreamEvent {
                            message_id: Uuid::new_v4().to_string(),
                            kind: "activity".to_string(),
                            delta: msg,
                            mood: Some("sleep_curled".to_string()),
                            provider: None,
                        })
                        .await;
                }
                prev_sleep_stage = snap.sleep_stage.clone();
            }

            // Phase entry hooks + Live Activity Bubbles so host always knows what DaFeiYu is doing!
            if snap.lifecycle_phase != prev_phase {
                match snap.lifecycle_phase {
                    LifecyclePhase::NremConsolidating => {
                        tracing::info!("Entered NREM sleep: running episodic consolidation & chronic audit");
                        // Preempt any background daytime surfing so it cannot finish mid-sleep and wake the sprite
                        tick_brain.preempt_background_surfing().await;
                        let scheduled_tag = snap
                            .somatic_tags
                            .iter()
                            .find(|t| t.starts_with("按约定安睡"))
                            .cloned();
                        let dream_focus = snap
                            .somatic_tags
                            .iter()
                            .any(|t| t.contains("多梦模式"));
                        let idle_auto_sleep = snap
                            .somatic_tags
                            .iter()
                            .any(|t| t.contains("主人长时间未操作电脑") || t.contains("安心自睡"));
                        let (msg, prov) = if let Some(tag) = scheduled_tag {
                            let extra = if dream_focus { " · 多梦循环已开启" } else { "" };
                            (
                                format!("💤 已乖乖蜷起来入睡（{tag}{extra}）"),
                                Some("sleep_toast".to_string()),
                            )
                        } else if idle_auto_sleep {
                            (
                                "💤 主人好久没动电脑啦，我也先抱着小鲸鱼乖乖睡一会儿～等你回来再醒哦".to_string(),
                                Some("sleep_toast".to_string()),
                            )
                        } else if snap.sleep_spindle_index >= 0.55 {
                            (
                                "💤 困啦，抱住小鲸鱼进入 N1→N2 睡眠，孕酮纺锤波轻轻帮我整理记忆…".to_string(),
                                None,
                            )
                        } else {
                            (
                                "💤 困啦，抱住小鲸鱼进入 N1→N3 浅深睡周期，把今天的记忆整理进脑海…".to_string(),
                                None,
                            )
                        };
                        tick_brain.set_activity(msg.clone());
                        let _ = tick_body
                            .emit(KernelMessage::StreamEvent {
                                message_id: Uuid::new_v4().to_string(),
                                kind: "activity".to_string(),
                                delta: msg,
                                mood: Some("sleep_pillow".to_string()),
                                provider: prov,
                            })
                            .await;
                        let nrem_brain = tick_brain.clone();
                        tokio::spawn(async move {
                            match nrem_brain.digital_life.run_intelligent_nrem_consolidation().await {
                                Ok(promoted) => tracing::info!(promoted, "Intelligent NREM memory distillation finished"),
                                Err(e) => tracing::warn!(error = %e, "NREM memory distillation error"),
                            }
                        });
                        let _ = tick_brain.nociceptor.audit_chronic_health();
                    }
                    LifecyclePhase::RemDreaming => {
                        tracing::info!("Entered REM dream: upgrading hot sandbox tools & synthesizing host artifacts");
                        tick_brain.preempt_background_surfing().await;
                        let msg = format!(
                            "✨ 进入 REM 深度梦境（认知熵 {:.0}% · 心率阵发起伏）：闭眼做梦升级高频自研工具并做情绪整理…",
                            snap.cognitive_entropy * 100.0
                        );
                        tick_brain.set_activity(msg.clone());
                        let _ = tick_body
                            .emit(KernelMessage::StreamEvent {
                                message_id: Uuid::new_v4().to_string(),
                                kind: "activity".to_string(),
                                delta: msg,
                                mood: Some("sleep_dream_float".to_string()),
                                provider: None,
                            })
                            .await;
                        if !tick_rem_in_flight.swap(true, Ordering::SeqCst) {
                            let dream_b = tick_brain.clone();
                            let dream_flag = tick_rem_in_flight.clone();
                            tokio::spawn(async move {
                                match dream_b.run_rem_dream_study().await {
                                    Ok(out) => tracing::info!(
                                        upgraded = out.tools_upgraded.len(),
                                        synthesized = out.artifacts_synthesized,
                                        "REM dream cycle completed"
                                    ),
                                    Err(e) => tracing::warn!(error = %e, "REM dream cycle failed"),
                                }
                                dream_flag.store(false, Ordering::SeqCst);
                            });
                        }
                    }
                    LifecyclePhase::IdleBored if tick_brain.is_co_watching_video() => {}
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
                        let scheduled_wake = snap.somatic_tags.iter().any(|t| t.contains("按约定准点睡醒"));
                        let host_return_wake = snap.somatic_tags.iter().any(|t| t.contains("主人回到电脑前·自然苏醒"));
                        let msg = if snap.sleep_inertia_secs > 0 {
                            "💢 呜…刚睡着就被叫醒了，有点起床气哦！".to_string()
                        } else if host_return_wake {
                            format!(
                                "☀️ 主人回来啦！你刚才不在电脑前那会儿我也顺便眯了一觉（刚补完 {} 轮睡眠），现在精神满格继续陪你～",
                                snap.sleep_cycles_completed.max(1)
                            )
                        } else if scheduled_wake {
                            format!(
                                "☀️ 主人！按约定准点睡醒来找你啦～刚完成了 {} 轮睡眠梦境循环，快问问我都梦到什么奇奇怪怪的东西啦 🐋",
                                snap.sleep_cycles_completed.max(1)
                            )
                        } else {
                            "☀️ 睡饱醒来啦，精力满格喵！".to_string()
                        };
                        tick_brain.set_activity(msg.clone());
                        if scheduled_wake || host_return_wake {
                            let mid = Uuid::new_v4().to_string();
                            let _ = tick_memory.record_dialog_turn("assistant", &msg, now);
                            let _ = tick_body
                                .emit(KernelMessage::StreamEvent {
                                    message_id: mid.clone(),
                                    kind: "text_delta".to_string(),
                                    delta: msg.clone(),
                                    mood: Some("active_happy".to_string()),
                                    provider: Some("proactive".to_string()),
                                })
                                .await;
                            let _ = tick_body
                                .emit(KernelMessage::StreamEvent {
                                    message_id: mid,
                                    kind: "done".to_string(),
                                    delta: String::new(),
                                    mood: Some("active_happy".to_string()),
                                    provider: Some("proactive".to_string()),
                                })
                                .await;
                            let _ = tick_body
                                .emit(KernelMessage::AssistantMessage {
                                    text: msg,
                                    mood: "active_happy".to_string(),
                                    somatic_tags: vec!["准点睡醒".to_string()],
                                    surf_url: None,
                                    tool_trace: vec!["sleep.scheduled_wake".to_string()],
                                    image_paths: Vec::new(),
                                })
                                .await;
                        } else {
                            let _ = tick_body
                                .emit(KernelMessage::StreamEvent {
                                    message_id: Uuid::new_v4().to_string(),
                                    kind: "activity".to_string(),
                                    delta: msg,
                                    mood: Some(snap.avatar_pose_hint.clone()),
                                    provider: None,
                                })
                                .await;
                        }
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

            // Weighted Epistemic Curiosity & Proactive Companionship:
            // STRICTLY suppressed while asleep (NREM / REM) so daytime paper-reading or foraging
            // can NEVER interrupt sleep or stand DaFeiYu up in wide-eyed daytime poses!
            let is_asleep = matches!(
                snap.lifecycle_phase,
                LifecyclePhase::NremConsolidating | LifecyclePhase::RemDreaming
            );
            if !is_asleep {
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

            // Periodic 8s Agency-Driven Media Co-Presence lifecycle check (autonomous join/exit & sleep/privacy sync)
            if tick_counter % 8 == 0 {
                let mb = tick_brain.clone();
                tokio::spawn(async move {
                    mb.tick_media_agency().await;
                });
            }

            // Periodic 60s continuous-life checkpoint & relationship-trust sync so restarts NEVER lose cycle/sleep/personality!
            if tick_counter % 60 == 0 {
                if let Ok(trust) = tick_memory.relationship_trust_score() {
                    tick_endocrine.lock().await.set_relationship_trust(trust);
                }
                let (endo_core, gland_states) = tick_endocrine.lock().await.export_states();
                let (suspended_surf_url, suspended_surf_notes) = tick_brain.export_surf_stack().await;
                let working_memory_lines = tick_working.lock().await.export_lines();
                let bundle = StateHandoffBundle {
                    schema_version: 1,
                    exported_at_unix: now,
                    endocrine_core: endo_core,
                    gland_states,
                    suspended_surf_url,
                    suspended_surf_notes,
                    pending_prompts: Vec::new(),
                    working_memory_lines,
                };
                if let Err(e) = persistence::save_life_checkpoint(&tick_memory, &tick_paths, &bundle) {
                    tracing::debug!(error = %e, "periodic life checkpoint save failed");
                }
            }
        }
    });

    // Neural Bus Consumer for Brain & Evolver
    let mut bus_rx = bus.subscribe_all();
    let handler_brain = brain.clone();
    let handler_wallet = wallet.clone();
    let handler_bus = bus.clone();
    let handler_memory = memory.clone();
    let handler_working = working.clone();
    let handler_evolver = evolver.clone();
    let handler_evolver_busy = evolver_busy.clone();
    let handler_rem_in_flight = rem_dream_in_flight.clone();
    let handler_stem_tx = stem_tx.clone();
    let handler_body = body.clone();
    let handler_remote = remote.clone();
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
                    bundle_id,
                    title,
                    ocr_diff,
                    idle_secs,
                    privacy_redacted,
                } => {
                    let line = if privacy_redacted {
                        format!("[隐私遮蔽] {app}")
                    } else {
                        format!("[{app}] {title} | {ocr_diff}")
                    };
                    handler_working.lock().await.push("desktop", line, pe.ts_unix);
                    let sb = handler_brain.clone();
                    let ts = pe.ts_unix;
                    tokio::spawn(async move {
                        sb.ingest_desktop_digest_and_maybe_infer(
                            &app,
                            &bundle_id,
                            &title,
                            &ocr_diff,
                            idle_secs,
                            privacy_redacted,
                            ts,
                        )
                        .await;
                    });
                }
                OrganismEvent::AudioListening {
                    playing,
                    source_app,
                    track_title,
                    bpm,
                    energy,
                    bass_energy,
                    mid_energy,
                    treble_energy,
                    vibe_label,
                    is_video_context,
                    lyrics_snippet,
                } => {
                    // Passive ear perception ONLY — NEVER forces dancing or overrides activity!
                    // DaFeiYu enters Music/Video co-presence strictly by her own autonomous agency or host invitation.
                    handler_brain.update_passive_media(
                        playing,
                        &source_app,
                        &track_title,
                        bpm,
                        energy,
                        bass_energy,
                        mid_energy,
                        treble_energy,
                        &vibe_label,
                        is_video_context,
                        &lyrics_snippet,
                        pe.ts_unix,
                    );
                }
                OrganismEvent::ScreenGlance {
                    frame_path,
                    source_app,
                    window_title,
                    change_score,
                    idle_secs,
                } => {
                    let gb = handler_brain.clone();
                    let ts = pe.ts_unix;
                    tokio::spawn(async move {
                        gb.ingest_screen_glance_and_maybe_infer(
                            &frame_path,
                            &source_app,
                            &window_title,
                            change_score,
                            idle_secs,
                            ts,
                        )
                        .await;
                    });
                }
                OrganismEvent::VideoFrameDigest {
                    source_app,
                    window_title,
                    frame_path,
                    transcript_chunk,
                    scene_change_score,
                    audio_spike,
                    is_music_lyrics,
                } => {
                    let vb = handler_brain.clone();
                    let ts = pe.ts_unix;
                    tokio::spawn(async move {
                        vb.ingest_video_frame_digest(
                            &source_app,
                            &window_title,
                            frame_path,
                            &transcript_chunk,
                            scene_change_score,
                            audio_spike,
                            is_music_lyrics,
                            ts,
                        )
                        .await;
                    });
                }
                OrganismEvent::ConsumableFed { item_id } => {
                    handler_brain.record_host_interaction();
                    // Note: shop purchases already emit their rich receipt bubble; only emit a light whisper if triggered externally (e.g. petctl feed)
                    let recently_bought_same = {
                        let w = handler_wallet.lock().await;
                        w.state
                            .recent_purchases
                            .first()
                            .map(|r| {
                                r.item_id == item_id
                                    && pe.ts_unix.saturating_sub(r.ts_unix) <= 4
                            })
                            .unwrap_or(false)
                    };
                    if !recently_bought_same {
                        let (msg, expr) = if let Some(spec) = find_shop_item(&item_id) {
                            (
                                format!("{} 吃/用上了{}，感觉元气恢复了不少喵！", spec.emoji, spec.name),
                                spec.expression_id,
                            )
                        } else {
                            (format!("收到了：{item_id}"), "food_rice_chomp")
                        };
                        let _ = handler_body
                            .emit(KernelMessage::StreamEvent {
                                message_id: Uuid::new_v4().to_string(),
                                kind: "activity".to_string(),
                                delta: msg,
                                mood: Some(expr.to_string()),
                                provider: None,
                            })
                            .await;
                    }
                }
                OrganismEvent::UserTipped {
                    amount,
                    message_id,
                    excerpt,
                } => {
                    handler_brain.record_host_interaction();
                    let res = handler_wallet
                        .lock()
                        .await
                        .apply_tip(amount, &message_id, pe.ts_unix);
                    if res.accepted {
                        let clip: String = excerpt.chars().take(48).collect();
                        if !clip.is_empty() {
                            let _ = handler_memory.upsert_semantic_fact(
                                "host_preference",
                                "主人投币夸奖",
                                &format!("我说「{clip}」时主人给我投了 +{} 枚贝壳币，超开心！", res.amount_added),
                                0.88,
                                Some("host_tip"),
                            );
                        }
                        let msg = format!(
                            "🐚 +{} 贝壳币！多巴胺拉满 ✨（钱包 {} 🐚）",
                            res.amount_added, res.new_balance
                        );
                        handler_brain.set_activity(msg.clone());
                        let _ = handler_body
                            .emit(KernelMessage::StreamEvent {
                                message_id: Uuid::new_v4().to_string(),
                                kind: "activity".to_string(),
                                delta: msg,
                                mood: Some("aff_blush_shy".to_string()),
                                provider: Some("tip_toast".to_string()),
                            })
                            .await;
                    }
                }
                OrganismEvent::Command(CommandAction::BuyShopItem { item_id, autonomous }) => {
                    handler_brain.record_host_interaction();
                    let reason = if autonomous {
                        "自己挑的心仪好物".to_string()
                    } else {
                        "主人帮我在小卖部用零花钱下单".to_string()
                    };
                    let buy_res = {
                        let mut w = handler_wallet.lock().await;
                        w.purchase(&item_id, autonomous, reason, pe.ts_unix)
                            .map(|(r, s)| (r, s, w.state.shell_coins))
                    };
                    match buy_res {
                        Ok((receipt, spec, remaining)) => {
                            if spec.is_keepsake {
                                handler_bus.publish(OrganismEvent::KeepsakeUnlocked {
                                    item_id: spec.id.to_string(),
                                });
                            } else {
                                handler_bus.publish(OrganismEvent::ConsumableFed {
                                    item_id: spec.id.to_string(),
                                });
                            }
                            let msg = if spec.is_keepsake {
                                format!(
                                    "✨ 买下心愿单的 {} **{}** 啦！（花了 {} 🐚，小钱包还剩 {} 🐚）好喜欢这个新宝贝！",
                                    spec.emoji, spec.name, receipt.price_paid, remaining
                                )
                            } else {
                                format!(
                                    "{} 花了自己的 {} 枚贝壳币买下**{}**吃/用掉啦～（小钱包还剩 {} 🐚）",
                                    spec.emoji, receipt.price_paid, spec.name, remaining
                                )
                            };
                            handler_brain.set_activity(msg.clone());
                            handler_working
                                .lock()
                                .await
                                .push("assistant", msg.clone(), pe.ts_unix);
                            let _ = handler_memory.record_dialog_turn("assistant", &msg, pe.ts_unix);
                            let _ = handler_body
                                .emit(KernelMessage::StreamEvent {
                                    message_id: Uuid::new_v4().to_string(),
                                    kind: "activity".to_string(),
                                    delta: msg.clone(),
                                    mood: Some(spec.expression_id.to_string()),
                                    provider: None,
                                })
                                .await;
                            let _ = handler_body
                                .emit(KernelMessage::AssistantMessage {
                                    text: msg,
                                    mood: spec.expression_id.to_string(),
                                    somatic_tags: vec!["小卖部消费".to_string()],
                                    surf_url: None,
                                    tool_trace: vec![format!("shop.buy:{}", spec.id)],
                                    image_paths: Vec::new(),
                                })
                                .await;
                        }
                        Err(err_msg) => {
                            let _ = handler_body
                                .emit(KernelMessage::StreamEvent {
                                    message_id: Uuid::new_v4().to_string(),
                                    kind: "activity".to_string(),
                                    delta: err_msg,
                                    mood: Some("food_empty_bowl".to_string()),
                                    provider: None,
                                })
                                .await;
                        }
                    }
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
                    handler_brain.preempt_background_surfing().await;
                    let msg = "✨ 闭上眼睛沉入 REM 梦境，准备做个甜甜的梦并升级工具…".to_string();
                    handler_brain.set_activity(msg.clone());
                    let _ = handler_body
                        .emit(KernelMessage::StreamEvent {
                            message_id: Uuid::new_v4().to_string(),
                            kind: "activity".to_string(),
                            delta: msg,
                            mood: Some("sleep_dream_float".to_string()),
                            provider: None,
                        })
                        .await;
                    if !handler_rem_in_flight.swap(true, Ordering::SeqCst) {
                        let b = handler_brain.clone();
                        let body_d = handler_body.clone();
                        let mem_d = handler_memory.clone();
                        let wm_d = handler_working.clone();
                        let dream_flag = handler_rem_in_flight.clone();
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
                                    let d_now = chrono::Utc::now().timestamp().max(0) as u64;
                                    wm_d.lock().await.push("assistant", text.clone(), d_now);
                                    let _ = mem_d.record_dialog_turn("assistant", &text, d_now);
                                    let _ = body_d
                                        .emit(KernelMessage::AssistantMessage {
                                            text,
                                            mood: "sleep_dream_float".to_string(),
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
                            dream_flag.store(false, Ordering::SeqCst);
                        });
                    }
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
                    handler_remote.reload_config(fresh_cfg.remote.clone());
                    handler_remote.broadcast_status().await;
                    handler_evolver
                        .lock()
                        .await
                        .set_evolution_mode(fresh_cfg.organism.evolution_mode);
                    let reload_msg = format!(
                        "⚙ 配置已生效：{}（OpenAI兼容: {} · 筛选引擎: {} · 联网: {} · 更多引擎 Grok: {} / DeepSeek: {}）",
                        r.active_provider,
                        if r.openai_compat_ready { "就绪" } else { "未配置" },
                        handler_brain.effective_decision_backend(),
                        r.web_search_mode,
                        if r.grok_ready { "就绪" } else { "未登录" },
                        if r.opencode_go_ready { "就绪" } else { "未填Key" }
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
                        "🧠 已切换大脑为：{}（OpenAI兼容: {} · 筛选: {} · 联网: {} · Grok: {} · DeepSeek: {}）",
                        r.active_provider,
                        if r.openai_compat_ready { "就绪" } else { "未配置" },
                        handler_brain.effective_decision_backend(),
                        r.web_search_mode,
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
                OrganismEvent::Command(CommandAction::SetRemoteControl {
                    enabled,
                    relay_origin,
                }) => {
                    let r = handler_remote.clone();
                    let b = handler_body.clone();
                    tokio::spawn(async move {
                        if let Err(e) = r.switch(enabled, relay_origin).await {
                            let _ = b
                                .emit(KernelMessage::StemNotice {
                                    level: "error".to_string(),
                                    message: format!("切换远程控制失败：{e}"),
                                })
                                .await;
                        }
                    });
                }
                OrganismEvent::Command(CommandAction::RotateRemoteRoom) => {
                    let r = handler_remote.clone();
                    let b = handler_body.clone();
                    tokio::spawn(async move {
                        if let Err(e) = r.rotate_room().await {
                            let _ = b
                                .emit(KernelMessage::StemNotice {
                                    level: "error".to_string(),
                                    message: format!("重置配对链接失败：{e}"),
                                })
                                .await;
                        }
                    });
                }
                OrganismEvent::Command(CommandAction::QueryRemoteStatus) => {
                    let r = handler_remote.clone();
                    tokio::spawn(async move {
                        r.broadcast_status().await;
                    });
                }
                OrganismEvent::Command(CommandAction::SetMediaCompanion {
                    mode,
                    target_app,
                    source_title,
                    invited,
                }) => {
                    let mb = handler_brain.clone();
                    let body = handler_body.clone();
                    let ts = pe.ts_unix;
                    tokio::spawn(async move {
                        let parsed = pet_brain::MediaCompanionMode::parse(&mode);
                        let outcome = mb
                            .set_media_companion_mode(parsed, target_app, source_title, invited, ts)
                            .await;
                        let notice = match outcome.mode {
                            pet_brain::MediaCompanionMode::Music => {
                                "🎧 好耶！戴上耳机，跟你一起听歌踩拍啦~"
                            }
                            pet_brain::MediaCompanionMode::Video => {
                                "🍿 端好小板凳啦！我来跟你一起看视频~"
                            }
                            pet_brain::MediaCompanionMode::Off => {
                                "好的，那我先摘下耳机自己玩一会儿~"
                            }
                        };
                        let mood = match outcome.mode {
                            pet_brain::MediaCompanionMode::Music => "play_headphones",
                            pet_brain::MediaCompanionMode::Video => "aff_peek",
                            pet_brain::MediaCompanionMode::Off => "active_happy",
                        };
                        let _ = body
                            .emit(KernelMessage::StreamEvent {
                                message_id: Uuid::new_v4().to_string(),
                                kind: "activity".to_string(),
                                delta: notice.to_string(),
                                mood: Some(mood.to_string()),
                                provider: Some("media_companion".to_string()),
                            })
                            .await;
                    });
                }
                OrganismEvent::Command(CommandAction::SetPrivacyPause {
                    paused,
                    duration_secs,
                    clear_cache,
                }) => {
                    let pb = handler_brain.clone();
                    let ts = pe.ts_unix;
                    tokio::spawn(async move {
                        pb.set_privacy_pause(paused, duration_secs, clear_cache, ts)
                            .await;
                    });
                }
                OrganismEvent::Command(CommandAction::QuerySituationState) => {
                    let sb = handler_brain.clone();
                    tokio::spawn(async move {
                        sb.broadcast_situation_and_media_status().await;
                    });
                }
                OrganismEvent::Command(CommandAction::TriggerEvolution {
                    target_crate,
                    description,
                }) => {
                    let evo = handler_evolver.clone();
                    let evo_busy = handler_evolver_busy.clone();
                    let stx = handler_stem_tx.clone();
                    let b = handler_body.clone();
                    tokio::spawn(async move {
                        struct BusyGuard(Arc<AtomicBool>);
                        impl Drop for BusyGuard {
                            fn drop(&mut self) {
                                self.0.store(false, Ordering::Relaxed);
                            }
                        }
                        evo_busy.store(true, Ordering::Relaxed);
                        let _busy_guard = BusyGuard(evo_busy);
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
                    remote.broadcast_status().await;
                }
                ShellMessage::OrganismEvent { event } => {
                    bus.publish(event);
                }
                ShellMessage::SignOffDecision {
                    request_id,
                    approved,
                    ..
                } => {
                    pending_signoff_cards.lock().await.remove(&request_id);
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
            Some(StemToKernel::RestoreHandoff(mut bundle)) => {
                tracing::info!("RestoreHandoff received: hydrating physiology & surfing stack");
                let now = chrono::Utc::now().timestamp().max(0) as u64;
                if let Some(note) = persistence::apply_offline_biological_catchup(&mut bundle, now) {
                    tracing::info!(note = %note, "Applied offline biological catch-up on RestoreHandoff");
                }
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
                tracing::info!("pet-kernel shutting down cleanly: saving final life checkpoint");
                let now = chrono::Utc::now().timestamp().max(0) as u64;
                let (endo_core, gland_states) = endocrine.lock().await.export_states();
                let (suspended_surf_url, suspended_surf_notes) = brain.export_surf_stack().await;
                let working_memory_lines = working.lock().await.export_lines();
                let bundle = StateHandoffBundle {
                    schema_version: 1,
                    exported_at_unix: now,
                    endocrine_core: endo_core,
                    gland_states,
                    suspended_surf_url,
                    suspended_surf_notes,
                    pending_prompts: Vec::new(),
                    working_memory_lines,
                };
                let _ = persistence::save_life_checkpoint(&memory, &paths, &bundle);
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
