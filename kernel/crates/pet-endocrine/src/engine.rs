use crate::plugins::{
    DutyRosterPlugin, HormoneCyclePlugin, MetabolicDietPlugin, SoulWeightsPlugin,
    SubjectiveAffectPlugin,
};
use pet_spine::{
    CommandAction, GlandPlugin, LifecyclePhase, ModulatorSnapshot, OrganismEvent, PetConfig,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Core ATP + Adenosine two-process state serialized during hot-swap.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EndocrineCoreState {
    pub lifecycle_phase: LifecyclePhase,
    pub stamina: f32,
    pub base_stamina_cap: f32,
    /// Homeostatic sleep pressure (0.0 ..= 1.0); cleared only by complete NREM + REM sleep
    pub adenosine: f32,
    pub awake_secs: f32,
    pub idle_secs: f32,
    pub sleep_secs_in_phase: f32,
    pub sleep_inertia_secs: f32,
    pub resumable_dream_pending: bool,
    pub last_user_idle_secs: u64,
    pub base_curiosity: f32,
    pub base_irritability: f32,
}

impl Default for EndocrineCoreState {
    fn default() -> Self {
        Self {
            lifecycle_phase: LifecyclePhase::ActiveWork,
            stamina: 88.0,
            base_stamina_cap: 100.0,
            adenosine: 0.12,
            awake_secs: 0.0,
            idle_secs: 0.0,
            sleep_secs_in_phase: 0.0,
            sleep_inertia_secs: 0.0,
            resumable_dream_pending: false,
            last_user_idle_secs: 0,
            base_curiosity: 0.32,
            base_irritability: 0.05,
        }
    }
}

/// Deterministic 1Hz endocrine & physiological engine (zero LLM cost).
pub struct EndocrineEngine {
    pub core: EndocrineCoreState,
    plugins: Vec<Box<dyn GlandPlugin>>,
    last_snapshot: ModulatorSnapshot,
}

impl EndocrineEngine {
    pub fn from_config(cfg: &PetConfig) -> Self {
        let mut engine = Self {
            core: EndocrineCoreState::default(),
            plugins: Vec::new(),
            last_snapshot: ModulatorSnapshot::default(),
        };
        engine.register_plugin(Box::new(SoulWeightsPlugin::from_archetype(
            &cfg.organism.archetype,
        )));
        engine.register_plugin(Box::new(DutyRosterPlugin::from_config(&cfg.duty_roster)));
        engine.register_plugin(Box::new(HormoneCyclePlugin::from_config(
            &cfg.hormone_cycle,
        )));
        engine.register_plugin(Box::new(MetabolicDietPlugin::default()));
        engine.register_plugin(Box::new(SubjectiveAffectPlugin::default()));
        engine
    }

    pub fn register_plugin(&mut self, plugin: Box<dyn GlandPlugin>) {
        self.plugins.push(plugin);
    }

    pub fn latest_snapshot(&self) -> ModulatorSnapshot {
        self.last_snapshot.clone()
    }

    /// Advances physiology by `dt_secs` given batch of `OrganismEvent`s since last tick.
    pub fn tick(&mut self, dt_secs: f32, now_unix: u64, events: &[OrganismEvent]) -> ModulatorSnapshot {
        let mut forced_sleep_cmd = false;
        let mut forced_wake_cmd = false;
        let mut user_interacted = false;

        // 1. Process direct physiological stimuli from events
        for ev in events {
            match ev {
                OrganismEvent::UserPrompt { .. } => {
                    user_interacted = true;
                    self.core.idle_secs = 0.0;
                    if matches!(
                        self.core.lifecycle_phase,
                        LifecyclePhase::NremConsolidating | LifecyclePhase::RemDreaming
                    ) {
                        // Forced wakeup from deep sleep -> 15 min sleep inertia (起床气)
                        self.core.sleep_inertia_secs = 900.0;
                        self.core.resumable_dream_pending = true;
                        self.core.lifecycle_phase = LifecyclePhase::ActiveWork;
                        self.core.sleep_secs_in_phase = 0.0;
                    } else if self.core.lifecycle_phase == LifecyclePhase::IdleBored {
                        self.core.lifecycle_phase = LifecyclePhase::ActiveWork;
                    }
                }
                OrganismEvent::MetabolicBill {
                    stamina_spent,
                    tokens_used,
                    success,
                    ..
                } => {
                    user_interacted = true;
                    self.core.idle_secs = 0.0;
                    let inertia_mult = if self.core.sleep_inertia_secs > 0.0 {
                        2.0
                    } else {
                        1.0
                    };
                    self.core.stamina =
                        (self.core.stamina - stamina_spent * inertia_mult).max(0.0);
                    // Inference tokens and exertion accumulate adenosine sleep pressure
                    let ad_bump = (*stamina_spent * 0.004) + (*tokens_used as f32 * 0.000004);
                    self.core.adenosine = (self.core.adenosine + ad_bump).min(1.0);
                    if !*success {
                        self.core.base_irritability = (self.core.base_irritability + 0.06).min(0.6);
                    }
                }
                OrganismEvent::DesktopDigestChanged { idle_secs, .. } => {
                    self.core.last_user_idle_secs = *idle_secs;
                }
                OrganismEvent::UserPetted { intensity } => {
                    self.core.base_irritability =
                        (self.core.base_irritability - 0.10 * intensity).max(0.0);
                    self.core.stamina =
                        (self.core.stamina + 1.5 * intensity).min(self.core.base_stamina_cap);
                }
                OrganismEvent::Command(CommandAction::TriggerSleep) => {
                    forced_sleep_cmd = true;
                }
                OrganismEvent::Command(CommandAction::TriggerWake) => {
                    forced_wake_cmd = true;
                }
                _ => {}
            }
        }

        // 2. Tick all registered gland plugins
        for plugin in &mut self.plugins {
            plugin.tick(dt_secs, now_unix, events);
        }

        // 3. Advance core ATP & Adenosine dynamics by lifecycle phase
        if self.core.sleep_inertia_secs > 0.0 {
            self.core.sleep_inertia_secs = (self.core.sleep_inertia_secs - dt_secs).max(0.0);
        }

        match self.core.lifecycle_phase {
            LifecyclePhase::ActiveWork => {
                self.core.awake_secs += dt_secs;
                if !user_interacted {
                    self.core.idle_secs += dt_secs;
                }
                // Baseline awake ATP burn + slow monotonic adenosine buildup (~16h to 0.85)
                self.core.stamina = (self.core.stamina - 0.006 * dt_secs).max(0.0);
                self.core.adenosine = (self.core.adenosine + (0.85 / 57600.0) * dt_secs).min(1.0);
                self.core.base_curiosity = (self.core.base_curiosity + 0.0012 * dt_secs).min(0.85);
            }
            LifecyclePhase::IdleBored => {
                self.core.awake_secs += dt_secs;
                self.core.idle_secs += dt_secs;
                // Resting awake slowly recovers ATP, while adenosine still climbs gently
                self.core.stamina = (self.core.stamina + 0.025 * dt_secs).min(self.core.base_stamina_cap);
                self.core.adenosine = (self.core.adenosine + (0.65 / 57600.0) * dt_secs).min(1.0);
                self.core.base_curiosity = (self.core.base_curiosity + 0.0025 * dt_secs).min(0.95);
            }
            LifecyclePhase::NremConsolidating => {
                self.core.sleep_secs_in_phase += dt_secs;
                // High-speed ATP recharge + partial adenosine washout
                self.core.stamina = (self.core.stamina + 0.14 * dt_secs).min(self.core.base_stamina_cap);
                self.core.adenosine = (self.core.adenosine - 0.0005 * dt_secs).max(0.25);
                self.core.base_irritability = (self.core.base_irritability - 0.002 * dt_secs).max(0.0);
            }
            LifecyclePhase::RemDreaming => {
                self.core.sleep_secs_in_phase += dt_secs;
                // Deep REM clears remaining adenosine completely to 0.0
                self.core.stamina = (self.core.stamina + 0.10 * dt_secs).min(self.core.base_stamina_cap);
                self.core.adenosine = (self.core.adenosine - 0.0007 * dt_secs).max(0.0);
                self.core.base_irritability = (self.core.base_irritability - 0.003 * dt_secs).max(0.0);
            }
        }

        // 4. Build base snapshot before gland modulation
        let mut snap = ModulatorSnapshot {
            lifecycle_phase: self.core.lifecycle_phase,
            stamina: self.core.stamina,
            stamina_cap: self.core.base_stamina_cap,
            sleep_drive: self.compute_base_sleep_drive(self.core.base_stamina_cap),
            curiosity_drive: self.core.base_curiosity,
            cortisol_stress: 0.05,
            irritability: self.core.base_irritability,
            focus_guard: self.compute_focus_guard(),
            max_react_steps: 24,
            somatic_tags: Vec::new(),
            avatar_pose_hint: String::new(),
            on_duty: false,
            sleep_inertia_secs: self.core.sleep_inertia_secs.ceil() as u64,
            hormone_phase: "neutral".to_string(),
            timestamp_unix: now_unix,
            dopamine_seeking: 0.58,
            serotonin_serenity: 0.70,
            noradrenaline_arousal: 0.28,
            oxytocin_bond: 0.52,
            autonomy_drive: 0.55,
            lovheim_affect: "安宁与独立自洽".to_string(),
            current_activity: String::new(),
            social_longing: 0.15,
        };

        if self.core.sleep_inertia_secs > 0.0 {
            snap.irritability = (snap.irritability + 0.35).clamp(0.0, 1.0);
            snap.somatic_tags.push("被吵醒起床气".to_string());
        }

        // 5. Let every GlandPlugin overlay its modulation
        for plugin in &self.plugins {
            plugin.modulate(&mut snap);
        }

        // Re-evaluate low-ATP fatigue against potentially modulated stamina_cap (e.g. menstrual phase)
        self.core.stamina = self.core.stamina.min(snap.stamina_cap);
        snap.stamina = self.core.stamina;
        let low_atp_boost = self.low_atp_sleep_pressure(snap.stamina_cap);
        snap.sleep_drive = snap.sleep_drive.max(low_atp_boost).clamp(0.0, 1.0);

        // 6. State transitions (two-process sleep + duty adrenaline override + dream resumption)
        let sleep_threshold = if snap.on_duty { 0.98 } else { 0.85 };
        let blackout = snap.stamina <= 1.0;

        if forced_wake_cmd {
            self.core.lifecycle_phase = LifecyclePhase::ActiveWork;
            self.core.sleep_secs_in_phase = 0.0;
        } else if forced_sleep_cmd {
            self.core.lifecycle_phase = LifecyclePhase::NremConsolidating;
            self.core.sleep_secs_in_phase = 0.0;
        } else {
            match self.core.lifecycle_phase {
                LifecyclePhase::ActiveWork | LifecyclePhase::IdleBored => {
                    if blackout || snap.sleep_drive >= sleep_threshold {
                        self.core.lifecycle_phase = LifecyclePhase::NremConsolidating;
                        self.core.sleep_secs_in_phase = 0.0;
                    } else if self.core.resumable_dream_pending && self.core.idle_secs > 45.0 && !snap.on_duty {
                        // Resume unfinished dream once host task is finished
                        self.core.lifecycle_phase = LifecyclePhase::RemDreaming;
                        self.core.sleep_secs_in_phase = 0.0;
                        self.core.resumable_dream_pending = false;
                    } else if self.core.lifecycle_phase == LifecyclePhase::ActiveWork
                        && self.core.idle_secs > 90.0
                    {
                        self.core.lifecycle_phase = LifecyclePhase::IdleBored;
                    }
                }
                LifecyclePhase::NremConsolidating => {
                    // Transition NREM -> REM once initial memory washout / stamina checkpoint reached
                    if self.core.sleep_secs_in_phase >= 600.0
                        || (self.core.adenosine <= 0.30 && self.core.stamina >= snap.stamina_cap * 0.70)
                    {
                        self.core.lifecycle_phase = LifecyclePhase::RemDreaming;
                        self.core.sleep_secs_in_phase = 0.0;
                    }
                }
                LifecyclePhase::RemDreaming => {
                    // Wake up refreshed once adenosine cleared and ATP restored
                    if self.core.adenosine <= 0.02 && self.core.stamina >= snap.stamina_cap * 0.92 {
                        self.core.lifecycle_phase = LifecyclePhase::ActiveWork;
                        self.core.awake_secs = 0.0;
                        self.core.sleep_secs_in_phase = 0.0;
                        self.core.resumable_dream_pending = false;
                    }
                }
            }
        }

        snap.lifecycle_phase = self.core.lifecycle_phase;

        // 7. Compute dynamic cognitive budget (max_react_steps: 5 ..= 35)
        let stamina_ratio = (snap.stamina / snap.stamina_cap.max(1.0)).clamp(0.0, 1.0);
        let raw_steps = 8.0 + 27.0 * stamina_ratio - 10.0 * snap.irritability - 8.0 * snap.cortisol_stress;
        snap.max_react_steps = (raw_steps.round() as isize).clamp(5, 35) as usize;

        // 8. Somatic tags & avatar pose hint
        if stamina_ratio < 0.20 {
            snap.somatic_tags.push("眼皮打架体力见底".to_string());
        } else if stamina_ratio > 0.80 && snap.cortisol_stress < 0.25 {
            snap.somatic_tags.push("元气满满".to_string());
        }

        snap.avatar_pose_hint = match snap.lifecycle_phase {
            LifecyclePhase::NremConsolidating => "sleeping_nrem".to_string(),
            LifecyclePhase::RemDreaming => "dreaming_rem".to_string(),
            LifecyclePhase::IdleBored if snap.curiosity_drive > 0.55 => "surfing_idle".to_string(),
            LifecyclePhase::IdleBored => "idle_daydream".to_string(),
            LifecyclePhase::ActiveWork => {
                if snap.cortisol_stress > 0.55 {
                    "stressed_overtime".to_string()
                } else if snap.irritability > 0.45 {
                    "grumpy_tired".to_string()
                } else if stamina_ratio < 0.25 {
                    "drowsy_blinking".to_string()
                } else {
                    "active_happy".to_string()
                }
            }
        };

        self.last_snapshot = snap.clone();
        snap
    }

    fn compute_base_sleep_drive(&self, cap: f32) -> f32 {
        let low_atp = self.low_atp_sleep_pressure(cap);
        (self.core.adenosine * 0.80 + low_atp * 0.55).clamp(0.0, 1.0)
    }

    fn low_atp_sleep_pressure(&self, cap: f32) -> f32 {
        let ratio = (self.core.stamina / cap.max(1.0)).clamp(0.0, 1.0);
        if ratio < 0.15 {
            // Steep sleepiness surge when ATP drops under 15% even mid-afternoon
            0.86 + (0.15 - ratio) * 0.9
        } else if ratio < 0.35 {
            (0.35 - ratio) * 1.4
        } else {
            0.0
        }
    }

    fn compute_focus_guard(&self) -> f32 {
        // PetPanel is non-activating (never steals keyboard focus), so only hold back
        // during rapid continuous typing (idle < 4s); gentle pauses allow warm companion bubbles!
        if self.core.last_user_idle_secs < 4 {
            0.82
        } else if self.core.last_user_idle_secs < 20 {
            0.42
        } else {
            0.15
        }
    }

    pub fn export_states(&self) -> (serde_json::Value, HashMap<String, serde_json::Value>) {
        let core_val = serde_json::to_value(&self.core).unwrap_or_default();
        let mut map = HashMap::new();
        for p in &self.plugins {
            map.insert(p.id().to_string(), p.export_state());
        }
        (core_val, map)
    }

    pub fn import_states(
        &mut self,
        core_val: serde_json::Value,
        glands: &HashMap<String, serde_json::Value>,
    ) {
        if let Ok(parsed) = serde_json::from_value::<EndocrineCoreState>(core_val) {
            self.core = parsed;
        }
        for p in &mut self.plugins {
            if let Some(st) = glands.get(p.id()) {
                p.import_state(st.clone());
            }
        }
    }
}
