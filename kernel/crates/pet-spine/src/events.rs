use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tokio::sync::broadcast;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EventPriority {
    UrgentUser = 0,
    NormalTask = 1,
    BackgroundIdle = 2,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CapabilityTicket {
    pub ticket_id: String,
    pub granted_paths: Vec<PathBuf>,
    pub read_only: bool,
    pub allow_network: bool,
    pub expires_at_unix: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TimeWindow {
    /// 0 = Mon .. 6 = Sun
    pub weekday: u8,
    pub start_minute_of_day: u16,
    pub end_minute_of_day: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PainKind {
    MemoryMiss,
    MemoryRecallRanking,
    MetabolicInefficiency,
    ToolErrorSpike,
    CuaMissSpike,
    PostOpRejection,
    OrganPromotion,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum CommandAction {
    TriggerSleep,
    TriggerWake,
    TriggerSilentSurf { url: Option<String> },
    TriggerDreamForge,
    TriggerEvolution { target_crate: String, description: String },
    SetHormoneDay { day: u32 },
    /// Override circadian local hour (0.0..24.0) for interactive daytime/nocturnal testing; None restores live wall clock
    SetCircadianHour { hour: Option<f32> },
    SetEvolutionMode { autonomous: bool },
    SwitchLlmProvider {
        provider: String,
        model: Option<String>,
        reasoning_effort: Option<String>,
    },
    ReloadConfig,
    /// User single-clicked DaFeiYu to ask what she is doing & thinking right now
    QueryCurrentStatus,
    /// Trigger a proactive casual conversation starter from DaFeiYu
    TriggerProactiveChat,
    /// Trigger a full REM Dream cycle (upgrade hot sandbox tools + slow deep synthesis of host artifacts)
    TriggerDreamAnalysis,
    /// Purchase a food/care item or wishlist keepsake strictly using DaFeiYu's own Shell Coin wallet
    BuyShopItem {
        item_id: String,
        #[serde(default)]
        autonomous: bool,
    },
    /// Deterministic test/preview override for gut-brain hunger state (0.0..=1.0 -> lowers glucose & raises ghrelin)
    SimulateHunger {
        hunger: f32,
    },
    /// Embodied sleep & daily sleep-window sync triggered when DaFeiYu agrees to sleep with host in chat.
    /// Keeps her peacefully looping NREM <-> REM dream cycles until `wake_at_unix` (unless woken by host).
    ScheduleSleep {
        #[serde(default = "default_true_flag")]
        sleep_now: bool,
        #[serde(default)]
        wake_at_unix: Option<u64>,
        /// Optional recurring daily sleep window `(start_minute_of_day, end_minute_of_day)`
        #[serde(default)]
        daily_sleep_window: Option<(u16, u16)>,
        /// When host asks her to dream more ("多做做梦"), bias ultradian cycles toward richer REM dream bouts
        #[serde(default)]
        dream_focus: bool,
    },
    /// Enable or disable DeepWood Host API v2 remote control bridge
    SetRemoteControl {
        enabled: bool,
        #[serde(default)]
        relay_origin: Option<String>,
    },
    /// Rotate room_id / pair_secret so previously shared DeepWood pairing links are invalidated
    RotateRemoteRoom,
    /// Request immediate broadcast of `KernelMessage::RemoteStatus`
    QueryRemoteStatus,
    /// Authoritatively join or leave Music/Video co-presence ("off" | "music" | "video").
    SetMediaCompanion {
        mode: String,
        #[serde(default)]
        target_app: Option<String>,
        #[serde(default)]
        source_title: Option<String>,
        #[serde(default = "default_true_flag")]
        invited: bool,
    },
    /// Upstream Privacy Hard-Gate pause ("闭眼捂耳") and optional rolling watch-frame/situation cache wipe.
    SetPrivacyPause {
        paused: bool,
        #[serde(default)]
        duration_secs: Option<u64>,
        #[serde(default)]
        clear_cache: bool,
    },
    /// Request immediate broadcast of `KernelMessage::SituationStatus` & `KernelMessage::MediaCompanionStatus`
    QuerySituationState,
}

fn default_true_flag() -> bool {
    true
}

/// Neural Event Bus payload routed across three priorities.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "event_type", rename_all = "snake_case")]
pub enum OrganismEvent {
    UserPrompt {
        text: String,
        attached_ticket: Option<CapabilityTicket>,
        #[serde(default)]
        image_paths: Vec<String>,
        #[serde(default)]
        image_ocr_text: Option<String>,
    },
    DesktopDigestChanged {
        app: String,
        bundle_id: String,
        title: String,
        ocr_diff: String,
        idle_secs: u64,
        privacy_redacted: bool,
    },
    /// Real-time system music/audio perception from macOS ScreenCaptureKit + Accelerate vDSP FFT
    /// (zero microphone capture, excludes DaFeiYu's own TTS process!).
    AudioListening {
        playing: bool,
        #[serde(default)]
        source_app: String,
        #[serde(default)]
        track_title: String,
        #[serde(default)]
        bpm: f32,
        #[serde(default)]
        energy: f32,
        #[serde(default)]
        bass_energy: f32,
        #[serde(default)]
        mid_energy: f32,
        #[serde(default)]
        treble_energy: f32,
        #[serde(default)]
        vibe_label: String,
        /// True when the active media source looks like a video player / video page (Bilibili, YouTube, IINA, VLC, QuickTime, etc.)
        #[serde(default)]
        is_video_context: bool,
        /// Optional local zero-token lyric/speech snippet transcribed while actively co-listening
        #[serde(default)]
        lyrics_snippet: String,
    },
    /// Emitted ONLY while DaFeiYu has actively joined Video (or lyric-assisted Music) co-presence:
    /// carries a temporary rolling keyframe path (wiped on exit) and/or local `mlx_whisper` transcript chunk.
    VideoFrameDigest {
        source_app: String,
        #[serde(default)]
        window_title: String,
        #[serde(default)]
        frame_path: Option<String>,
        #[serde(default)]
        transcript_chunk: String,
        #[serde(default)]
        scene_change_score: f32,
        #[serde(default)]
        audio_spike: f32,
        #[serde(default)]
        is_music_lyrics: bool,
    },
    /// Periodic low-cost "glance" at the host's screen (outside watch-together): the shell captures the
    /// display (DaFeiYu's own windows and sensitive apps excluded) only when it changed, keeps a few rolling
    /// JPEGs under `~/.pet/live/screen-glance/`, and the kernel occasionally looks at one to refresh situation cognition.
    ScreenGlance {
        frame_path: String,
        #[serde(default)]
        source_app: String,
        #[serde(default)]
        window_title: String,
        #[serde(default)]
        change_score: f32,
        #[serde(default)]
        idle_secs: u64,
    },
    /// Internal kernel bus event synchronizing DaFeiYu's authoritative media co-presence choice
    /// ("off" | "music" | "video") into `pet-endocrine` so passive background sound never hijacks her physiology!
    MediaCompanionChanged {
        mode: String,
        #[serde(default)]
        invited_by_host: bool,
    },
    ScheduleUpdated {
        duty_windows: Vec<TimeWindow>,
        overtime_until: Option<u64>,
    },
    ConsumableFed {
        item_id: String,
    },
    UserPetted {
        intensity: f32,
    },
    /// Host clicked the `🐚 投币` button under DaFeiYu's message -> credits Shell Coins + Dopamine/Oxytocin boost!
    UserTipped {
        amount: u32,
        #[serde(default)]
        message_id: String,
        #[serde(default)]
        excerpt: String,
    },
    /// Emitted when DaFeiYu acquires a permanent wishlist keepsake (`warm_blanket` / `coffee_corner` / `abyssal_crystal`)
    KeepsakeUnlocked {
        item_id: String,
    },
    MetabolicBill {
        source_limb: String,
        stamina_spent: f32,
        tokens_used: u64,
        success: bool,
        duration_ms: u64,
    },
    /// Real-time agent execution workload sample (0.0 idle ..= 1.0 peak multi-task / CUA / evolution exertion)
    AgentWorkloadSample {
        load: f32,
        active_tasks: u32,
        label: String,
    },
    PainSignal {
        kind: PainKind,
        target_crate: String,
        context_dump: String,
    },
    Command(CommandAction),
    SystemNotice {
        source: String,
        message: String,
    },
}

impl OrganismEvent {
    pub fn priority(&self) -> EventPriority {
        match self {
            OrganismEvent::UserPrompt { .. }
            | OrganismEvent::UserPetted { .. }
            | OrganismEvent::UserTipped { .. }
            | OrganismEvent::KeepsakeUnlocked { .. }
            | OrganismEvent::ConsumableFed { .. }
            | OrganismEvent::Command(_) => EventPriority::UrgentUser,
            OrganismEvent::ScheduleUpdated { .. }
            | OrganismEvent::MetabolicBill { .. }
            | OrganismEvent::AgentWorkloadSample { .. }
            | OrganismEvent::PainSignal { .. }
            | OrganismEvent::MediaCompanionChanged { .. } => EventPriority::NormalTask,
            OrganismEvent::DesktopDigestChanged { .. }
            | OrganismEvent::AudioListening { .. }
            | OrganismEvent::VideoFrameDigest { .. }
            | OrganismEvent::ScreenGlance { .. }
            | OrganismEvent::SystemNotice { .. } => {
                EventPriority::BackgroundIdle
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrioritizedEvent {
    pub priority: EventPriority,
    pub ts_unix: u64,
    pub event: OrganismEvent,
}

/// Broadcast Neural Bus decoupling all Ring 1 organs.
#[derive(Clone)]
pub struct NeuralBus {
    urgent_tx: broadcast::Sender<PrioritizedEvent>,
    normal_tx: broadcast::Sender<PrioritizedEvent>,
    background_tx: broadcast::Sender<PrioritizedEvent>,
    all_tx: broadcast::Sender<PrioritizedEvent>,
}

impl NeuralBus {
    pub fn new(capacity: usize) -> Self {
        let (urgent_tx, _) = broadcast::channel(capacity);
        let (normal_tx, _) = broadcast::channel(capacity);
        let (background_tx, _) = broadcast::channel(capacity);
        let (all_tx, _) = broadcast::channel(capacity * 2);
        Self {
            urgent_tx,
            normal_tx,
            background_tx,
            all_tx,
        }
    }

    pub fn publish(&self, event: OrganismEvent) {
        let priority = event.priority();
        let ts_unix = chrono::Utc::now().timestamp().max(0) as u64;
        let wrapped = PrioritizedEvent {
            priority,
            ts_unix,
            event,
        };
        match priority {
            EventPriority::UrgentUser => {
                let _ = self.urgent_tx.send(wrapped.clone());
            }
            EventPriority::NormalTask => {
                let _ = self.normal_tx.send(wrapped.clone());
            }
            EventPriority::BackgroundIdle => {
                let _ = self.background_tx.send(wrapped.clone());
            }
        }
        let _ = self.all_tx.send(wrapped);
    }

    pub fn subscribe_all(&self) -> broadcast::Receiver<PrioritizedEvent> {
        self.all_tx.subscribe()
    }

    pub fn subscribe_urgent(&self) -> broadcast::Receiver<PrioritizedEvent> {
        self.urgent_tx.subscribe()
    }

    pub fn subscribe_normal(&self) -> broadcast::Receiver<PrioritizedEvent> {
        self.normal_tx.subscribe()
    }

    pub fn subscribe_background(&self) -> broadcast::Receiver<PrioritizedEvent> {
        self.background_tx.subscribe()
    }
}
