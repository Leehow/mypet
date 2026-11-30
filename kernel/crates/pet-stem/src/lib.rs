use anyhow::{Context, Result};
use pet_spine::{
    read_frame, write_frame, IpcEnvelope, KernelMessage, KernelToStem, OrganismEvent, PainKind,
    PetConfig, PetPaths, ShellMessage, StateHandoffBundle, StemToKernel,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::{Child, Command};
use tokio::sync::{broadcast, mpsc, Mutex};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(3);
const POST_OP_RSS_LIMIT_BYTES: u64 = 1536 * 1024 * 1024; // 1.5 GiB circuit-breaker

#[derive(Clone, Debug)]
pub struct PostOpObservation {
    pub case_id: String,
    pub target_crate: String,
    pub previous_binary: PathBuf,
    pub started_at: Instant,
    pub window: Duration,
}

struct ActiveKernel {
    _binary_path: PathBuf,
    child: Child,
    tx: mpsc::Sender<StemToKernel>,
    last_heartbeat_ack: Instant,
    last_rss_bytes: u64,
}

pub struct StemConfig {
    pub paths: PetPaths,
    pub initial_kernel_bin: PathBuf,
    pub post_op_window: Duration,
}

impl StemConfig {
    pub fn resolve_default() -> Result<Self> {
        let paths = PetPaths::from_env_or_default();
        paths.ensure_layout()?;
        let pet_cfg = PetConfig::load_or_default(&paths.config_file());

        let initial_kernel_bin = if let Ok(p) = std::env::var("PET_KERNEL_BIN") {
            PathBuf::from(p)
        } else if paths.active_kernel_symlink().exists() {
            std::fs::canonicalize(paths.active_kernel_symlink())
                .unwrap_or_else(|_| paths.active_kernel_symlink())
        } else {
            let exe = std::env::current_exe().context("resolve current pet-stem exe")?;
            exe.parent()
                .unwrap_or_else(|| Path::new("."))
                .join("pet-kernel")
        };

        let post_op_window = Duration::from_secs(pet_cfg.organism.post_op_observation_secs);
        Ok(Self {
            paths,
            initial_kernel_bin,
            post_op_window,
        })
    }
}

/// Ring 0 Immortal Brainstem runtime: holds `stem.sock` permanently across kernel swaps & rollbacks.
pub async fn run_stem(cfg: StemConfig) -> Result<()> {
    cfg.paths.ensure_layout()?;

    let shell_sock = cfg.paths.stem_socket();
    let internal_sock = cfg.paths.stem_internal_socket();
    let _ = std::fs::remove_file(&shell_sock);
    let _ = std::fs::remove_file(&internal_sock);

    let shell_listener = UnixListener::bind(&shell_sock)
        .with_context(|| format!("bind shell UDS {}", shell_sock.display()))?;
    let internal_listener = UnixListener::bind(&internal_sock)
        .with_context(|| format!("bind internal UDS {}", internal_sock.display()))?;

    tracing::info!(
        shell_sock = %shell_sock.display(),
        internal_sock = %internal_sock.display(),
        kernel_bin = %cfg.initial_kernel_bin.display(),
        "Ring 0 pet-stem started"
    );

    // Broadcast channel to all connected shell clients
    let (shell_out_tx, _) = broadcast::channel::<IpcEnvelope<KernelMessage>>(256);
    // Inbound messages from shell clients to supervisor
    let (shell_in_tx, mut shell_in_rx) = mpsc::channel::<IpcEnvelope<ShellMessage>>(256);
    // Inbound messages from active kernel to supervisor
    let (kernel_in_tx, mut kernel_in_rx) = mpsc::channel::<(u64, KernelToStem)>(256);

    // Spawn shell UDS accept loop
    let accept_out_tx = shell_out_tx.clone();
    let accept_in_tx = shell_in_tx.clone();
    tokio::spawn(async move {
        loop {
            match shell_listener.accept().await {
                Ok((stream, _)) => {
                    let out_rx = accept_out_tx.subscribe();
                    let in_tx = accept_in_tx.clone();
                    tokio::spawn(handle_shell_client(stream, in_tx, out_rx));
                }
                Err(e) => {
                    tracing::error!(error = %e, "shell UDS accept error");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    });

    let internal_listener = Arc::new(Mutex::new(internal_listener));
    let mut generation: u64 = 0;
    let mut current_bin = cfg.initial_kernel_bin.clone();
    let mut active_kernel: Option<ActiveKernel> = None;
    let mut observation: Option<PostOpObservation> = None;
    let mut last_handoff: Option<StateHandoffBundle> = load_checkpoint(&cfg.paths);

    // Initial boot of Ring 1 kernel
    match spawn_and_attach_kernel(
        &cfg.paths,
        &current_bin,
        &internal_listener,
        &mut generation,
        kernel_in_tx.clone(),
        last_handoff.clone(),
    )
    .await
    {
        Ok(k) => {
            active_kernel = Some(k);
            broadcast_notice(
                &shell_out_tx,
                "info",
                format!("Ring 0 stem booted kernel gen={generation}"),
            );
        }
        Err(e) => {
            tracing::error!(error = %e, "initial kernel launch failed; waiting for retry");
        }
    }

    let mut heartbeat_tick = tokio::time::interval(HEARTBEAT_INTERVAL);
    let mut hb_seq: u64 = 0;

    loop {
        tokio::select! {
            Some(shell_env) = shell_in_rx.recv() => {
                if let Some(ref k) = active_kernel {
                    let _ = k.tx.send(StemToKernel::ForwardShellMessage(shell_env)).await;
                } else {
                    broadcast_notice(&shell_out_tx, "warn", "Kernel unavailable; reconnecting...".to_string());
                }
            }

            Some((gen_id, kmsg)) = kernel_in_rx.recv() => {
                if gen_id != generation {
                    continue;
                }
                match kmsg {
                    KernelToStem::ForwardToShell(env) => {
                        let _ = shell_out_tx.send(env);
                    }
                    KernelToStem::HeartbeatAck { seq: _, rss_bytes, active_tasks: _ } => {
                        if let Some(ref mut k) = active_kernel {
                            k.last_heartbeat_ack = Instant::now();
                            k.last_rss_bytes = rss_bytes;
                        }
                    }
                    KernelToStem::HandoffReady(bundle) => {
                        save_checkpoint(&cfg.paths, &bundle);
                        last_handoff = Some(bundle);
                    }
                    KernelToStem::EvolutionReady {
                        case_id,
                        next_binary_path,
                        target_crate,
                        trial_report_json: _,
                    } => {
                        tracing::info!(
                            case_id = %case_id,
                            next = %next_binary_path.display(),
                            "initiating blue-green kernel hot-swap"
                        );
                        broadcast_notice(
                            &shell_out_tx,
                            "info",
                            format!("正在执行蓝绿热切脑 ({case_id} · {target_crate})..."),
                        );

                        // Step 1: Request graceful state handoff from old kernel
                        let mut handoff_bundle = last_handoff.clone();
                        if let Some(ref old_k) = active_kernel {
                            let _ = old_k.tx.send(StemToKernel::PrepareHandoff).await;
                            // Wait up to 4 seconds for HandoffReady
                            let deadline = Instant::now() + Duration::from_secs(4);
                            while Instant::now() < deadline {
                                match tokio::time::timeout(Duration::from_millis(250), kernel_in_rx.recv()).await {
                                    Ok(Some((g, KernelToStem::HandoffReady(b)))) if g == generation => {
                                        save_checkpoint(&cfg.paths, &b);
                                        handoff_bundle = Some(b);
                                        break;
                                    }
                                    Ok(Some((g, KernelToStem::ForwardToShell(env)))) if g == generation => {
                                        let _ = shell_out_tx.send(env);
                                    }
                                    _ => {}
                                }
                            }
                        }

                        let prev_bin = current_bin.clone();
                        update_symlink(&cfg.paths.rollback_kernel_symlink(), &prev_bin);
                        update_symlink(&cfg.paths.active_kernel_symlink(), &next_binary_path);

                        // Step 2: Spawn new kernel and inject handoff state
                        match spawn_and_attach_kernel(
                            &cfg.paths,
                            &next_binary_path,
                            &internal_listener,
                            &mut generation,
                            kernel_in_tx.clone(),
                            handoff_bundle.clone(),
                        ).await {
                            Ok(new_k) => {
                                // Step 3: Shut down old kernel gracefully
                                if let Some(mut old_k) = active_kernel.take() {
                                    let _ = old_k.tx.send(StemToKernel::Shutdown).await;
                                    let _ = tokio::time::timeout(Duration::from_secs(2), old_k.child.wait()).await;
                                    let _ = old_k.child.kill().await;
                                }
                                current_bin = next_binary_path;
                                active_kernel = Some(new_k);
                                last_handoff = handoff_bundle;
                                observation = Some(PostOpObservation {
                                    case_id: case_id.clone(),
                                    target_crate: target_crate.clone(),
                                    previous_binary: prev_bin,
                                    started_at: Instant::now(),
                                    window: cfg.post_op_window,
                                });
                                broadcast_notice(
                                    &shell_out_tx,
                                    "info",
                                    format!(
                                        "热切脑完成！进入 {} 秒术后排异临床观察期 ({case_id})",
                                        cfg.post_op_window.as_secs()
                                    ),
                                );
                            }
                            Err(e) => {
                                tracing::error!(error = %e, "hot-swap failed to spawn new kernel; staying on previous binary");
                                update_symlink(&cfg.paths.active_kernel_symlink(), &prev_bin);
                                broadcast_notice(
                                    &shell_out_tx,
                                    "error",
                                    format!("新内核启动失败，已保留原内核运行: {e}"),
                                );
                            }
                        }
                    }
                }
            }

            _ = heartbeat_tick.tick() => {
                hb_seq = hb_seq.wrapping_add(1);
                let mut needs_recovery: Option<String> = None;

                if let Some(ref mut k) = active_kernel {
                    // Check if child exited
                    if let Ok(Some(status)) = k.child.try_wait() {
                        needs_recovery = Some(format!("kernel exited unexpectedly: {status}"));
                    } else if k.last_heartbeat_ack.elapsed() > HEARTBEAT_TIMEOUT {
                        needs_recovery = Some(format!(
                            "kernel heartbeat timeout ({}ms > 3000ms)",
                            k.last_heartbeat_ack.elapsed().as_millis()
                        ));
                    } else if observation.is_some() && k.last_rss_bytes > POST_OP_RSS_LIMIT_BYTES {
                        needs_recovery = Some(format!(
                            "post-op memory spike detected ({} MiB)",
                            k.last_rss_bytes / (1024 * 1024)
                        ));
                    } else {
                        let _ = k.tx.try_send(StemToKernel::HeartbeatPing { seq: hb_seq });
                    }
                } else {
                    needs_recovery = Some("no active kernel process".to_string());
                }

                // Clear observation window if elapsed cleanly
                if let Some(ref obs) = observation {
                    if needs_recovery.is_none() && obs.started_at.elapsed() >= obs.window {
                        let finished_id = obs.case_id.clone();
                        tracing::info!(case_id = %finished_id, "post-op observation window passed cleanly");
                        broadcast_notice(
                            &shell_out_tx,
                            "info",
                            format!("术后排异观察期通过 ({finished_id})，新基因已稳态合入"),
                        );
                        observation = None;
                    }
                }

                // Trigger 1-second rollback / restart circuit-breaker if unhealthy
                if let Some(reason) = needs_recovery {
                    tracing::error!(reason = %reason, "Ring 0 circuit-breaker triggered");
                    if let Some(mut faulty) = active_kernel.take() {
                        let _ = faulty.child.kill().await;
                    }

                    let rollback_notice = if let Some(obs) = observation.take() {
                        current_bin = obs.previous_binary.clone();
                        update_symlink(&cfg.paths.active_kernel_symlink(), &current_bin);
                        Some((obs.case_id, obs.target_crate, reason.clone()))
                    } else {
                        None
                    };

                    match spawn_and_attach_kernel(
                        &cfg.paths,
                        &current_bin,
                        &internal_listener,
                        &mut generation,
                        kernel_in_tx.clone(),
                        last_handoff.clone(),
                    ).await {
                        Ok(recovered) => {
                            if let Some((case_id, target_crate, err_reason)) = rollback_notice {
                                broadcast_notice(
                                    &shell_out_tx,
                                    "error",
                                    format!("术后排异熔断！1 秒内已回滚至稳定内核 ({case_id}): {err_reason}"),
                                );
                                // Inject failure case pain signal back to recovered kernel
                                let pain_env = IpcEnvelope::new(ShellMessage::OrganismEvent {
                                    event: OrganismEvent::PainSignal {
                                        kind: PainKind::PostOpRejection,
                                        target_crate,
                                        context_dump: format!("case_id={case_id}; reason={err_reason}"),
                                    },
                                });
                                let _ = recovered.tx.send(StemToKernel::ForwardShellMessage(pain_env)).await;
                            } else {
                                broadcast_notice(
                                    &shell_out_tx,
                                    "warn",
                                    format!("内核异常退出，脑干已瞬时重启恢复 ({reason})"),
                                );
                            }
                            active_kernel = Some(recovered);
                        }
                        Err(e) => {
                            tracing::error!(error = %e, "recovery spawn failed; will retry on next tick");
                        }
                    }
                }
            }

            _ = tokio::signal::ctrl_c() => {
                tracing::info!("pet-stem received Ctrl-C, shutting down");
                if let Some(mut k) = active_kernel.take() {
                    let _ = k.tx.send(StemToKernel::Shutdown).await;
                    let _ = tokio::time::timeout(Duration::from_secs(2), k.child.wait()).await;
                    let _ = k.child.kill().await;
                }
                let _ = std::fs::remove_file(&shell_sock);
                let _ = std::fs::remove_file(&internal_sock);
                break;
            }
        }
    }

    Ok(())
}

async fn spawn_and_attach_kernel(
    paths: &PetPaths,
    binary: &Path,
    internal_listener: &Arc<Mutex<UnixListener>>,
    generation: &mut u64,
    kernel_in_tx: mpsc::Sender<(u64, KernelToStem)>,
    handoff: Option<StateHandoffBundle>,
) -> Result<ActiveKernel> {
    *generation += 1;
    let gen_id = *generation;

    let mut cmd = Command::new(binary);
    cmd.env("PET_HOME", &paths.root)
        .env("PET_INTERNAL_SOCKET", paths.stem_internal_socket())
        .env("PET_KERNEL_GENERATION", gen_id.to_string());

    let mut child = cmd
        .spawn()
        .with_context(|| format!("spawn pet-kernel binary {}", binary.display()))?;

    // Wait up to 6s for the spawned kernel to connect back to stem-internal.sock
    let listener = internal_listener.lock().await;
    let accept_res = tokio::time::timeout(Duration::from_secs(6), listener.accept()).await;
    drop(listener);

    let (stream, _) = match accept_res {
        Ok(Ok(pair)) => pair,
        Ok(Err(e)) => {
            let _ = child.kill().await;
            return Err(e).context("accept internal kernel socket");
        }
        Err(_) => {
            let _ = child.kill().await;
            anyhow::bail!("timed out waiting for pet-kernel to attach to stem-internal.sock");
        }
    };

    let (mut reader, mut writer) = stream.into_split();
    let (tx, mut rx) = mpsc::channel::<StemToKernel>(256);

    if let Some(bundle) = handoff {
        let _ = tx.send(StemToKernel::RestoreHandoff(bundle)).await;
    }

    tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            if write_frame(&mut writer, &msg).await.is_err() {
                break;
            }
        }
    });

    tokio::spawn(async move {
        loop {
            match read_frame::<_, KernelToStem>(&mut reader).await {
                Ok(Some(msg)) => {
                    if kernel_in_tx.send((gen_id, msg)).await.is_err() {
                        break;
                    }
                }
                Ok(None) | Err(_) => break,
            }
        }
    });

    Ok(ActiveKernel {
        _binary_path: binary.to_path_buf(),
        child,
        tx,
        last_heartbeat_ack: Instant::now(),
        last_rss_bytes: 0,
    })
}

async fn handle_shell_client(
    stream: UnixStream,
    shell_in_tx: mpsc::Sender<IpcEnvelope<ShellMessage>>,
    mut shell_out_rx: broadcast::Receiver<IpcEnvelope<KernelMessage>>,
) {
    let (mut reader, mut writer) = stream.into_split();

    let write_task = tokio::spawn(async move {
        loop {
            match shell_out_rx.recv().await {
                Ok(env) => {
                    if write_frame(&mut writer, &env).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });

    loop {
        match read_frame::<_, IpcEnvelope<ShellMessage>>(&mut reader).await {
            Ok(Some(env)) => {
                if shell_in_tx.send(env).await.is_err() {
                    break;
                }
            }
            Ok(None) | Err(_) => break,
        }
    }

    write_task.abort();
}

fn broadcast_notice(tx: &broadcast::Sender<IpcEnvelope<KernelMessage>>, level: &str, message: String) {
    let _ = tx.send(IpcEnvelope::new(KernelMessage::StemNotice {
        level: level.to_string(),
        message,
    }));
}

fn update_symlink(link_path: &Path, target: &Path) {
    let _ = std::fs::remove_file(link_path);
    #[cfg(unix)]
    {
        let _ = std::os::unix::fs::symlink(target, link_path);
    }
}

fn save_checkpoint(paths: &PetPaths, bundle: &StateHandoffBundle) {
    if let Ok(json) = serde_json::to_string_pretty(bundle) {
        let _ = std::fs::write(paths.handoff_checkpoint_file(), json);
    }
}

fn load_checkpoint(paths: &PetPaths) -> Option<StateHandoffBundle> {
    let raw = std::fs::read_to_string(paths.handoff_checkpoint_file()).ok()?;
    serde_json::from_str(&raw).ok()
}
