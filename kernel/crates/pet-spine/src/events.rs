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
    MetabolicBill {
        source_limb: String,
        stamina_spent: f32,
        tokens_used: u64,
        success: bool,
        duration_ms: u64,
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
            | OrganismEvent::ConsumableFed { .. }
            | OrganismEvent::Command(_) => EventPriority::UrgentUser,
            OrganismEvent::ScheduleUpdated { .. }
            | OrganismEvent::MetabolicBill { .. }
            | OrganismEvent::PainSignal { .. } => EventPriority::NormalTask,
            OrganismEvent::DesktopDigestChanged { .. } | OrganismEvent::SystemNotice { .. } => {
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
