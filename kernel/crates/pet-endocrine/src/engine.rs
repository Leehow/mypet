use crate::genome::{
    build_interoceptive_speech_cue, BioGenome, InteroceptionState, SlowPersonalityTraits,
};
use crate::plugins::{
    build_endocrine_behavior_summary, CardiacAutonomicPlugin, CircadianHpaPlugin,
    DutyRosterPlugin, HormoneCyclePlugin, MetabolicDietPlugin, SleepArchitecturePlugin,
    SoulWeightsPlugin, SubjectiveAffectPlugin,
};
use chrono::{Local, TimeZone, Timelike};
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
    /// Optional target wake-up timestamp when DaFeiYu agreed to sleep with host until a specific time (e.g. 19:00)
    #[serde(default)]
    pub sleep_until_unix: Option<u64>,
    /// True when host asked her to dream more ("多做做梦") — cycles faster/richer NREM <-> REM dream bouts
    #[serde(default)]
    pub dream_focus_mode: bool,
    /// Optional learned habitual daily sleep window `(start_minute_of_day, end_minute_of_day)` synced with host
    #[serde(default)]
    pub custom_sleep_window: Option<(u16, u16)>,
    /// Remaining seconds for active multi-stage eating/drinking animation (`food_rice_bowl` -> `food_rice_chomp` -> `food_full_belly`)
    #[serde(default)]
    pub eating_secs_remaining: f32,
    /// Item currently being eaten/drunk so avatar renders the exact matching food animation
    #[serde(default)]
    pub last_eaten_item: String,
    /// True when DaFeiYu naturally fell asleep because the host left the Mac idle (no fixed bedtime!)
    #[serde(default)]
    pub slept_due_to_host_idle: bool,
    /// Consecutive seconds host has resumed operating the Mac after idle sleep (prevents stray mouse bump wakeups)
    #[serde(default)]
    pub host_active_return_secs: f32,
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
            sleep_until_unix: None,
            dream_focus_mode: false,
            custom_sleep_window: None,
            eating_secs_remaining: 0.0,
            last_eaten_item: String::new(),
            slept_due_to_host_idle: false,
            host_active_return_secs: 0.0,
        }
    }
}

/// Deterministic 1Hz endocrine & physiological engine (zero LLM cost).
pub struct EndocrineEngine {
    pub core: EndocrineCoreState,
    pub genome: BioGenome,
    pub interoception: InteroceptionState,
    pub personality: SlowPersonalityTraits,
    pub relationship_trust: f32,
    plugins: Vec<Box<dyn GlandPlugin>>,
    sleep_arch: SleepArchitecturePlugin,
    cardiac: CardiacAutonomicPlugin,
    /// Authoritative media co-presence mode ("off" | "music" | "video") owned by BrainEngine.
    /// Passive system audio alone never hijacks DaFeiYu's physiology unless she chose to join!
    active_media_mode: String,
    /// Ephemeral live system-audio music listening state (Salimpoor 2011; Koelsch 2014; Bernardi 2006)
    listening_music_until_unix: u64,
    listening_music_bpm: f32,
    listening_music_energy: f32,
    last_snapshot: ModulatorSnapshot,
}

impl EndocrineEngine {
    pub fn from_config(cfg: &PetConfig) -> Self {
        let mut engine = Self {
            core: EndocrineCoreState::default(),
            genome: BioGenome::default(),
            interoception: InteroceptionState::default(),
            personality: SlowPersonalityTraits::default(),
            relationship_trust: 0.58,
            plugins: Vec::new(),
            sleep_arch: SleepArchitecturePlugin::default(),
            cardiac: CardiacAutonomicPlugin::default(),
            active_media_mode: "off".to_string(),
            listening_music_until_unix: 0,
            listening_music_bpm: 0.0,
            listening_music_energy: 0.0,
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
        engine.register_plugin(Box::new(CircadianHpaPlugin::default()));
        engine
    }

    /// Applies a persistent individual `BioGenome` across the engine and its HPG / HPA plugins.
    pub fn apply_genome(&mut self, genome: BioGenome) {
        self.genome = genome.clone();
        for p in &mut self.plugins {
            if p.id() == "hormone_cycle" {
                let mut st = p.export_state();
                if let Some(obj) = st.as_object_mut() {
                    obj.insert("genome_id".to_string(), serde_json::json!(genome.genome_id));
                    obj.insert(
                        "genome_avg_cycle_days".to_string(),
                        serde_json::json!(genome.avg_cycle_length_days),
                    );
                    obj.insert(
                        "genome_cycle_variability".to_string(),
                        serde_json::json!(genome.cycle_variability_days),
                    );
                    let completed = obj
                        .get("completed_cycles")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    obj.insert(
                        "cycle_length_days".to_string(),
                        serde_json::json!(genome.cycle_length_for(completed)),
                    );
                }
                p.import_state(st);
            } else if p.id() == "circadian_hpa" {
                let mut st = p.export_state();
                if let Some(obj) = st.as_object_mut() {
                    obj.insert(
                        "chronotype_offset_hours".to_string(),
                        serde_json::json!(genome.chronotype_offset_hours),
                    );
                    obj.insert(
                        "stress_resilience".to_string(),
                        serde_json::json!(genome.stress_resilience),
                    );
                }
                p.import_state(st);
            }
        }
    }

    pub fn set_relationship_trust(&mut self, trust: f32) {
        self.relationship_trust = trust.clamp(0.15, 0.98);
    }

    pub fn mark_expression_released(&mut self) {
        self.interoception.on_diary_or_creative_expression();
    }

    pub fn apply_personality_drift(&mut self, d: (f32, f32, f32, f32, f32, f32)) {
        self.personality
            .apply_experience_drift(d.0, d.1, d.2, d.3, d.4, d.5);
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
        let mut forced_rem_cmd = false;
        let mut forced_wake_cmd = false;
        let mut user_interacted = false;

        // 1. Process direct physiological stimuli from events
        for ev in events {
            match ev {
                OrganismEvent::UserPrompt { .. } => {
                    user_interacted = true;
                    self.core.idle_secs = 0.0;
                    self.interoception.on_user_turn(&self.genome);
                    if matches!(
                        self.core.lifecycle_phase,
                        LifecyclePhase::NremConsolidating | LifecyclePhase::RemDreaming
                    ) {
                        // Forced wakeup from deep sleep -> 15 min sleep inertia (起床气)
                        self.core.sleep_inertia_secs = 900.0;
                        self.core.resumable_dream_pending = true;
                        self.core.lifecycle_phase = LifecyclePhase::ActiveWork;
                        self.core.sleep_secs_in_phase = 0.0;
                        self.core.sleep_until_unix = None;
                        self.core.dream_focus_mode = false;
                        self.core.slept_due_to_host_idle = false;
                        self.core.host_active_return_secs = 0.0;
                    } else if self.core.lifecycle_phase == LifecyclePhase::IdleBored {
                        self.core.lifecycle_phase = LifecyclePhase::ActiveWork;
                    }
                }
                OrganismEvent::MetabolicBill {
                    source_limb,
                    stamina_spent,
                    tokens_used,
                    success,
                    ..
                } => {
                    let is_background = source_limb.contains("headless_browser")
                        || source_limb.starts_with("dream_forge:");
                    if !is_background {
                        user_interacted = true;
                        self.core.idle_secs = 0.0;
                    }
                    let inertia_mult = if self.core.sleep_inertia_secs > 0.0 {
                        2.0
                    } else {
                        1.0
                    };
                    // Marcora et al. (2009) J Appl Physiol & Craven et al. (2022) Sports Med:
                    // Elevated mental fatigue & sleep pressure raise perceived exertion (RPE),
                    // amplifying effective energy expenditure for identical cognitive/surfing tasks!
                    let rpe_mult = (1.0
                        + self.last_snapshot.sleep_drive * 0.45
                        + self.interoception.mental_fatigue * 0.40)
                        .clamp(1.0, 1.85);
                    self.core.stamina =
                        (self.core.stamina - stamina_spent * inertia_mult * rpe_mult).max(0.0);
                    // Inference tokens and exertion accumulate adenosine sleep pressure.
                    // `tokens_used` is the provider's total (whole prompt + screenshots), so a flat per-token
                    // rate let routine screen glances and chat saturate adenosine within an hour of waking
                    // from a full night's sleep. Each call adds a small saturating amount instead; the
                    // steady waking rise in the lifecycle step stays the main source of sleep pressure.
                    let token_load = 1.0 - (-(*tokens_used as f32) / 30_000.0).exp();
                    let ad_bump = *stamina_spent * 0.0015 + token_load * 0.006;
                    self.core.adenosine = (self.core.adenosine + ad_bump).min(1.0);
                    if *success {
                        let is_heavy = source_limb.starts_with("llm:")
                            || source_limb.starts_with("dream_forge:");
                        self.interoception
                            .on_mastery_success(*tokens_used, is_heavy, &self.genome);
                    } else {
                        self.core.base_irritability = (self.core.base_irritability + 0.06).min(0.6);
                        self.interoception.on_failure_or_pain(&self.genome);
                    }
                }
                OrganismEvent::DesktopDigestChanged { idle_secs, .. } => {
                    self.core.last_user_idle_secs = *idle_secs;
                }
                OrganismEvent::MediaCompanionChanged { mode, .. } => {
                    let norm = mode.trim().to_ascii_lowercase();
                    self.active_media_mode = match norm.as_str() {
                        "music" | "video" => norm,
                        _ => "off".to_string(),
                    };
                    if self.active_media_mode != "music" {
                        self.listening_music_until_unix = 0;
                        self.listening_music_energy = 0.0;
                    }
                    if self.active_media_mode == "video" {
                        self.listening_music_until_unix = now_unix.saturating_add(45);
                    }
                }
                OrganismEvent::AudioListening {
                    playing,
                    bpm,
                    energy,
                    ..
                } => {
                    if *playing && self.active_media_mode == "music" {
                        self.listening_music_until_unix = now_unix.saturating_add(16);
                        self.listening_music_bpm = *bpm;
                        self.listening_music_energy = energy.clamp(0.0, 1.0);
                        // Salimpoor et al. (2011) Nature Neurosci & Koelsch (2014):
                        // Pleasant co-listened music gently boosts endorphins and eases mental fatigue!
                        self.interoception.endorphin =
                            (self.interoception.endorphin + 0.025).min(0.98);
                        self.interoception.mental_fatigue =
                            (self.interoception.mental_fatigue - 0.014).max(0.02);
                    } else if *playing && self.active_media_mode == "video" {
                        self.listening_music_until_unix = now_unix.saturating_add(24);
                        self.listening_music_energy = energy.clamp(0.0, 1.0);
                        self.interoception.endorphin =
                            (self.interoception.endorphin + 0.012).min(0.98);
                        self.interoception.mental_fatigue =
                            (self.interoception.mental_fatigue - 0.008).max(0.02);
                    } else if !*playing || self.active_media_mode == "off" {
                        self.listening_music_until_unix = 0;
                        self.listening_music_energy = 0.0;
                    }
                }
                OrganismEvent::UserPetted { intensity } => {
                    self.core.base_irritability =
                        (self.core.base_irritability - 0.10 * intensity).max(0.0);
                    self.core.stamina =
                        (self.core.stamina + 1.5 * intensity).min(self.core.base_stamina_cap);
                    self.interoception.on_warm_care(*intensity);
                }
                OrganismEvent::UserTipped { .. } => {
                    self.core.base_irritability = (self.core.base_irritability - 0.14).max(0.0);
                    self.core.stamina = (self.core.stamina + 2.5).min(self.core.base_stamina_cap);
                    self.interoception.on_warm_care(1.1);
                }
                OrganismEvent::PainSignal { .. } => {
                    self.interoception.on_failure_or_pain(&self.genome);
                }
                OrganismEvent::ConsumableFed { item_id } => {
                    self.core.eating_secs_remaining = 18.0;
                    self.core.last_eaten_item = item_id.clone();
                    if matches!(
                        item_id.as_str(),
                        "hot_cocoa" | "cocoa" | "heat_patch" | "warm_milk" | "warm_tea"
                    ) {
                        self.interoception.on_warm_care(0.95);
                    }
                }
                OrganismEvent::Command(CommandAction::TriggerSleep) => {
                    forced_sleep_cmd = true;
                    self.core.slept_due_to_host_idle = false;
                }
                OrganismEvent::Command(CommandAction::ScheduleSleep {
                    sleep_now,
                    wake_at_unix,
                    daily_sleep_window,
                    dream_focus,
                }) => {
                    if let Some(win) = daily_sleep_window {
                        self.core.custom_sleep_window = Some(*win);
                    }
                    if *sleep_now {
                        forced_sleep_cmd = true;
                        self.core.sleep_until_unix = *wake_at_unix;
                        self.core.dream_focus_mode = *dream_focus;
                        self.core.sleep_inertia_secs = 0.0;
                        self.core.slept_due_to_host_idle = false;
                    }
                }
                OrganismEvent::Command(CommandAction::TriggerDreamAnalysis) => {
                    forced_rem_cmd = true;
                }
                OrganismEvent::Command(CommandAction::TriggerWake) => {
                    forced_wake_cmd = true;
                    self.core.sleep_until_unix = None;
                    self.core.dream_focus_mode = false;
                    self.core.slept_due_to_host_idle = false;
                    self.core.host_active_return_secs = 0.0;
                }
                _ => {}
            }
        }

        // 2. Tick all registered gland plugins + sleep architecture + cardiac autonomic plugins
        for plugin in &mut self.plugins {
            plugin.tick(dt_secs, now_unix, events);
        }
        self.sleep_arch.tick(dt_secs, now_unix, events);
        self.cardiac.tick(dt_secs, now_unix, events);

        // 3. Advance core ATP, Eating Timer & Adenosine dynamics modulated by live metabolic burn, sleep stage & efficiency!
        if self.core.sleep_inertia_secs > 0.0 {
            self.core.sleep_inertia_secs = (self.core.sleep_inertia_secs - dt_secs).max(0.0);
        }
        if self.core.eating_secs_remaining > 0.0 {
            self.core.eating_secs_remaining = (self.core.eating_secs_remaining - dt_secs).max(0.0);
        }

        let burn_mult = self.last_snapshot.metabolic_burn_mult.clamp(0.70, 1.45);
        let sleep_eff = self.last_snapshot.sleep_efficiency.clamp(0.45, 0.98);
        let prev_stage = self.sleep_arch.current_stage.as_str();
        let agent_load = self.cardiac.live_agent_load.clamp(0.0, 1.0);
        // Marcora (2009) & Craven (2022): central RPE effort multiplier while awake under sleep loss / mental fatigue
        let rpe_mult = (1.0
            + self.last_snapshot.sleep_drive * 0.45
            + self.interoception.mental_fatigue * 0.40)
            .clamp(1.0, 1.85);

        match self.core.lifecycle_phase {
            LifecyclePhase::ActiveWork => {
                self.core.awake_secs += dt_secs;
                if !user_interacted {
                    self.core.idle_secs += dt_secs;
                }
                // Awake ATP burn scaled by active cognitive/agent workload, BBT/cardiac effort & central RPE
                let drain = (0.0014 + 0.0045 * agent_load) * burn_mult * rpe_mult;
                self.core.stamina = (self.core.stamina - drain * dt_secs).max(0.0);
                self.core.adenosine = (self.core.adenosine + (0.85 / 57600.0) * dt_secs).min(1.0);
                self.core.base_curiosity = (self.core.base_curiosity + 0.0012 * dt_secs).min(0.85);
            }
            LifecyclePhase::IdleBored => {
                self.core.awake_secs += dt_secs;
                self.core.idle_secs += dt_secs;
                // Staying awake NEVER refills ATP to 100% for free!
                // - Active background surfing/studying (`agent_load >= 0.10`) burns ATP scaled by RPE.
                // - Quiet awake daydreaming still incurs gentle basal metabolic drain (~3.1..5.5 ATP/hr),
                //   so a full waking day of surfing/reading visibly drains energy until she eats or sleeps!
                let drain = if agent_load >= 0.10 {
                    (0.0012 + 0.0042 * agent_load) * burn_mult * rpe_mult
                } else {
                    0.00085 * burn_mult * rpe_mult
                };
                self.core.stamina = (self.core.stamina - drain * dt_secs).max(0.0);
                self.core.adenosine = (self.core.adenosine + (0.65 / 57600.0) * dt_secs).min(1.0);
                self.core.base_curiosity = (self.core.base_curiosity + 0.0025 * dt_secs).min(0.95);
            }
            LifecyclePhase::NremConsolidating => {
                self.core.sleep_secs_in_phase += dt_secs;
                // Stage-resolved NREM restoration: N3 slow-wave sleep recharges ATP & washes adenosine fastest!
                let (atp_rate, ad_rate) = match prev_stage {
                    "N3" => (0.20, 0.00072),
                    "N2" => (0.14, 0.00050),
                    _ => (0.09, 0.00032),
                };
                self.core.stamina =
                    (self.core.stamina + atp_rate * sleep_eff * dt_secs).min(self.core.base_stamina_cap);
                self.core.adenosine = (self.core.adenosine - ad_rate * sleep_eff * dt_secs).max(0.25);
                self.core.base_irritability =
                    (self.core.base_irritability - 0.0022 * sleep_eff * dt_secs).max(0.0);
            }
            LifecyclePhase::RemDreaming => {
                self.core.sleep_secs_in_phase += dt_secs;
                // Deep REM clears remaining adenosine completely & performs overnight emotional depotentiation (Goldstein & Walker 2014)
                self.core.stamina =
                    (self.core.stamina + 0.11 * sleep_eff * dt_secs).min(self.core.base_stamina_cap);
                self.core.adenosine = (self.core.adenosine - 0.00075 * sleep_eff * dt_secs).max(0.0);
                self.core.base_irritability =
                    (self.core.base_irritability - 0.0042 * sleep_eff * dt_secs).max(0.0);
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
            cycle_day: 10.0,
            cycle_length_days: 28,
            estradiol_pg_ml: 110.0,
            progesterone_ng_ml: 0.4,
            lh_miu_ml: 6.5,
            fsh_miu_ml: 6.2,
            allopregnanolone_nm: 0.45,
            p4_withdrawal_index: 0.0,
            basal_body_temp_c: 36.42,
            cortisol_ug_dl: 11.5,
            melatonin_pg_ml: 3.5,
            testosterone_ng_dl: 34.0,
            endocrine_behavior_summary: String::new(),
            heart_rate_bpm: self.cardiac.current_hr_bpm,
            resting_hr_bpm: 65.0,
            hrv_rmssd_ms: self.cardiac.current_hrv_ms,
            vagal_tone: 0.62,
            respiratory_rate_bpm: self.cardiac.current_resp_bpm,
            cardiac_state_label: String::new(),
            agent_workload: self.cardiac.live_agent_load,
            active_agent_tasks: self.cardiac.active_agent_tasks,
            agent_workload_label: self.cardiac.agent_workload_label.clone(),
            sleep_stage: self.sleep_arch.current_stage.clone(),
            sleep_depth: 0.0,
            sleep_efficiency: 0.88,
            sleep_debt: self.sleep_arch.sleep_debt,
            sleep_spindle_index: 0.25,
            sleep_fragmentation: 0.10,
            last_sleep_quality: self.sleep_arch.last_sleep_quality,
            sleep_cycles_completed: self.sleep_arch.cycles_completed,
            circadian_local_hour: 10.0,
            metabolic_burn_mult: 1.0,
            cognitive_entropy: 0.58,
            mindset_resilience: 0.72,
            mindset_state: String::new(),
            motion_energy: 0.68,
            voice_speed_mult: 1.0,
            voice_pitch_mult: 1.0,
            speech_style_cue: String::new(),
            blood_glucose_mg_dl: 92.0,
            ghrelin_pg_ml: 380.0,
            glp1_ng_l: 28.0,
            interoceptive_hunger: 0.08,
            gaba_a_receptor_mismatch: 0.0,
            metabolic_state_label: "血糖平稳·舒坦不饿".to_string(),
            shell_coins: self.last_snapshot.shell_coins,
            total_coins_earned: self.last_snapshot.total_coins_earned,
            total_tips_received: self.last_snapshot.total_tips_received,
            owned_keepsakes: self.last_snapshot.owned_keepsakes.clone(),
            recent_purchases: self.last_snapshot.recent_purchases.clone(),
            current_craving_item: self.last_snapshot.current_craving_item.clone(),
            current_craving_reason: self.last_snapshot.current_craving_reason.clone(),
            hungry_begging_active: self.last_snapshot.hungry_begging_active,
            ..ModulatorSnapshot::default()
        };

        if self.core.sleep_inertia_secs > 0.0 {
            snap.irritability = (snap.irritability + 0.35).clamp(0.0, 1.0);
            snap.somatic_tags.push("被吵醒起床气".to_string());
        }

        // 5. Let every GlandPlugin + SleepArchitecturePlugin overlay its modulation
        let pre_mod_stamina = snap.stamina;
        for plugin in &self.plugins {
            plugin.modulate(&mut snap);
        }
        self.sleep_arch.modulate(&mut snap);
        let meal_atp_boost = (snap.stamina - pre_mod_stamina).max(0.0);

        // Re-evaluate ATP against daily physiological stamina_cap AND the awake adenine-nucleotide / RPE envelope:
        // - Dworak et al. (2010, J Neurosci, PMID 20592221): prolonged wake ATP hydrolysis produces adenosine;
        //   true brain ATP surge restoration requires NREM sleep (cannot stay 96/100 at adenosine 0.86!).
        // - Marcora et al. (2009, J Appl Physiol) & Craven et al. (2022, Sports Med):
        //   mental fatigue & late-night sleep loss constrain central deployable endurance.
        self.core.stamina = self.core.stamina.min(snap.stamina_cap);
        if matches!(
            self.core.lifecycle_phase,
            LifecyclePhase::ActiveWork | LifecyclePhase::IdleBored
        ) {
            let ad_excess = ((self.core.adenosine - 0.22) / 0.78).clamp(0.0, 1.0);
            let late_night_frac = (self.sleep_arch.awake_late_night_secs / 14_400.0).clamp(0.0, 1.0);
            let mf_excess = ((self.interoception.mental_fatigue - 0.30) / 0.70).clamp(0.0, 1.0);
            let awake_atp_frac = (1.0
                - ad_excess * 0.36
                - late_night_frac * 0.12
                - mf_excess * 0.16)
                .clamp(0.32, 1.0);
            let awake_envelope = (snap.stamina_cap * awake_atp_frac).clamp(20.0, snap.stamina_cap);
            self.core.stamina = self.core.stamina.min(awake_envelope);
        }
        snap.stamina = (self.core.stamina + meal_atp_boost).min(snap.stamina_cap);
        let low_atp_boost = self.low_atp_sleep_pressure(snap.stamina_cap);
        snap.sleep_drive = snap.sleep_drive.max(low_atp_boost).clamp(0.0, 1.0);

        // Host-Idle Autonomous Sleep (NO fixed clock bedtime!):
        // - When host stops using Mac for >= 8 min (480s), DaFeiYu gets gently drowsy & quiet.
        // - When host leaves Mac idle for >= 15 min (900s), she naturally curls up and falls asleep on her own!
        // - While host stays away, she loops healthy NREM <-> REM dream cycles; when host returns and operates
        //   the Mac for >= 3s, she wakes up naturally & warmly without sleep inertia!
        // Watching / listening together with media actually playing: the host sitting still is
        // NOT "away", and she is busy watching, so neither boredom nor idle-sleep applies.
        let co_watching = self.active_media_mode != "off" && now_unix <= self.listening_music_until_unix;
        let host_idle_secs = if co_watching { 0 } else { self.core.last_user_idle_secs };
        let host_long_idle_drowsy = host_idle_secs >= 480;
        let host_long_idle_sleep = host_idle_secs >= 900 && self.core.eating_secs_remaining <= 0.1;
        if host_long_idle_drowsy && matches!(self.core.lifecycle_phase, LifecyclePhase::ActiveWork | LifecyclePhase::IdleBored) {
            let idle_ramp = (((host_idle_secs - 480) as f32) / 420.0).clamp(0.0, 1.0);
            snap.sleep_drive = (snap.sleep_drive + 0.35 * idle_ramp).clamp(0.0, 1.0);
            if host_idle_secs >= 600 {
                snap.somatic_tags.push("主人离开电脑好一会儿·有点犯困想眯会儿".to_string());
            }
        }

        // Track genuine host return while asleep from Mac inactivity
        let is_currently_asleep = matches!(
            self.core.lifecycle_phase,
            LifecyclePhase::NremConsolidating | LifecyclePhase::RemDreaming
        );
        let mut host_returned_wake = false;
        if is_currently_asleep && self.core.slept_due_to_host_idle {
            if host_idle_secs < 5 {
                self.core.host_active_return_secs += dt_secs;
                if self.core.host_active_return_secs >= 3.0 {
                    host_returned_wake = true;
                }
            } else {
                self.core.host_active_return_secs = 0.0;
            }
        } else {
            self.core.host_active_return_secs = 0.0;
        }

        // 6. State transitions (host-idle natural sleep + two-process exhaustion + explicit sleep/wake — NO fixed bedtime!)
        let sleep_threshold = if snap.on_duty { 0.98 } else { 0.85 };
        let blackout = snap.stamina <= 1.0;

        if forced_wake_cmd || host_returned_wake {
            self.core.lifecycle_phase = LifecyclePhase::ActiveWork;
            self.core.sleep_secs_in_phase = 0.0;
            self.core.sleep_until_unix = None;
            self.core.dream_focus_mode = false;
            self.core.slept_due_to_host_idle = false;
            self.core.host_active_return_secs = 0.0;
            if host_returned_wake {
                snap.somatic_tags.push("主人回到电脑前·自然苏醒".to_string());
            }
        } else if forced_rem_cmd {
            self.core.lifecycle_phase = LifecyclePhase::RemDreaming;
            self.core.sleep_secs_in_phase = 0.0;
        } else if forced_sleep_cmd {
            self.core.lifecycle_phase = LifecyclePhase::NremConsolidating;
            self.core.sleep_secs_in_phase = 0.0;
        } else {
            match self.core.lifecycle_phase {
                LifecyclePhase::ActiveWork | LifecyclePhase::IdleBored => {
                    // Only fall asleep naturally when:
                    // (a) Host left the Mac idle >= 15 min (natural autonomous sleep!), OR
                    // (b) Extreme ATP exhaustion blackout / true adenosine sleep pressure (not fixed clock!).
                    if host_long_idle_sleep {
                        self.core.lifecycle_phase = LifecyclePhase::NremConsolidating;
                        self.core.sleep_secs_in_phase = 0.0;
                        self.core.slept_due_to_host_idle = true;
                        self.core.host_active_return_secs = 0.0;
                        snap.somatic_tags.push("主人长时间未操作电脑·乖乖自己睡着啦".to_string());
                    } else if blackout || (snap.sleep_drive >= sleep_threshold && host_idle_secs >= 120) {
                        self.core.lifecycle_phase = LifecyclePhase::NremConsolidating;
                        self.core.sleep_secs_in_phase = 0.0;
                        self.core.slept_due_to_host_idle = host_idle_secs >= 120;
                    } else if self.core.resumable_dream_pending && self.core.idle_secs > 45.0 && !snap.on_duty {
                        // Resume unfinished dream once host task is finished
                        self.core.lifecycle_phase = LifecyclePhase::RemDreaming;
                        self.core.sleep_secs_in_phase = 0.0;
                        self.core.resumable_dream_pending = false;
                    } else if co_watching {
                        if self.core.lifecycle_phase == LifecyclePhase::IdleBored {
                            self.core.lifecycle_phase = LifecyclePhase::ActiveWork;
                        }
                        self.core.idle_secs = 0.0;
                    } else if self.core.lifecycle_phase == LifecyclePhase::ActiveWork
                        && self.core.idle_secs > 90.0
                    {
                        self.core.lifecycle_phase = LifecyclePhase::IdleBored;
                    }
                }
                LifecyclePhase::NremConsolidating => {
                    // If scheduled wake-up alarm has arrived, wake up right on time!
                    if let Some(wake_ts) = self.core.sleep_until_unix {
                        if now_unix >= wake_ts {
                            self.core.lifecycle_phase = LifecyclePhase::ActiveWork;
                            self.core.awake_secs = 0.0;
                            self.core.sleep_secs_in_phase = 0.0;
                            self.core.sleep_until_unix = None;
                            self.core.dream_focus_mode = false;
                            snap.somatic_tags.push("按约定准点睡醒啦".to_string());
                        }
                    }
                    if self.core.lifecycle_phase == LifecyclePhase::NremConsolidating {
                        // Enforce realistic N1 -> N2 -> N3 dwell; enter REM sooner when host asked for extra dreams ("多做做梦")
                        let min_nrem = if self.core.dream_focus_mode { 150.0 } else { 280.0 };
                        let max_nrem = if self.core.dream_focus_mode { 360.0 } else { 600.0 };
                        if self.core.sleep_secs_in_phase >= max_nrem
                            || (self.core.sleep_secs_in_phase >= min_nrem
                                && self.core.adenosine <= 0.30
                                && self.core.stamina >= snap.stamina_cap * 0.70)
                        {
                            self.core.lifecycle_phase = LifecyclePhase::RemDreaming;
                            self.core.sleep_secs_in_phase = 0.0;
                        }
                    }
                }
                LifecyclePhase::RemDreaming => {
                    let min_rem = if self.core.dream_focus_mode { 240.0 } else { 180.0 };
                    if let Some(wake_ts) = self.core.sleep_until_unix {
                        if now_unix >= wake_ts {
                            self.core.lifecycle_phase = LifecyclePhase::ActiveWork;
                            self.core.awake_secs = 0.0;
                            self.core.sleep_secs_in_phase = 0.0;
                            self.core.resumable_dream_pending = false;
                            self.core.sleep_until_unix = None;
                            self.core.dream_focus_mode = false;
                            snap.somatic_tags.push("按约定准点睡醒啦".to_string());
                        } else if self.core.sleep_secs_in_phase >= min_rem {
                            self.core.lifecycle_phase = LifecyclePhase::NremConsolidating;
                            self.core.sleep_secs_in_phase = 0.0;
                        }
                    } else if self.core.slept_due_to_host_idle && host_idle_secs >= 60 {
                        // Host is STILL away from the computer -> stay asleep looping peaceful NREM <-> REM dream cycles!
                        if self.core.sleep_secs_in_phase >= min_rem {
                            self.core.lifecycle_phase = LifecyclePhase::NremConsolidating;
                            self.core.sleep_secs_in_phase = 0.0;
                        }
                    } else if self.core.sleep_secs_in_phase >= min_rem
                        && self.core.adenosine <= 0.02
                        && self.core.stamina >= snap.stamina_cap * 0.92
                    {
                        self.core.lifecycle_phase = LifecyclePhase::ActiveWork;
                        self.core.awake_secs = 0.0;
                        self.core.sleep_secs_in_phase = 0.0;
                        self.core.resumable_dream_pending = false;
                        self.core.slept_due_to_host_idle = false;
                    }
                }
            }
        }

        if matches!(
            self.core.lifecycle_phase,
            LifecyclePhase::NremConsolidating | LifecyclePhase::RemDreaming
        ) {
            if self.core.slept_due_to_host_idle {
                snap.somatic_tags.push("主人离开电脑·安心自睡循环梦境中".to_string());
            }
            if let Some(wake_ts) = self.core.sleep_until_unix {
                let dt = Local
                    .timestamp_opt(wake_ts as i64, 0)
                    .single()
                    .unwrap_or_else(Local::now);
                snap.somatic_tags.push(format!(
                    "按约定安睡至 {:02}:{:02}",
                    dt.hour(),
                    dt.minute()
                ));
            }
            if self.core.dream_focus_mode {
                snap.somatic_tags.push("多梦模式·循环REM梦境中".to_string());
            }
        }

        snap.lifecycle_phase = self.core.lifecycle_phase;

        // 7. Post-lifecycle fine-grained sleep-stage sync (N1/N2/N3/REM) + Cardiac Autonomic step (HR/HRV/Resp)!
        self.sleep_arch.post_lifecycle_sync(dt_secs, &mut snap);
        self.cardiac.step_cardiac_physiology(dt_secs, &mut snap);

        // 7b. Step Digital Life Interoception (endorphin, adrenaline, mental fatigue, discomfort, social saturation, safety, expression)
        //     & 4th-timescale lived_days clock!
        self.personality.lived_days += dt_secs / 86_400.0;
        let is_asleep = matches!(
            snap.lifecycle_phase,
            LifecyclePhase::NremConsolidating | LifecyclePhase::RemDreaming
        );
        let is_idle = snap.lifecycle_phase == LifecyclePhase::IdleBored;
        let has_warmth = snap.somatic_tags.iter().any(|t| t.contains("暖呼呼"));
        self.interoception.step(
            dt_secs,
            &self.genome,
            is_asleep,
            is_idle,
            snap.agent_workload,
            snap.cycle_day,
            snap.p4_withdrawal_index,
            snap.cortisol_stress,
            snap.oxytocin_bond,
            snap.vagal_tone,
            has_warmth,
            self.relationship_trust,
        );
        snap.endorphin = self.interoception.endorphin;
        snap.adrenaline = self.interoception.adrenaline;
        snap.mental_fatigue = self.interoception.mental_fatigue;
        snap.discomfort = self.interoception.discomfort;
        snap.social_saturation = self.interoception.social_saturation;
        snap.felt_safety = self.interoception.felt_safety;
        snap.expression_drive = self.interoception.expression_drive;
        snap.genome_summary = self.genome.summary_zh();
        if snap.personality_summary.is_empty() {
            snap.personality_summary = self.personality.summary_zh();
        }

        // 7c. Live Music / Video Co-Presence Neuroscience Coupling (Salimpoor 2011; Koelsch 2014; Bernardi 2006):
        //     ONLY engages when DaFeiYu has actively chosen (or been invited) to co-listen / co-watch!
        if !is_asleep && now_unix <= self.listening_music_until_unix {
            if self.active_media_mode == "music" && self.listening_music_energy > 0.05 {
                let e = self.listening_music_energy;
                snap.dopamine_seeking = (snap.dopamine_seeking + 0.055 * e + 0.025).clamp(0.0, 1.0);
                snap.serotonin_serenity = (snap.serotonin_serenity + 0.035).clamp(0.0, 1.0);
                snap.cortisol_stress = (snap.cortisol_stress - 0.045).clamp(0.0, 1.0);
                if self.listening_music_bpm >= 106.0 {
                    snap.heart_rate_bpm = (snap.heart_rate_bpm + 2.8 * e).clamp(48.0, 132.0);
                    snap.somatic_tags.push("正在听歌踩拍 🎵".to_string());
                } else {
                    snap.vagal_tone = (snap.vagal_tone + 0.035).clamp(0.10, 0.98);
                    snap.somatic_tags.push("戴耳机听歌放松 🎧".to_string());
                }
            } else if self.active_media_mode == "video" {
                snap.oxytocin_bond = (snap.oxytocin_bond + 0.035).clamp(0.0, 1.0);
                snap.serotonin_serenity = (snap.serotonin_serenity + 0.025).clamp(0.0, 1.0);
                snap.cortisol_stress = (snap.cortisol_stress - 0.030).clamp(0.0, 1.0);
                snap.somatic_tags.push("一起看视频中 🍿".to_string());
            }
        }

        // 8. Unified Whole-Body Coupling: Stamina × Cognitive Entropy × Mindset × Animation × Speech/Voice!
        apply_whole_body_coupling(&mut snap, &self.interoception, &self.personality);

        // 9. Compute dynamic cognitive budget (max_react_steps: 5 ..= 35) coupled with stamina, mindset & sleep debt
        let stamina_ratio = (snap.stamina / snap.stamina_cap.max(1.0)).clamp(0.0, 1.0);
        let raw_steps = 8.0
            + 25.0 * stamina_ratio
            + 4.0 * snap.mindset_resilience
            - 9.0 * snap.irritability
            - 7.0 * snap.cortisol_stress
            - 5.0 * snap.sleep_debt;
        snap.max_react_steps = (raw_steps.round() as isize).clamp(5, 35) as usize;

        // 10. Somatic tags & avatar pose hint
        if stamina_ratio < 0.20 {
            snap.somatic_tags.push("眼皮打架体力见底".to_string());
        } else if stamina_ratio > 0.80
            && snap.cortisol_stress < 0.25
            && snap.sleep_debt < 0.30
            && snap.sleep_drive < 0.58
            && snap.mental_fatigue < 0.55
            && snap.sleep_stage == "Wake"
        {
            snap.somatic_tags.push("元气满满".to_string());
        }

        snap.avatar_pose_hint = resolve_physiological_avatar_pose(
            &snap,
            stamina_ratio,
            self.core.eating_secs_remaining,
            &self.core.last_eaten_item,
        );
        if snap.avatar_pose_hint.starts_with("eating:") {
            snap.somatic_tags.push("正在津津有味吃东西".to_string());
        }

        // Refresh cohesive neuroendocrine + cardiac + sleep summary after all couplings settle
        snap.endocrine_behavior_summary = build_endocrine_behavior_summary(&snap);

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
        map.insert(self.sleep_arch.id().to_string(), self.sleep_arch.export_state());
        map.insert(self.cardiac.id().to_string(), self.cardiac.export_state());
        map.insert(
            "bio_genome".to_string(),
            serde_json::to_value(&self.genome).unwrap_or_default(),
        );
        map.insert(
            "interoception".to_string(),
            serde_json::to_value(&self.interoception).unwrap_or_default(),
        );
        map.insert(
            "slow_personality".to_string(),
            serde_json::to_value(&self.personality).unwrap_or_default(),
        );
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
        if let Some(st) = glands.get(self.sleep_arch.id()) {
            self.sleep_arch.import_state(st.clone());
        }
        if let Some(st) = glands.get(self.cardiac.id()) {
            self.cardiac.import_state(st.clone());
        }
        if let Some(st) = glands.get("bio_genome") {
            if let Ok(g) = serde_json::from_value::<BioGenome>(st.clone()) {
                self.genome = g;
            }
        }
        if let Some(st) = glands.get("interoception") {
            if let Ok(i) = serde_json::from_value::<InteroceptionState>(st.clone()) {
                self.interoception = i;
            }
        }
        if let Some(st) = glands.get("slow_personality") {
            if let Ok(pt) = serde_json::from_value::<SlowPersonalityTraits>(st.clone()) {
                self.personality = pt;
            }
        }
    }
}

/// Unified Whole-Body Coupling Pass (Endocrine v3.0):
/// Connects Hormones (E2/P4/ALLO/Cortisol/Melatonin/Testosterone/Oxytocin) × Heartbeat/HRV × Sleep Architecture
/// directly into Stamina metabolic burn, Cognitive Exploration Entropy, Mindset Resilience, 60Hz Motion Energy,
/// Speaking Style, and TTS Voice Prosody!
fn apply_whole_body_coupling(
    snap: &mut ModulatorSnapshot,
    intero: &InteroceptionState,
    traits: &SlowPersonalityTraits,
) {
    let stamina_ratio = (snap.stamina / snap.stamina_cap.max(1.0)).clamp(0.0, 1.0);
    let e2_norm = ((snap.estradiol_pg_ml - 40.0) / 270.0).clamp(0.0, 1.0);
    let p4_norm = (snap.progesterone_ng_ml / 16.0).clamp(0.0, 1.0);
    let allo_calm = ((snap.allopregnanolone_nm - 1.5).max(0.0) / 2.7).clamp(0.0, 1.0)
        * (1.0 - snap.p4_withdrawal_index);
    let t_norm = ((snap.testosterone_ng_dl - 22.0) / 36.0).clamp(0.0, 1.0);
    let mel_norm = ((snap.melatonin_pg_ml - 4.0) / 60.0).clamp(0.0, 1.0);

    // 1. Re-evaluate Lövheim 3D Affect after sleep-debt, REM therapy & vagal modulation settled monoamines
    let s = snap.serotonin_serenity >= 0.50;
    let d = snap.dopamine_seeking >= 0.52;
    let n = snap.noradrenaline_arousal >= 0.50;
    snap.lovheim_affect = match (s, d, n) {
        (true, true, false) => "愉悦与沉浸 (Joy / Flow)",
        (true, true, true) => "高度好奇与兴奋 (Interest / SEEKING)",
        (true, false, false) => "安宁与独立自洽 (Serene Autonomy)",
        (true, false, true) => "警觉审视 (Surprised / Alert)",
        (false, true, true) => "焦躁抗拒 (Frustrated / Grumpy)",
        (false, true, false) => "执拗不服输 (Stubborn Drive)",
        (false, false, true) => "过载紧张 (Overloaded / Anxious)",
        (false, false, false) => "低能量倦怠 (Low-Mood Fatigue)",
    }
    .to_string();

    // 2. Metabolic ATP Burn Rate Multiplier (luteal BBT thermogenesis + cardiac sympathetic work + agent load vs sleep conservation)
    let bbt_bmr = 1.0 + ((snap.basal_body_temp_c - 36.38).max(0.0) / 0.42) * 0.12;
    let hr_effort = ((snap.heart_rate_bpm - snap.resting_hr_bpm).max(0.0) / 48.0) * 0.28;
    let load_effort = snap.agent_workload * 0.18;
    let stage_metabolic = match snap.sleep_stage.as_str() {
        "N3" => 0.70,
        "N1" | "N2" => 0.80,
        "REM" => 0.92,
        "Drowsy" => 0.90,
        _ => 1.0,
    };
    snap.metabolic_burn_mult = ((bbt_bmr + hr_effort + load_effort) * stage_metabolic).clamp(0.70, 1.55);

    // 3. Neurovisceral Mindset Resilience & Mindset State (Thayer & Lane 2009; Goldstein & Walker 2014)
    let resilience = (0.34 * snap.vagal_tone
        + 0.28 * snap.serotonin_serenity
        + 0.16 * snap.oxytocin_bond
        + 0.14 * snap.last_sleep_quality
        + 0.10 * e2_norm
        + 0.05 * allo_calm
        - 0.26 * snap.cortisol_stress
        - 0.20 * snap.sleep_debt
        - 0.16 * snap.p4_withdrawal_index
        - 0.14 * (snap.interoceptive_hunger - 0.30).max(0.0)
        - if snap.sleep_inertia_secs > 0 { 0.18 } else { 0.0 })
    .clamp(0.08, 0.98);
    snap.mindset_resilience = resilience;

    snap.mindset_state = match snap.sleep_stage.as_str() {
        "N3" => "慢波深眠·身心静谧修复",
        "REM" => "梦境漫游·潜意识情绪重整",
        "N1" | "N2" => "轻眠安稳·记忆纺锤整理",
        _ if snap.sleep_inertia_secs > 0 => "起床气迷糊·防御略高",
        _ if snap.cortisol_stress >= 0.48 || (snap.vagal_tone < 0.32 && snap.irritability > 0.42) => {
            "紧绷防御·交感专注过载"
        }
        _ if snap.p4_withdrawal_index >= 0.35 || snap.discomfort >= 0.42 => {
            "体感微倦偏敏感·需要柔和节奏"
        }
        _ if stamina_ratio < 0.25 || snap.sleep_debt >= 0.48 => {
            "体力低电量·慢半拍节能"
        }
        _ if snap.sleep_stage == "Drowsy" || snap.sleep_drive >= 0.68 || snap.melatonin_pg_ml >= 24.0 => {
            if snap.circadian_local_hour >= 22.5 || snap.circadian_local_hour < 6.0 {
                "夜深犯困·眼皮打架慢半拍"
            } else {
                "犯困打盹·脑子慢半拍"
            }
        }
        _ if snap.mental_fatigue >= 0.72 => {
            "用脑过度·脑子发木歇会儿"
        }
        _ if e2_norm >= 0.65 && resilience >= 0.60 => "明朗自信·灵感火花四溅",
        _ if allo_calm >= 0.35 && snap.felt_safety >= 0.65 => "松弛温润·安宁慢聊",
        _ if resilience >= 0.66 && snap.dopamine_seeking >= 0.56 => "通透松弛·高弹性探索心流",
        _ => "平稳自洽·好奇在线",
    }
    .to_string();

    // 4. Cognitive Exploration Entropy (Aston-Jones & Cohen 2005 LC-NE × Thayer & Lane HRV flexibility × E2/DA × REM)
    // High E2 + high DA + flexible HRV + low stress -> expansive exploration; High cortisol/fatigue -> narrow exploitation;
    // REM dreaming -> hyper-associative dream entropy surge!
    let awake_entropy = (0.24
        + 0.24 * snap.dopamine_seeking
        + 0.19 * snap.vagal_tone
        + 0.15 * e2_norm
        + 0.14 * snap.autonomy_drive
        + 0.08 * t_norm * (1.0 - snap.cortisol_stress)
        + 0.08 * stamina_ratio
        - 0.26 * snap.cortisol_stress
        - 0.20 * snap.sleep_debt
        - 0.16 * snap.sleep_drive
        - 0.10 * snap.p4_withdrawal_index)
        .clamp(0.14, 0.94);

    snap.cognitive_entropy = match snap.sleep_stage.as_str() {
        "REM" => (awake_entropy + 0.34).clamp(0.78, 0.96),
        "N3" => 0.10,
        "N2" => 0.18,
        "N1" => 0.26,
        _ => awake_entropy,
    };

    // Couple cognitive entropy smoothly into curiosity_drive when awake
    if matches!(snap.sleep_stage.as_str(), "Wake" | "Drowsy") {
        snap.curiosity_drive =
            (snap.curiosity_drive * 0.72 + snap.cognitive_entropy * 0.28).clamp(0.05, 1.0);
    }

    // 5. 60Hz Animation Kinetic Energy Multiplier (drives bounce amplitude, tilt & pose shift tempo in Swift!)
    let hr_kinetic = ((snap.heart_rate_bpm - 62.0) / 36.0).clamp(-0.22, 0.38);
    snap.motion_energy = match snap.sleep_stage.as_str() {
        "N3" => 0.22,
        "N2" => 0.28,
        "N1" => 0.34,
        "REM" => 0.52,
        _ => (0.40
            + 0.44 * stamina_ratio
            + 0.18 * e2_norm
            + 0.16 * snap.cognitive_entropy
            + 0.10 * hr_kinetic
            - 0.24 * snap.sleep_drive
            - 0.16 * snap.sleep_debt
            - 0.10 * allo_calm
            - if snap.hormone_phase == "menstrual" { 0.12 } else { 0.0 })
            .clamp(0.24, 1.32),
    };

    // 6. Speaking Prosody (TTS speed & pitch) & Natural Speech Style Cue!
    // Periovulatory E2 subtle vocal pitch lift (Bryant & Haselton 2009 Biol Lett) + autonomic arousal cadence
    let speed_raw = 1.00
        + 0.055 * e2_norm
        + 0.035 * (snap.dopamine_seeking - 0.55)
        + 0.045 * snap.cortisol_stress
        + 0.035 * ((snap.heart_rate_bpm - 72.0) / 30.0).clamp(-0.3, 0.8)
        - 0.085 * mel_norm
        - 0.075 * snap.sleep_drive
        - 0.055 * snap.sleep_debt
        - 0.040 * allo_calm
        - if snap.hormone_phase == "menstrual" { 0.045 } else { 0.0 }
        - if snap.sleep_inertia_secs > 0 { 0.06 } else { 0.0 };
    snap.voice_speed_mult = speed_raw.clamp(0.86, 1.14);

    let pitch_raw = 1.00
        + 0.038 * e2_norm
        + 0.018 * (snap.oxytocin_bond - 0.50).max(0.0)
        + 0.014 * (snap.dopamine_seeking - 0.55).max(0.0)
        - 0.024 * p4_norm
        - 0.032 * mel_norm
        - 0.025 * snap.sleep_debt
        - 0.022 * snap.irritability;
    snap.voice_pitch_mult = pitch_raw.clamp(0.94, 1.07);

    // Compute dominant intrinsic motivation for live HUD / brain awareness (zero LLM cost)
    let rest_score = (snap.sleep_drive * 0.50
        + (1.0 - stamina_ratio) * 0.25
        + intero.mental_fatigue * 0.25
        + snap.sleep_debt * 0.20)
        .clamp(0.0, 1.0);
    let attach_score = (snap.social_longing * 0.55 + snap.oxytocin_bond * 0.35
        - intero.social_saturation * 0.45)
        .clamp(0.0, 1.0);
    let expr_score = (intero.expression_drive * 0.65 + snap.cognitive_entropy * 0.20).clamp(0.0, 1.0);
    let curios_score = (snap.curiosity_drive * 0.60 + snap.dopamine_seeking * 0.40).clamp(0.0, 1.0);
    let auton_score = snap.autonomy_drive.clamp(0.0, 1.0);
    snap.dominant_motivation = [
        ("rest", rest_score),
        ("curiosity", curios_score),
        ("attachment", attach_score),
        ("expression", expr_score),
        ("autonomy", auton_score),
    ]
    .into_iter()
    .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
    .map(|(k, _)| k.to_string())
    .unwrap_or_else(|| "curiosity".to_string());

    // Mechanism-grounded, non-stereotyped speech style cue driven by interoception + neuromodulators + personality
    let mut cue = build_interoceptive_speech_cue(
        stamina_ratio,
        snap.sleep_inertia_secs,
        snap.sleep_drive,
        snap.sleep_debt,
        snap.cortisol_stress,
        snap.vagal_tone,
        snap.cognitive_entropy,
        snap.dopamine_seeking,
        snap.oxytocin_bond,
        intero,
        traits,
    );
    if snap.interoceptive_hunger >= 0.55 {
        cue.push_str("；肚子咕咕叫带一点饿怒小委屈，可能会顺口惦记小卖部美食或贝壳币");
    }
    snap.speech_style_cue = cue;
}

/// Resolves DaFeiYu's physiological baseline `avatar_pose_hint` consistently across ALL awake phases
/// (`ActiveWork` AND `IdleBored`) so genuine tiredness, drowsiness, mental fatigue, stress, discomfort,
/// or hunger are NEVER masked by `IdleBored -> surfing_idle`!
pub(crate) fn resolve_physiological_avatar_pose(
    snap: &ModulatorSnapshot,
    stamina_ratio: f32,
    eating_secs_remaining: f32,
    last_eaten_item: &str,
) -> String {
    match snap.lifecycle_phase {
        LifecyclePhase::NremConsolidating => "sleeping_nrem".to_string(),
        LifecyclePhase::RemDreaming => "dreaming_rem".to_string(),
        _ if eating_secs_remaining > 0.1 && !last_eaten_item.is_empty() => {
            format!("eating:{last_eaten_item}")
        }
        _ => {
            if snap.cortisol_stress > 0.55 {
                "stressed_overtime".to_string()
            } else if snap.irritability > 0.45 {
                "grumpy_tired".to_string()
            } else if snap.sleep_stage == "Drowsy"
                || snap.sleep_drive >= 0.62
                || stamina_ratio < 0.25
            {
                "drowsy_blinking".to_string()
            } else if snap.mental_fatigue >= 0.65 || snap.sleep_debt >= 0.45 {
                "fatigued_low_battery".to_string()
            } else if snap.discomfort >= 0.30 {
                "discomfort_cozy".to_string()
            } else if snap.interoceptive_hunger >= 0.36 || snap.hungry_begging_active {
                "hungry_craving".to_string()
            } else if snap.lifecycle_phase == LifecyclePhase::IdleBored {
                if snap.curiosity_drive > 0.55 && snap.cognitive_entropy > 0.45 {
                    "surfing_idle".to_string()
                } else {
                    "idle_daydream".to_string()
                }
            } else {
                "active_happy".to_string()
            }
        }
    }
}

#[cfg(test)]
mod pose_tests {
    use super::*;

    #[test]
    fn idle_bored_never_masks_drowsy_or_mental_fatigue_with_surfing_idle() {
        let mut snap = ModulatorSnapshot::default();
        snap.lifecycle_phase = LifecyclePhase::IdleBored;
        snap.curiosity_drive = 0.85;
        snap.cognitive_entropy = 0.72;
        snap.sleep_stage = "Drowsy".to_string();
        snap.sleep_drive = 0.70;
        snap.mental_fatigue = 0.80;

        let pose_drowsy = resolve_physiological_avatar_pose(&snap, 0.92, 0.0, "");
        assert_eq!(pose_drowsy, "drowsy_blinking");

        // Even while Wake, high mental_fatigue (>= 0.65) shows low-battery fatigued pose instead of surfing_idle
        snap.sleep_stage = "Wake".to_string();
        snap.sleep_drive = 0.35;
        let pose_fatigued = resolve_physiological_avatar_pose(&snap, 0.90, 0.0, "");
        assert_eq!(pose_fatigued, "fatigued_low_battery");

        // Once rested & energized, IdleBored + high curiosity naturally returns surfing_idle
        snap.mental_fatigue = 0.15;
        let pose_fresh = resolve_physiological_avatar_pose(&snap, 0.90, 0.0, "");
        assert_eq!(pose_fresh, "surfing_idle");
    }

    #[test]
    fn awake_surfing_drains_atp_and_does_not_free_recharge_while_awake() {
        let cfg = pet_spine::PetConfig::default();
        let mut engine = EndocrineEngine::from_config(&cfg);
        let now = 1_700_000_000_u64;
        engine.core.lifecycle_phase = LifecyclePhase::IdleBored;
        engine.core.stamina = 90.0;
        let start_atp = engine.core.stamina;

        // Simulate 1 hour of awake IdleBored with periodic background surfing load (0.35)
        let mut t = now;
        for _ in 0..60 {
            t += 60;
            let _ = engine.tick(
                60.0,
                t,
                &[OrganismEvent::AgentWorkloadSample {
                    load: 0.35,
                    active_tasks: 1,
                    label: "无头浏览器静默冲浪".to_string(),
                }],
            );
        }
        assert!(
            engine.core.stamina < start_atp - 6.0,
            "Awake surfing/studying must visibly drain ATP instead of free-recharging (start={start_atp}, now={})",
            engine.core.stamina
        );
    }

    #[test]
    fn full_atp_late_night_drowsy_reports_sleepy_mindset_not_low_battery_or_full_vigor() {
        let mut snap = ModulatorSnapshot::default();
        snap.stamina = 98.0;
        snap.stamina_cap = 100.0;
        snap.sleep_stage = "Drowsy".to_string();
        snap.sleep_drive = 0.88;
        snap.melatonin_pg_ml = 42.0;
        snap.circadian_local_hour = 3.7;
        snap.sleep_debt = 0.12;
        let intero = InteroceptionState {
            mental_fatigue: 0.35,
            ..InteroceptionState::default()
        };
        apply_whole_body_coupling(&mut snap, &intero, &SlowPersonalityTraits::default());
        assert!(
            snap.mindset_state.contains("夜深犯困"),
            "Expected late-night drowsy mindset with full ATP, got: {}",
            snap.mindset_state
        );
    }

    #[test]
    fn dworak_2010_adenosine_and_late_night_constrain_awake_atp_until_nrem_sleep_restores() {
        let cfg = pet_spine::PetConfig::default();
        let mut engine = EndocrineEngine::from_config(&cfg);
        let now = 1_700_000_000_u64;
        engine.core.lifecycle_phase = LifecyclePhase::IdleBored;
        engine.core.stamina = 98.0;
        engine.core.adenosine = 0.87;
        engine.sleep_arch.awake_late_night_secs = 6000.0;
        engine.interoception.mental_fatigue = 0.55;

        let snap_awake = engine.tick(1.0, now, &[]);
        assert!(
            snap_awake.stamina < 68.0,
            "Dworak (2010) + Marcora (2009): high adenosine (0.87) + late-night wakefulness must constrain awake ATP well below 96 (got {:.1}/{:.1})",
            snap_awake.stamina,
            snap_awake.stamina_cap
        );

        // Entering NREM/REM sleep clears adenosine and triggers Dworak (2010) ATP surge back upward!
        let _ = engine.tick(
            1.0,
            now + 1,
            &[OrganismEvent::Command(CommandAction::TriggerSleep)],
        );
        let mut snap_sleep = snap_awake.clone();
        for i in 1..=25 {
            snap_sleep = engine.tick(30.0, now + 1 + i * 30, &[]);
        }
        assert!(
            snap_sleep.stamina > snap_awake.stamina + 20.0,
            "NREM sleep must restore brain ATP surge (awake={:.1} -> after sleep={:.1})",
            snap_awake.stamina,
            snap_sleep.stamina
        );
    }

    #[test]
    fn marcora_2009_and_craven_2022_mental_fatigue_and_sleep_drive_amplify_rpe_atp_cost() {
        let cfg = pet_spine::PetConfig::default();
        let now = 1_700_000_000_u64;

        let mut fresh = EndocrineEngine::from_config(&cfg);
        fresh.core.stamina = 80.0;
        fresh.core.adenosine = 0.05;
        fresh.interoception.mental_fatigue = 0.10;
        fresh.last_snapshot.sleep_drive = 0.10;
        let s_fresh = fresh.tick(
            1.0,
            now,
            &[OrganismEvent::MetabolicBill {
                source_limb: "llm:test".to_string(),
                stamina_spent: 4.0,
                tokens_used: 1000,
                success: true,
                duration_ms: 500,
            }],
        );
        let cost_fresh = 80.0 - s_fresh.stamina;

        let mut fatigued = EndocrineEngine::from_config(&cfg);
        fatigued.core.stamina = 55.0; // already inside envelope so only RPE bill difference is measured
        fatigued.core.adenosine = 0.70;
        fatigued.interoception.mental_fatigue = 0.80;
        fatigued.last_snapshot.sleep_drive = 0.75;
        let s_fatigued = fatigued.tick(
            1.0,
            now,
            &[OrganismEvent::MetabolicBill {
                source_limb: "llm:test".to_string(),
                stamina_spent: 4.0,
                tokens_used: 1000,
                success: true,
                duration_ms: 500,
            }],
        );
        let cost_fatigued = 55.0 - s_fatigued.stamina;

        assert!(
            cost_fatigued > cost_fresh * 1.45,
            "Marcora (2009) & Craven (2022): fatigued/sleepy RPE must amplify task ATP cost (fresh={cost_fresh:.2} vs fatigued={cost_fatigued:.2})"
        );
    }

    #[test]
    fn music_listening_only_couples_when_companion_mode_active() {
        let cfg = pet_spine::PetConfig::default();
        let mut engine = EndocrineEngine::from_config(&cfg);
        let now = 1_700_000_000_u64;
        let base = engine.tick(1.0, now, &[]);

        // 1. Passive background audio while mode == "off" must NOT hijack physiology or force groove tags!
        let passive = engine.tick(
            1.0,
            now + 1,
            &[OrganismEvent::AudioListening {
                playing: true,
                source_app: "Safari · Suno".to_string(),
                track_title: "Midnight Whale Disco".to_string(),
                bpm: 124.0,
                energy: 0.72,
                bass_energy: 0.65,
                mid_energy: 0.50,
                treble_energy: 0.44,
                vibe_label: "动感舞曲/强低音鼓点".to_string(),
                is_video_context: false,
                lyrics_snippet: String::new(),
            }],
        );
        assert!(
            !passive.somatic_tags.iter().any(|t| t.contains("正在听歌踩拍")),
            "Passive audio must not force groove tag when DaFeiYu chose not to join"
        );

        // 2. Once DaFeiYu joins Music co-presence (invited or autonomous), full neuroscience coupling engages!
        let disco = engine.tick(
            1.0,
            now + 2,
            &[
                OrganismEvent::MediaCompanionChanged {
                    mode: "music".to_string(),
                    invited_by_host: true,
                },
                OrganismEvent::AudioListening {
                    playing: true,
                    source_app: "Safari · Suno".to_string(),
                    track_title: "Midnight Whale Disco".to_string(),
                    bpm: 124.0,
                    energy: 0.72,
                    bass_energy: 0.65,
                    mid_energy: 0.50,
                    treble_energy: 0.44,
                    vibe_label: "动感舞曲/强低音鼓点".to_string(),
                    is_video_context: false,
                    lyrics_snippet: String::new(),
                },
            ],
        );
        assert!(disco.dopamine_seeking > base.dopamine_seeking);
        assert!(disco.endorphin > base.endorphin);
        assert!(disco.somatic_tags.iter().any(|t| t.contains("正在听歌踩拍")));
    }
}
