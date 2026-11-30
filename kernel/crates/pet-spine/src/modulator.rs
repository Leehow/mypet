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
    /// Panksepp + Lövheim Cube + Deci-Ryan SDT Subjective Neuromodulators
    #[serde(default = "default_mid")]
    pub dopamine_seeking: f32,
    #[serde(default = "default_high")]
    pub serotonin_serenity: f32,
    #[serde(default = "default_low")]
    pub noradrenaline_arousal: f32,
    #[serde(default = "default_mid")]
    pub oxytocin_bond: f32,
    /// Self-Determination Autonomy / Anti-Mirror Entropy Drive (0..1):
    /// Rises when input comes only from host, driving independent external exploration & distinct voice.
    #[serde(default = "default_mid")]
    pub autonomy_drive: f32,
    #[serde(default)]
    pub lovheim_affect: String,
    #[serde(default)]
    pub current_activity: String,
    /// SDT Relatedness / Panksepp CARE social longing (0..1): rises while quiet so DaFeiYu wants to chat!
    #[serde(default)]
    pub social_longing: f32,
}

fn default_mid() -> f32 { 0.55 }
fn default_high() -> f32 { 0.68 }
fn default_low() -> f32 { 0.25 }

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
            dopamine_seeking: 0.58,
            serotonin_serenity: 0.70,
            noradrenaline_arousal: 0.28,
            oxytocin_bond: 0.52,
            autonomy_drive: 0.55,
            lovheim_affect: "兴趣与探索 (Interest/SEEKING)".to_string(),
            current_activity: "刚苏醒，在桌面上东张西望中~".to_string(),
            social_longing: 0.15,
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
