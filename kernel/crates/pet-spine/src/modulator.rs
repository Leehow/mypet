use serde::{Deserialize, Serialize};
use tokio::sync::watch;

/// Blood-state blackboard snapshot published every 1s by `pet-endocrine`.
/// Decouples physiology from cognition (`pet-brain`) and rendering (`macos-shell`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ModulatorSnapshot {
    pub lifecycle_phase: LifecyclePhase,
    pub stamina: f32,
    pub stamina_cap: f32,
    pub sleep_drive: f32,
    pub curiosity_drive: f32,
    pub cortisol_stress: f32,
    pub irritability: f32,
    pub focus_guard: f32,
    pub max_react_steps: usize,
    pub somatic_tags: Vec<String>,
    pub avatar_pose_hint: String,
    /// Auxiliary display metadata for the shell HUD
    pub on_duty: bool,
    pub sleep_inertia_secs: u64,
    pub hormone_phase: String,
    pub timestamp_unix: u64,
}

impl Default for ModulatorSnapshot {
    fn default() -> Self {
        Self {
            lifecycle_phase: LifecyclePhase::ActiveWork,
            stamina: 85.0,
            stamina_cap: 100.0,
            sleep_drive: 0.15,
            curiosity_drive: 0.35,
            cortisol_stress: 0.10,
            irritability: 0.08,
            focus_guard: 0.20,
            max_react_steps: 24,
            somatic_tags: vec!["精力充沛".to_string()],
            avatar_pose_hint: "idle_curious".to_string(),
            on_duty: false,
            sleep_inertia_secs: 0,
            hormone_phase: "follicular".to_string(),
            timestamp_unix: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LifecyclePhase {
    ActiveWork,
    IdleBored,
    NremConsolidating,
    RemDreaming,
}

/// Lock-free broadcast blackboard for continuous physiological state.
#[derive(Clone)]
pub struct BloodBlackboard {
    tx: watch::Sender<ModulatorSnapshot>,
    rx: watch::Receiver<ModulatorSnapshot>,
}

impl BloodBlackboard {
    pub fn new(initial: ModulatorSnapshot) -> Self {
        let (tx, rx) = watch::channel(initial);
        Self { tx, rx }
    }

    pub fn publish(&self, snapshot: ModulatorSnapshot) {
        let _ = self.tx.send(snapshot);
    }

    pub fn latest(&self) -> ModulatorSnapshot {
        self.rx.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<ModulatorSnapshot> {
        self.tx.subscribe()
    }
}
