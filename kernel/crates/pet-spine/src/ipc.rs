use crate::events::OrganismEvent;
use crate::modulator::ModulatorSnapshot;
use anyhow::{bail, Context, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use uuid::Uuid;

pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IpcEnvelope<T> {
    pub id: String,
    pub ts_unix_ms: u64,
    pub message: T,
}

impl<T> IpcEnvelope<T> {
    pub fn new(message: T) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            ts_unix_ms: chrono::Utc::now().timestamp_millis().max(0) as u64,
            message,
        }
    }
}

/// Messages flowing from macos-shell (or CLI) into pet-stem -> pet-kernel.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ShellMessage {
    Hello {
        client_name: String,
        version: String,
    },
    OrganismEvent {
        event: OrganismEvent,
    },
    SignOffDecision {
        request_id: String,
        approved: bool,
        note: Option<String>,
    },
    WindowSnapshotReply {
        request_id: String,
        mime_type: String,
        image_base64: Option<String>,
        redacted: bool,
        error: Option<String>,
    },
    CuaUserYield {
        reason: String,
    },
}

/// Messages flowing from pet-kernel -> pet-stem -> macos-shell.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum KernelMessage {
    ModulatorSnapshot {
        snapshot: ModulatorSnapshot,
    },
    AssistantMessage {
        text: String,
        mood: String,
        somatic_tags: Vec<String>,
        surf_url: Option<String>,
        tool_trace: Vec<String>,
        #[serde(default)]
        image_paths: Vec<String>,
    },
    /// Real-time SSE streaming & live thought/activity bubble events pushed from kernel to shell.
    StreamEvent {
        message_id: String,
        /// "thinking_start" | "thinking_summary" | "text_delta" | "activity" | "done"
        kind: String,
        delta: String,
        mood: Option<String>,
        provider: Option<String>,
    },
    SurfingStatus {
        active: bool,
        paused: bool,
        current_url: Option<String>,
        page_title: Option<String>,
        summary: Option<String>,
    },
    SignOffRequest {
        request_id: String,
        kind: String,
        title: String,
        summary: String,
        diff_preview: Option<String>,
        risk_level: String,
    },
    RequestWindowSnapshot {
        request_id: String,
        target_app: Option<String>,
        reason: String,
    },
    GhostCursorCommand {
        visible: bool,
        x: f64,
        y: f64,
        action_label: String,
        clicking: bool,
    },
    EvolutionStatus {
        case_id: String,
        stage: String,
        target_crate: String,
        message: String,
    },
    StemNotice {
        level: String,
        message: String,
    },
    /// Live DeepWood remote control status pushed to macos-shell & CLI
    RemoteStatus {
        enabled: bool,
        status: String,
        pair_url: Option<String>,
        relay: String,
        error: Option<String>,
    },
    /// Authoritative Music / Video co-presence state owned by DaFeiYu's brain ("off" | "music" | "video").
    /// SwiftUI gates beat-dance animations, keyframe capture, and local `mlx_whisper` transcription strictly on this!
    MediaCompanionStatus {
        mode: String,
        invited_by_host: bool,
        target_app: Option<String>,
        title: Option<String>,
        reason: String,
        expires_at_unix: Option<u64>,
    },
    /// L4 Persistent Cognitive Situation State & Attention Gate telemetry pushed to shell / dashboard.
    SituationStatus {
        current_activity: String,
        inferred_goal: String,
        completed_steps: Vec<String>,
        active_blockers: Vec<String>,
        confidence: f32,
        flow_depth: f32,
        interruptibility: f32,
        attention_budget_used_hour: u32,
        attention_budget_limit_hour: u32,
        privacy_paused_until: Option<u64>,
        updated_unix: u64,
        /// The host's parallel lines of work/play the pet keeps track of, most recently active first.
        #[serde(default)]
        workstreams: Vec<WorkstreamBrief>,
    },
}

/// One of the host's lines of work/play as shown on the dashboard.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WorkstreamBrief {
    pub title: String,
    pub kind: String,
    pub goal: String,
    pub status: String,
    pub blockers: Vec<String>,
    pub last_active_unix: u64,
    /// The host is on this line right now.
    pub active: bool,
}

/// Complete live-state handoff bundle serialized during blue-green kernel hot-swap.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StateHandoffBundle {
    pub schema_version: u32,
    pub exported_at_unix: u64,
    pub endocrine_core: serde_json::Value,
    pub gland_states: HashMap<String, serde_json::Value>,
    pub suspended_surf_url: Option<String>,
    pub suspended_surf_notes: Vec<String>,
    pub pending_prompts: Vec<String>,
    pub working_memory_lines: Vec<String>,
}

/// Private Ring 0 control channel: pet-stem -> pet-kernel.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum StemToKernel {
    ForwardShellMessage(IpcEnvelope<ShellMessage>),
    PrepareHandoff,
    RestoreHandoff(StateHandoffBundle),
    HeartbeatPing { seq: u64 },
    Shutdown,
}

/// Private Ring 0 control channel: pet-kernel -> pet-stem.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum KernelToStem {
    ForwardToShell(IpcEnvelope<KernelMessage>),
    HandoffReady(StateHandoffBundle),
    HeartbeatAck {
        seq: u64,
        rss_bytes: u64,
        active_tasks: usize,
    },
    EvolutionReady {
        case_id: String,
        next_binary_path: PathBuf,
        target_crate: String,
        trial_report_json: String,
    },
}

/// Writes a 4-byte big-endian length-prefixed JSON frame.
pub async fn write_frame<W, T>(writer: &mut W, payload: &T) -> Result<()>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let bytes = serde_json::to_vec(payload).context("serialize IPC frame")?;
    if bytes.len() > MAX_FRAME_BYTES {
        bail!("IPC frame too large: {} bytes", bytes.len());
    }
    let len_be = (bytes.len() as u32).to_be_bytes();
    writer.write_all(&len_be).await.context("write frame len")?;
    writer
        .write_all(&bytes)
        .await
        .context("write frame payload")?;
    writer.flush().await.context("flush frame")?;
    Ok(())
}

/// Reads a 4-byte big-endian length-prefixed JSON frame. Returns `Ok(None)` on clean EOF.
pub async fn read_frame<R, T>(reader: &mut R) -> Result<Option<T>>
where
    R: AsyncRead + Unpin,
    T: DeserializeOwned,
{
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e).context("read frame len"),
    }
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        bail!("invalid IPC frame length: {}", len);
    }
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .await
        .context("read frame payload")?;
    let parsed = serde_json::from_slice(&buf).context("deserialize IPC frame")?;
    Ok(Some(parsed))
}
