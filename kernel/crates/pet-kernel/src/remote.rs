//! DeepWood Host API v2 Remote Bridge (`remote.deepwood.cn`).
//!
//! Mirrors ChatCOC's proven outbound WebSocket architecture (`wss://<relay>/relay/host`):
//! - Zero inbound ports required on the Mac; `pet-kernel` dials out to the relay.
//! - Declares `ui: "dafeiyu"` in the `hello` frame so the relay serves
//!   `/opt/pipiui-relay/apps/dafeiyu/` to paired mobile/desktop browsers.
//! - Persists `{enabled, room_id, host_token, pair_secret, relay_origin}` in
//!   `~/.pet/live/remote.json` (mode `0600`). Turning remote OFF rotates the room so
//!   previously shared pairing links immediately stop working.
//! - Streams live `KernelMessage` (chat SSE, mood, sign-off slips, throttled physiology)
//!   to the paired browser while keeping desktop `大肥鱼.app` 100% synchronized.

use futures_util::{SinkExt, StreamExt};
use pet_brain::BrainEngine;
use pet_memory::MemoryStore;
use pet_spine::{
    BloodBlackboard, BodyBridge, CommandAction, KernelMessage, NeuralBus, OrganismEvent, PetPaths,
    RemoteConfig,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc, oneshot, Mutex};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

const PING_EVERY: Duration = Duration::from_secs(20);
const SNAPSHOT_THROTTLE: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingSignOffCard {
    pub request_id: String,
    pub kind: String,
    pub title: String,
    pub summary: String,
    pub diff_preview: Option<String>,
    pub risk_level: String,
    pub created_at_unix: u64,
}

#[derive(Clone, Serialize, Deserialize)]
struct StoredRoom {
    enabled: bool,
    room_id: String,
    host_token: String,
    pair_secret: String,
    relay_origin: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RemoteStatusSnapshot {
    pub enabled: bool,
    /// `off` | `connecting` | `ready` | `paired` | `error`
    pub status: String,
    pub pair_url: Option<String>,
    pub relay: String,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct RemoteContext {
    pub paths: PetPaths,
    pub config: Arc<StdMutex<RemoteConfig>>,
    pub blackboard: BloodBlackboard,
    pub bus: NeuralBus,
    pub memory: MemoryStore,
    pub brain: Arc<BrainEngine>,
    pub body: Arc<dyn BodyBridge>,
    pub kernel_events_tx: broadcast::Sender<KernelMessage>,
    pub pending_signoffs: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    pub pending_signoff_cards: Arc<Mutex<HashMap<String, PendingSignOffCard>>>,
}

pub struct RemoteBridge {
    ctx: RemoteContext,
    state: Arc<StdMutex<RemoteStatusSnapshot>>,
    task: StdMutex<Option<tokio::task::JoinHandle<()>>>,
}

impl RemoteBridge {
    pub fn new(ctx: RemoteContext) -> Arc<Self> {
        let relay = resolved_relay_origin(&ctx.config);
        Arc::new(Self {
            ctx,
            state: Arc::new(StdMutex::new(RemoteStatusSnapshot {
                enabled: false,
                status: "off".to_string(),
                pair_url: None,
                relay,
                error: None,
            })),
            task: StdMutex::new(None),
        })
    }

    pub fn state(&self) -> RemoteStatusSnapshot {
        self.state
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub async fn broadcast_status(&self) {
        let s = self.state();
        let _ = self
            .ctx
            .body
            .emit(KernelMessage::RemoteStatus {
                enabled: s.enabled,
                status: s.status,
                pair_url: s.pair_url,
                relay: s.relay,
                error: s.error,
            })
            .await;
    }

    pub fn reload_config(&self, next: RemoteConfig) {
        if let Ok(mut g) = self.ctx.config.lock() {
            *g = next;
        }
    }

    /// Resume persisted remote connection on kernel boot if previously enabled.
    pub async fn resume_if_enabled(self: &Arc<Self>) {
        let origin = resolved_relay_origin(&self.ctx.config);
        match load_stored(&self.ctx.paths.remote_state_file()) {
            Some(stored) if stored.enabled && stored.relay_origin == origin => {
                self.start_loop(stored);
            }
            _ => {
                self.set_state(|s| {
                    s.enabled = false;
                    s.status = "off".to_string();
                    s.pair_url = None;
                    s.relay = origin;
                    s.error = None;
                });
            }
        }
        self.broadcast_status().await;
    }

    /// Turn DeepWood remote control ON or OFF. Turning OFF rotates the room so old links expire.
    pub async fn switch(
        self: &Arc<Self>,
        enabled: bool,
        override_origin: Option<String>,
    ) -> Result<RemoteStatusSnapshot, String> {
        if let Some(orig) = override_origin
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
        {
            if let Ok(mut cfg) = self.ctx.config.lock() {
                cfg.relay_origin = orig;
            }
        }

        if let Ok(mut slot) = self.task.lock() {
            if let Some(handle) = slot.take() {
                handle.abort();
            }
        }

        let origin = resolved_relay_origin(&self.ctx.config);
        let path = self.ctx.paths.remote_state_file();
        if !enabled {
            let rotated = fresh_room(false, &origin)?;
            save_stored(&path, &rotated)?;
            self.set_state(|s| {
                s.enabled = false;
                s.status = "off".to_string();
                s.pair_url = None;
                s.relay = origin;
                s.error = None;
            });
            self.broadcast_status().await;
            return Ok(self.state());
        }

        let stored = match load_stored(&path) {
            Some(s) if s.relay_origin == origin => StoredRoom {
                enabled: true,
                ..s
            },
            _ => fresh_room(true, &origin)?,
        };
        save_stored(&path, &stored)?;
        self.start_loop(stored);
        self.broadcast_status().await;
        Ok(self.state())
    }

    /// Force-generate a brand new room_id & pair_secret while staying online.
    pub async fn rotate_room(self: &Arc<Self>) -> Result<RemoteStatusSnapshot, String> {
        let was_enabled = self.state().enabled;
        if let Ok(mut slot) = self.task.lock() {
            if let Some(handle) = slot.take() {
                handle.abort();
            }
        }
        let origin = resolved_relay_origin(&self.ctx.config);
        let next = fresh_room(was_enabled, &origin)?;
        save_stored(&self.ctx.paths.remote_state_file(), &next)?;
        if was_enabled {
            self.start_loop(next);
        } else {
            self.set_state(|s| {
                s.enabled = false;
                s.status = "off".to_string();
                s.pair_url = None;
                s.relay = origin;
                s.error = None;
            });
        }
        self.broadcast_status().await;
        Ok(self.state())
    }

    fn set_state(&self, f: impl FnOnce(&mut RemoteStatusSnapshot)) {
        if let Ok(mut g) = self.state.lock() {
            f(&mut g);
        }
    }

    fn start_loop(self: &Arc<Self>, stored: StoredRoom) {
        let pair_url = format!(
            "{}/pair/{}#{}",
            stored.relay_origin, stored.room_id, stored.pair_secret
        );
        self.set_state(|s| {
            s.enabled = true;
            s.status = "connecting".to_string();
            s.pair_url = Some(pair_url);
            s.relay = stored.relay_origin.clone();
            s.error = None;
        });

        let this = Arc::clone(self);
        let handle = tokio::spawn(async move {
            let mut stored = stored;
            let mut attempt: u32 = 0;
            loop {
                let outcome = run_relay_session(&this, &stored).await;
                let mut wait = Duration::from_secs(2u64.pow(attempt.min(5)));
                match outcome {
                    Ok(SessionEnded::Expired) => {
                        let Ok(next) = fresh_room(true, &stored.relay_origin) else {
                            break;
                        };
                        stored = next;
                        let _ = save_stored(&this.ctx.paths.remote_state_file(), &stored);
                        let new_url = format!(
                            "{}/pair/{}#{}",
                            stored.relay_origin, stored.room_id, stored.pair_secret
                        );
                        this.set_state(|s| {
                            s.status = "connecting".to_string();
                            s.pair_url = Some(new_url);
                            s.error = Some(
                                "原来的配对链接到期了（24h），已自动换成新链接，请重新扫码或复制。"
                                    .to_string(),
                            );
                        });
                        this.broadcast_status().await;
                        attempt = 0;
                        wait = Duration::from_secs(1);
                    }
                    Ok(SessionEnded::Closed) => {
                        attempt = 0;
                        this.set_state(|s| {
                            s.status = "connecting".to_string();
                        });
                        this.broadcast_status().await;
                    }
                    Err(e) => {
                        attempt = attempt.saturating_add(1);
                        this.set_state(|s| {
                            s.status = "connecting".to_string();
                            s.error = Some(e);
                        });
                        this.broadcast_status().await;
                    }
                }
                tokio::time::sleep(wait).await;
            }
        });

        if let Ok(mut slot) = self.task.lock() {
            *slot = Some(handle);
        }
    }
}

enum SessionEnded {
    Closed,
    Expired,
}

async fn run_relay_session(
    bridge: &Arc<RemoteBridge>,
    stored: &StoredRoom,
) -> Result<SessionEnded, String> {
    let url = host_ws_url(&stored.relay_origin);
    let (socket, _) = tokio_tungstenite::connect_async(&url)
        .await
        .map_err(|e| format!("连不上中继 ({url})：{e}"))?;
    let (mut sink, mut stream) = socket.split();

    let ui = resolved_ui_name(&bridge.ctx.config);
    let hash_hex = hex::encode(Sha256::digest(stored.pair_secret.as_bytes()));
    let hello = json!({
        "v": 2,
        "type": "hello",
        "roomID": stored.room_id,
        "hostToken": stored.host_token,
        "pairSecretHash": hash_hex,
        "ui": ui,
    });
    sink.send(Message::text(hello.to_string()))
        .await
        .map_err(|e| format!("发送 hello 失败：{e}"))?;

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let mut ping = tokio::time::interval(PING_EVERY);
    let mut kernel_rx = bridge.ctx.kernel_events_tx.subscribe();
    let mut bus_rx = bridge.ctx.bus.subscribe_all();
    let mut browser_attached = false;
    let mut last_snap_sent = Instant::now() - SNAPSHOT_THROTTLE;

    loop {
        tokio::select! {
            _ = ping.tick() => {
                sink.send(Message::text(json!({ "v": 2, "type": "ping" }).to_string()))
                    .await
                    .map_err(|e| format!("心跳发送失败：{e}"))?;
            }
            Some(frame) = out_rx.recv() => {
                sink.send(Message::text(frame))
                    .await
                    .map_err(|e| format!("发送响应帧失败：{e}"))?;
            }
            Ok(kmsg) = kernel_rx.recv() => {
                if !browser_attached {
                    continue;
                }
                if matches!(kmsg, KernelMessage::ModulatorSnapshot { .. }) {
                    if last_snap_sent.elapsed() < SNAPSHOT_THROTTLE {
                        continue;
                    }
                    last_snap_sent = Instant::now();
                }
                let frame = json!({
                    "protocolVersion": 2,
                    "type": "event",
                    "event": {
                        "channel": "pet",
                        "data": kmsg,
                    }
                });
                let _ = out_tx.send(frame.to_string());
            }
            Ok(pe) = bus_rx.recv() => {
                if !browser_attached {
                    continue;
                }
                if let OrganismEvent::UserPrompt { text, .. } = pe.event {
                    let frame = json!({
                        "protocolVersion": 2,
                        "type": "event",
                        "event": {
                            "channel": "pet",
                            "data": {
                                "type": "user_prompt_echo",
                                "text": text,
                                "ts_unix": pe.ts_unix,
                            }
                        }
                    });
                    let _ = out_tx.send(frame.to_string());
                }
            }
            incoming = stream.next() => {
                let text = match incoming {
                    Some(Ok(Message::Text(t))) => t.to_string(),
                    Some(Ok(Message::Close(_))) | None => return Ok(SessionEnded::Closed),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(format!("和中继连接中断：{e}")),
                };
                let Ok(frame) = serde_json::from_str::<J>(&text) else {
                    continue;
                };
                if frame["v"] == 2 {
                    match frame["type"].as_str().unwrap_or_default() {
                        "ready" => {
                            browser_attached = frame["browserAttached"] == true;
                            let next_st = if browser_attached { "paired" } else { "ready" };
                            bridge.set_state(|s| {
                                s.status = next_st.to_string();
                                s.error = None;
                            });
                            bridge.broadcast_status().await;
                        }
                        "paired" => {
                            browser_attached = true;
                            bridge.set_state(|s| {
                                s.status = "paired".to_string();
                                s.error = None;
                            });
                            bridge.broadcast_status().await;
                        }
                        "detached" => {
                            browser_attached = false;
                            bridge.set_state(|s| {
                                s.status = "ready".to_string();
                                s.error = None;
                            });
                            bridge.broadcast_status().await;
                        }
                        "expired" => return Ok(SessionEnded::Expired),
                        "end" => return Ok(SessionEnded::Closed),
                        _ => {}
                    }
                    continue;
                }
                if frame["protocolVersion"] == 2 && frame["type"] == "request" {
                    let Some(id) = frame["id"].as_str().map(str::to_string) else {
                        continue;
                    };
                    let method = frame["method"].as_str().unwrap_or_default().to_string();
                    let params = frame["params"].clone();
                    let bridge_c = Arc::clone(bridge);
                    let out_c = out_tx.clone();
                    tokio::spawn(async move {
                        let result = handle_rpc(&bridge_c, &method, params, &out_c).await;
                        let resp = match result {
                            Ok(val) => json!({
                                "protocolVersion": 2,
                                "type": "response",
                                "id": id,
                                "ok": true,
                                "result": val,
                            }),
                            Err(err) => json!({
                                "protocolVersion": 2,
                                "type": "response",
                                "id": id,
                                "ok": false,
                                "error": err,
                            }),
                        };
                        let _ = out_c.send(resp.to_string());
                    });
                }
            }
        }
    }
}

async fn handle_rpc(
    bridge: &Arc<RemoteBridge>,
    method: &str,
    params: J,
    out_tx: &mpsc::UnboundedSender<String>,
) -> Result<J, String> {
    let ctx = &bridge.ctx;
    match method {
        "ping" => Ok(json!({ "pong": true, "ts_unix": now_unix() })),
        "bootstrap" => {
            let snap = ctx.blackboard.latest();
            let turns = ctx
                .memory
                .recent_dialog_turns(40)
                .unwrap_or_default()
                .into_iter()
                .map(|t| {
                    json!({
                        "role": t.role,
                        "content": t.content,
                        "ts_unix": t.created_at,
                    })
                })
                .collect::<Vec<_>>();
            let signoffs: Vec<PendingSignOffCard> = ctx
                .pending_signoff_cards
                .lock()
                .await
                .values()
                .cloned()
                .collect();
            let llm = ctx.brain.llm_readiness();
            Ok(json!({
                "snapshot": snap,
                "chat_history": turns,
                "pending_signoffs": signoffs,
                "llm": {
                    "active_provider": llm.active_provider,
                    "grok_ready": llm.grok_ready,
                    "opencode_go_ready": llm.opencode_go_ready,
                    "openai_compat_ready": llm.openai_compat_ready,
                    "jev_ready": llm.jev_ready,
                },
                "activity": ctx.brain.current_activity_text(),
                "remote": bridge.state(),
            }))
        }
        "status" => Ok(json!({
            "snapshot": ctx.blackboard.latest(),
            "activity": ctx.brain.current_activity_text(),
            "remote": bridge.state(),
        })),
        "chat" => {
            let text = params
                .get("text")
                .and_then(J::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "消息内容不能为空".to_string())?
                .to_string();
            ctx.bus.publish(OrganismEvent::UserPrompt {
                text,
                attached_ticket: None,
                image_paths: Vec::new(),
                image_ocr_text: None,
            });
            Ok(json!({ "accepted": true, "ts_unix": now_unix() }))
        }
        "pet" => {
            let intensity = params
                .get("intensity")
                .and_then(J::as_f64)
                .unwrap_or(0.9) as f32;
            ctx.bus.publish(OrganismEvent::UserPetted { intensity });
            Ok(json!({ "ok": true }))
        }
        "feed" => {
            let item_id = params
                .get("item_id")
                .and_then(J::as_str)
                .unwrap_or("rice_bowl")
                .to_string();
            ctx.bus.publish(OrganismEvent::ConsumableFed { item_id });
            Ok(json!({ "ok": true }))
        }
        "tip" => {
            let amount = params
                .get("amount")
                .and_then(J::as_u64)
                .unwrap_or(10)
                .min(100) as u32;
            let message_id = params
                .get("message_id")
                .and_then(J::as_str)
                .unwrap_or("")
                .to_string();
            let excerpt = params
                .get("excerpt")
                .and_then(J::as_str)
                .unwrap_or("")
                .to_string();
            ctx.bus.publish(OrganismEvent::UserTipped {
                amount,
                message_id,
                excerpt,
            });
            Ok(json!({ "ok": true }))
        }
        "command" => {
            let action = params
                .get("action")
                .and_then(J::as_str)
                .unwrap_or("");
            let cmd = match action {
                "sleep" => CommandAction::TriggerSleep,
                "wake" => CommandAction::TriggerWake,
                "dream" => CommandAction::TriggerDreamAnalysis,
                "query_status" => CommandAction::QueryCurrentStatus,
                "proactive_chat" => CommandAction::TriggerProactiveChat,
                "surf" => CommandAction::TriggerSilentSurf {
                    url: params
                        .get("url")
                        .and_then(J::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                },
                "switch_model" => CommandAction::SwitchLlmProvider {
                    provider: params
                        .get("provider")
                        .and_then(J::as_str)
                        .unwrap_or("auto")
                        .to_string(),
                    model: params
                        .get("model")
                        .and_then(J::as_str)
                        .map(str::to_string),
                    reasoning_effort: params
                        .get("reasoning_effort")
                        .and_then(J::as_str)
                        .map(str::to_string),
                },
                _ => return Err(format!("不支持的动作：{action}")),
            };
            ctx.bus.publish(OrganismEvent::Command(cmd));
            Ok(json!({ "ok": true }))
        }
        "signoff" => {
            let request_id = params
                .get("request_id")
                .and_then(J::as_str)
                .ok_or_else(|| "缺少 request_id".to_string())?
                .to_string();
            let approved = params
                .get("approved")
                .and_then(J::as_bool)
                .unwrap_or(false);
            ctx.pending_signoff_cards.lock().await.remove(&request_id);
            let resolved = if let Some(tx) = ctx.pending_signoffs.lock().await.remove(&request_id) {
                let _ = tx.send(approved);
                true
            } else {
                false
            };
            let _ = out_tx.send(
                json!({
                    "protocolVersion": 2,
                    "type": "event",
                    "event": {
                        "channel": "pet",
                        "data": {
                            "type": "signoff_resolved",
                            "request_id": request_id,
                            "approved": approved,
                        }
                    }
                })
                .to_string(),
            );
            Ok(json!({ "resolved": resolved, "approved": approved }))
        }
        _ => Err(format!("远程暂不支持方法：{method}")),
    }
}

fn resolved_relay_origin(cfg: &Arc<StdMutex<RemoteConfig>>) -> String {
    if let Ok(env_v) = std::env::var("PET_RELAY_ORIGIN") {
        let t = env_v.trim().trim_end_matches('/');
        if !t.is_empty() {
            return t.to_string();
        }
    }
    cfg.lock()
        .ok()
        .map(|c| c.relay_origin.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "https://remote.deepwood.cn".to_string())
}

fn resolved_ui_name(cfg: &Arc<StdMutex<RemoteConfig>>) -> String {
    if let Ok(env_v) = std::env::var("PET_REMOTE_UI") {
        let t = env_v.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    cfg.lock()
        .ok()
        .map(|c| c.ui_name.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "dafeiyu".to_string())
}

fn host_ws_url(origin: &str) -> String {
    let trimmed = origin.trim_end_matches('/');
    let ws = if let Some(rest) = trimmed.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        format!("wss://{trimmed}")
    };
    format!("{ws}/relay/host")
}

fn random_hex32() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        if f.read_exact(&mut bytes).is_ok() {
            return Ok(hex::encode(bytes));
        }
    }
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    bytes[..16].copy_from_slice(a.as_bytes());
    bytes[16..].copy_from_slice(b.as_bytes());
    Ok(hex::encode(bytes))
}

fn fresh_room(enabled: bool, origin: &str) -> Result<StoredRoom, String> {
    Ok(StoredRoom {
        enabled,
        room_id: Uuid::new_v4().to_string(),
        host_token: random_hex32()?,
        pair_secret: random_hex32()?,
        relay_origin: origin.trim_end_matches('/').to_string(),
    })
}

fn load_stored(path: &Path) -> Option<StoredRoom> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn save_stored(path: &Path, stored: &StoredRoom) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let bytes = serde_json::to_vec_pretty(stored).map_err(|e| e.to_string())?;
    std::fs::write(path, bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn now_unix() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_ws_url_maps_https_and_http() {
        assert_eq!(
            host_ws_url("https://remote.deepwood.cn/"),
            "wss://remote.deepwood.cn/relay/host"
        );
        assert_eq!(
            host_ws_url("http://127.0.0.1:8788"),
            "ws://127.0.0.1:8788/relay/host"
        );
    }

    #[test]
    fn fresh_room_produces_valid_host_api_v2_identifiers() {
        let r = fresh_room(true, "https://remote.deepwood.cn").unwrap();
        assert_eq!(r.room_id.len(), 36);
        assert_eq!(r.host_token.len(), 64);
        assert_eq!(r.pair_secret.len(), 64);
        assert!(r.host_token.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert!(r.pair_secret.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_ne!(r.host_token, r.pair_secret);
    }
}
