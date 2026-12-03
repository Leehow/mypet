use pet_spine::{CommandAction, GlandPlugin, LifecyclePhase, ModulatorSnapshot, OrganismEvent};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// Reference hormonal & circadian sleep-architecture modulation profile for a given cycle day
/// (`d` in `[1.0, 29.0)`) and local circadian hour (`h` in `[0.0, 24.0)`).
///
/// Grounded in peer-reviewed sleep & neuroendocrinology literature:
/// - **Borbély (2022) *J Sleep Res***: Two-Process model (Process S adenosine × Process C circadian melatonin gate)
/// - **Cajochen et al. (2003) *J Neuroendocrinol***: Melatonin-driven distal heat loss & core-temp drop enabling sleep onset
/// - **Baker & Lee (2018/2022) *Sleep Med Clin***: Mid-luteal P4/Allopregnanolone elevates N2 sleep spindle density
///   (14-15 Hz sigma power) while thermogenic BBT (+0.4°C) slightly reduces REM ratio; late-luteal P4 withdrawal
///   & menstrual prostaglandins increase sleep fragmentation and reduce subjective/objective sleep efficiency
/// - **Buckley & Schatzberg (2005) *J Clin Endocrinol Metab***: HPA axis (CRH/Cortisol) suppresses deep N3 SWS
///   and induces hyperarousal micro-awakenings
/// - **Goldstein & Walker (2014) *Annu Rev Clin Psychol***: REM sleep ("overnight therapy") depotentiates amygdala
///   emotional reactivity and restores next-day prefrontal affect regulation
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SleepCycleBaseline {
    /// Expected N2 sleep spindle density index (0.0..=1.0)
    pub spindle_density: f32,
    /// Baseline hormone-driven sleep fragmentation risk (0.0..=1.0)
    pub hormonal_fragmentation: f32,
    /// Expected REM proportion bias relative to follicular baseline (~0.80..=1.06)
    pub rem_ratio_mult: f32,
    /// Thermoregulatory sleep-onset ease (0.0..=1.0; higher when nocturnal melatonin is high & BBT is not elevated)
    pub circadian_sleep_gate: f32,
}

#[inline]
fn circular_hour_diff(a: f32, b: f32) -> f32 {
    let mut d = (a - b).abs();
    if d > 12.0 {
        d = 24.0 - d;
    }
    d
}

/// Evaluates continuous hormonal + circadian sleep-architecture parameters matching Swift Dashboard curves 1:1.
pub fn evaluate_sleep_cycle_baseline(
    canonical_day: f32,
    local_hour: f32,
    progesterone_ng_ml: f32,
    allopregnanolone_nm: f32,
    p4_withdrawal_index: f32,
    basal_body_temp_c: f32,
    melatonin_pg_ml: f32,
) -> SleepCycleBaseline {
    let d = canonical_day.clamp(1.0, 28.95);
    let h = local_hour.rem_euclid(24.0);

    // 1. Mid-luteal P4/ALLO GABA-A enhancement of N2 sleep spindles (Baker & Lee 2018/2022)
    let allo_norm = ((allopregnanolone_nm - 0.35) / 3.8).clamp(0.0, 1.0);
    let p4_norm = (progesterone_ng_ml / 16.0).clamp(0.0, 1.0);
    let spindle_density =
        (0.32 + 0.42 * allo_norm * (1.0 - 0.55 * p4_withdrawal_index) + 0.14 * p4_norm)
            .clamp(0.20, 0.96);

    // 2. Menstrual cramps (D1..D4) + Late-luteal P4/ALLO withdrawal (D24..D28) elevate fragmentation
    let menstrual_discomfort = if d <= 4.8 {
        0.22 * (PI * ((d - 1.0).max(0.0) / 3.8).clamp(0.0, 1.0)).sin().max(0.35)
    } else {
        0.0
    };
    let bbt_drag = ((basal_body_temp_c - 36.45).max(0.0) / 0.40).clamp(0.0, 1.0) * 0.12;
    let hormonal_fragmentation =
        (0.07 + 0.34 * p4_withdrawal_index + menstrual_discomfort + bbt_drag).clamp(0.05, 0.72);

    // 3. Thermogenic luteal BBT slightly trims REM fraction (~-15% at peak luteal; Baker & Driver 2007)
    let rem_ratio_mult = (1.03 - 0.17 * p4_norm - 0.08 * p4_withdrawal_index).clamp(0.76, 1.06);

    // 4. Circadian sleep-onset gate: Pineal melatonin peak (02:30) + post-lunch dip (14:00) minus BBT heat blunting
    let mel_norm = ((melatonin_pg_ml - 3.0) / 62.0).clamp(0.0, 1.0);
    let dh_night = circular_hour_diff(h, 2.5);
    let dh_siesta = circular_hour_diff(h, 14.2);
    let circadian_wave = 0.72 * (-(dh_night * dh_night) / 10.5).exp()
        + 0.22 * (-(dh_siesta * dh_siesta) / 3.8).exp();
    let circadian_sleep_gate =
        (0.08 + 0.52 * mel_norm + 0.40 * circadian_wave - 0.08 * bbt_drag).clamp(0.02, 0.98);

    SleepCycleBaseline {
        spindle_density,
        hormonal_fragmentation,
        rem_ratio_mult,
        circadian_sleep_gate,
    }
}

/// Fine-grained Circadian × Hormonal Sleep Architecture Plugin (`N1 / N2 / N3 SWS / REM` + Sleep Debt & Overnight Therapy).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SleepArchitecturePlugin {
    /// Current tracked sleep stage: "Wake" | "Drowsy" | "N1" | "N2" | "N3" | "REM"
    pub current_stage: String,
    /// Seconds elapsed inside the current NREM or REM sleep bout
    pub sleep_bout_secs: f32,
    /// Accumulated homeostatic sleep debt (0.0..=1.0)
    pub sleep_debt: f32,
    /// Quality score of the most recent completed sleep session (0.0..=1.0)
    pub last_sleep_quality: f32,
    /// Number of completed NREM -> REM ultradian cycles in current/recent sleep session
    pub cycles_completed: u32,
    /// Running weighted quality accumulator during active sleep
    pub active_quality_sum: f32,
    pub active_quality_secs: f32,
    /// Post-REM affective recalibration glow (Goldstein & Walker 2014 overnight therapy; decays over ~3h)
    pub rem_therapy_buffer: f32,
    /// Tracks whether the previous tick was asleep so transitions can settle quality cleanly
    pub was_asleep: bool,
    pub was_in_rem: bool,
    /// Last observed local hour & melatonin for nocturnal debt accumulation when staying up late
    pub awake_late_night_secs: f32,
}

impl Default for SleepArchitecturePlugin {
    fn default() -> Self {
        Self {
            current_stage: "Wake".to_string(),
            sleep_bout_secs: 0.0,
            sleep_debt: 0.08,
            last_sleep_quality: 0.84,
            cycles_completed: 0,
            active_quality_sum: 0.0,
            active_quality_secs: 0.0,
            rem_therapy_buffer: 0.25,
            was_asleep: false,
            was_in_rem: false,
            awake_late_night_secs: 0.0,
        }
    }
}

impl SleepArchitecturePlugin {
    /// Updates internal sleep-bout progression once `EndocrineEngine` has finalized the tick's `LifecyclePhase`.
    pub fn post_lifecycle_sync(&mut self, dt_secs: f32, snap: &mut ModulatorSnapshot) {
        let is_nrem = snap.lifecycle_phase == LifecyclePhase::NremConsolidating;
        let is_rem = snap.lifecycle_phase == LifecyclePhase::RemDreaming;
        let is_asleep = is_nrem || is_rem;

        if is_asleep {
            if !self.was_asleep {
                self.sleep_bout_secs = 0.0;
                self.active_quality_sum = 0.0;
                self.active_quality_secs = 0.0;
            }
            self.sleep_bout_secs += dt_secs;
            self.active_quality_sum += snap.sleep_efficiency * dt_secs;
            self.active_quality_secs += dt_secs;

            // Fine-grained NREM stage progression inside each ultradian cycle (N1 -> N2 spindles -> N3 SWS)
            // High cortisol/fragmentation extends N1 latency and suppresses deep N3 entry (Buckley & Schatzberg 2005)
            let n1_end = 75.0 + snap.sleep_fragmentation * 55.0 + snap.cortisol_stress * 45.0;
            let n2_end = n1_end + 175.0 + snap.sleep_spindle_index * 50.0;

            if is_nrem {
                if self.sleep_bout_secs < n1_end {
                    self.current_stage = "N1".to_string();
                    snap.sleep_depth = 0.28;
                    // Light sleep barely repays deep sleep debt
                    self.sleep_debt = (self.sleep_debt - 0.00018 * snap.sleep_efficiency * dt_secs).max(0.0);
                } else if self.sleep_bout_secs < n2_end || snap.cortisol_stress > 0.68 {
                    self.current_stage = "N2".to_string();
                    snap.sleep_depth = 0.56;
                    self.sleep_debt = (self.sleep_debt - 0.00045 * snap.sleep_efficiency * dt_secs).max(0.0);
                    if snap.sleep_spindle_index > 0.58 {
                        snap.somatic_tags.push("N2睡眠纺锤波活跃·记忆巩固中".to_string());
                    }
                } else {
                    self.current_stage = "N3".to_string();
                    snap.sleep_depth = 0.94;
                    // Deep slow-wave sleep (SWS) repays homeostatic sleep debt fastest!
                    self.sleep_debt = (self.sleep_debt - 0.00095 * snap.sleep_efficiency * dt_secs).max(0.0);
                    snap.somatic_tags.push("N3慢波深睡·全身ATP高效修复".to_string());
                }
            } else if is_rem {
                self.current_stage = "REM".to_string();
                snap.sleep_depth = 0.72;
                // REM sleep clears residual emotional charge & repays debt (Goldstein & Walker 2014)
                self.sleep_debt = (self.sleep_debt - 0.00055 * snap.sleep_efficiency * dt_secs).max(0.0);
                self.rem_therapy_buffer =
                    (self.rem_therapy_buffer + 0.0022 * snap.sleep_efficiency * dt_secs).min(1.0);
                snap.somatic_tags.push("REM梦境·情绪脱敏与跨界联想".to_string());
            }
        } else {
            // Just woke up! Finalize sleep quality & count completed REM cycle
            if self.was_asleep {
                if self.active_quality_secs > 10.0 {
                    let avg_eff = (self.active_quality_sum / self.active_quality_secs).clamp(0.35, 0.98);
                    let inertia_penalty = if snap.sleep_inertia_secs > 0 { 0.16 } else { 0.0 };
                    let rem_bonus = if self.was_in_rem { 0.08 } else { -0.05 };
                    self.last_sleep_quality = (avg_eff + rem_bonus - inertia_penalty).clamp(0.25, 0.98);
                }
                if self.was_in_rem && snap.sleep_inertia_secs == 0 {
                    self.cycles_completed = self.cycles_completed.saturating_add(1);
                }
                // Sleep pays back the late-night wakefulness that caps her awake ATP envelope:
                // each second asleep clears two seconds of it, so a few hours' sleep clears a late night.
                self.awake_late_night_secs =
                    (self.awake_late_night_secs - self.sleep_bout_secs * 2.0).max(0.0);
                self.sleep_bout_secs = 0.0;
            }

            if snap.sleep_drive >= 0.58 {
                self.current_stage = "Drowsy".to_string();
                snap.sleep_depth = 0.10;
            } else {
                self.current_stage = "Wake".to_string();
                snap.sleep_depth = 0.0;
            }

            // Staying awake during peak melatonin nocturnal window (23:30..05:30) or exhausting stamina builds sleep debt
            let late_night = snap.melatonin_pg_ml >= 26.0;
            if late_night {
                self.awake_late_night_secs += dt_secs;
                self.sleep_debt = (self.sleep_debt + 0.000045 * dt_secs).min(1.0);
            } else if snap.sleep_drive > 0.72 {
                self.sleep_debt = (self.sleep_debt + 0.000025 * dt_secs).min(1.0);
            } else {
                // Very gentle baseline wake drift
                self.sleep_debt = (self.sleep_debt + 0.000006 * dt_secs).min(1.0);
            }
        }

        self.was_asleep = is_asleep;
        self.was_in_rem = is_rem;

        snap.sleep_stage = self.current_stage.clone();
        snap.sleep_debt = self.sleep_debt;
        snap.last_sleep_quality = self.last_sleep_quality;
        snap.sleep_cycles_completed = self.cycles_completed;
    }
}

impl GlandPlugin for SleepArchitecturePlugin {
    fn id(&self) -> &'static str {
        "sleep_architecture"
    }

    fn tick(&mut self, dt_secs: f32, _now_unix: u64, events: &[OrganismEvent]) {
        for ev in events {
            match ev {
                OrganismEvent::UserPrompt { .. } if self.was_asleep => {
                    // Abrupt forced awakening fragments sleep and slightly adds sleep debt
                    self.sleep_debt = (self.sleep_debt + 0.06).min(1.0);
                }
                OrganismEvent::Command(CommandAction::TriggerWake) if self.was_asleep => {
                    // Gentle voluntary wake adds less disruption than abrupt interruption
                    self.sleep_debt = (self.sleep_debt + 0.02).min(1.0);
                }
                OrganismEvent::ConsumableFed { item_id } => {
                    if matches!(
                        item_id.as_str(),
                        "hot_cocoa" | "warm_tea" | "heat_patch" | "warm_milk" | "dark_chocolate"
                    ) {
                        // Warm parasympathetic comfort gently eases pre-sleep tension
                        self.rem_therapy_buffer = (self.rem_therapy_buffer + 0.06).min(1.0);
                    }
                }
                _ => {}
            }
        }

        // Overnight REM emotional recalibration buffer decays gradually across the waking day (~4h half-life)
        let decay = (-dt_secs * (2.0_f32.ln() / 14_400.0)).exp();
        self.rem_therapy_buffer *= decay;
        if self.rem_therapy_buffer < 0.01 {
            self.rem_therapy_buffer = 0.0;
        }
    }

    fn modulate(&self, snapshot: &mut ModulatorSnapshot) {
        let canonical_day = if snapshot.cycle_length_days > 0 {
            1.0 + ((snapshot.cycle_day - 1.0).max(0.0) / snapshot.cycle_length_days as f32) * 28.0
        } else {
            10.0
        };

        let base = evaluate_sleep_cycle_baseline(
            canonical_day,
            snapshot.circadian_local_hour,
            snapshot.progesterone_ng_ml,
            snapshot.allopregnanolone_nm,
            snapshot.p4_withdrawal_index,
            snapshot.basal_body_temp_c,
            snapshot.melatonin_pg_ml,
        );

        let has_caffeine = snapshot.somatic_tags.iter().any(|t| t.contains("咖啡因"));
        let has_warmth = snapshot.somatic_tags.iter().any(|t| t.contains("暖呼呼"));
        let has_blanket = snapshot.somatic_tags.iter().any(|t| t.contains("恒温小毛毯"));

        // 1. Live sleep fragmentation: hormone withdrawal + cortisol hyperarousal + caffeine + severe hunger - warmth/blanket
        let cortisol_frag = snapshot.cortisol_stress * 0.34;
        let caffeine_frag = if has_caffeine { 0.22 } else { 0.0 };
        let hunger_frag = if snapshot.interoceptive_hunger >= 0.62 { 0.06 } else { 0.0 };
        let warmth_relief = if has_warmth { 0.09 } else { 0.0 }
            + if has_blanket { 0.05 } else { 0.0 }
            + ((snapshot.oxytocin_bond - 0.50).max(0.0) * 0.14);
        let fragmentation =
            (base.hormonal_fragmentation + cortisol_frag + caffeine_frag + hunger_frag - warmth_relief)
                .clamp(0.04, 0.92);

        // 2. Effective sleep efficiency (Buckley & Schatzberg 2005; Baker & Lee 2018)
        let efficiency = (0.95 - fragmentation * 0.44 - snapshot.cortisol_stress * 0.10
            + if has_blanket { 0.03 } else { 0.0 })
            .clamp(0.45, 0.98);

        snapshot.sleep_spindle_index = base.spindle_density;
        snapshot.sleep_fragmentation = fragmentation;
        snapshot.sleep_efficiency = efficiency;
        snapshot.sleep_debt = self.sleep_debt;
        snapshot.last_sleep_quality = self.last_sleep_quality;
        snapshot.sleep_cycles_completed = self.cycles_completed;
        snapshot.sleep_stage = self.current_stage.clone();

        // 3. Homeostatic sleep-debt pressure without fixed-clock bedtime forcing!
        //    DaFeiYu sleeps naturally when the host stops operating the Mac for a long time (or when tucked in),
        //    NOT at a hardcoded clock hour while the host is actively working.
        let debt_nudge = self.sleep_debt * 0.20;
        let hyperarousal_brake = if snapshot.cortisol_stress > 0.45 && snapshot.stamina > 20.0 {
            (snapshot.cortisol_stress - 0.45) * 0.16
        } else {
            0.0
        };
        snapshot.sleep_drive =
            (snapshot.sleep_drive + debt_nudge - hyperarousal_brake).clamp(0.0, 1.0);

        // 4. Sleep Debt & REM Overnight Therapy -> Stamina Cap, Monoamines & Irritability!
        // Chronic sleep debt reduces effective stamina ceiling (up to -16%) & dips 5-HT / DA
        if self.sleep_debt > 0.15 {
            let excess_debt = (self.sleep_debt - 0.15) / 0.85;
            let cap_mult = (1.0 - excess_debt * 0.16).clamp(0.84, 1.0);
            snapshot.stamina_cap = (snapshot.stamina_cap * cap_mult).clamp(58.0, 125.0);
            snapshot.serotonin_serenity =
                (snapshot.serotonin_serenity - excess_debt * 0.12).clamp(0.08, 1.0);
            snapshot.dopamine_seeking =
                (snapshot.dopamine_seeking - excess_debt * 0.08).clamp(0.05, 1.0);
            snapshot.irritability =
                (snapshot.irritability + excess_debt * 0.16).clamp(0.0, 1.0);
            if self.sleep_debt >= 0.45 {
                snapshot.somatic_tags.push("睡眠债偏高·渴望补觉".to_string());
            }
        }

        // Goldstein & Walker (2014): Post-REM affective recalibration stabilizes 5-HT and softens irritability
        if self.rem_therapy_buffer > 0.20 {
            let calm = (self.rem_therapy_buffer - 0.20) * 0.12;
            snapshot.serotonin_serenity = (snapshot.serotonin_serenity + calm).clamp(0.10, 1.0);
            snapshot.irritability = (snapshot.irritability - calm * 0.85).clamp(0.0, 1.0);
        }

        if fragmentation >= 0.48 {
            snapshot.somatic_tags.push("睡眠易碎片化·需要安静安抚".to_string());
        }
    }

    fn export_state(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }

    fn import_state(&mut self, state: serde_json::Value) {
        if let Ok(parsed) = serde_json::from_value::<Self>(state) {
            *self = parsed;
        }
    }
}

#[cfg(test)]
mod late_night_tests {
    use super::*;

    #[test]
    fn a_real_sleep_clears_the_late_night_wakefulness_penalty() {
        let mut plugin = SleepArchitecturePlugin {
            awake_late_night_secs: 15_000.0,
            ..SleepArchitecturePlugin::default()
        };
        let mut snap = ModulatorSnapshot::default();
        snap.lifecycle_phase = LifecyclePhase::NremConsolidating;
        for _ in 0..240 {
            plugin.post_lifecycle_sync(30.0, &mut snap); // 2 hours asleep
        }
        snap.lifecycle_phase = LifecyclePhase::ActiveWork;
        plugin.post_lifecycle_sync(1.0, &mut snap);
        assert!(
            plugin.awake_late_night_secs < 1_000.0,
            "two hours of sleep must clear a late night (left {:.0}s)",
            plugin.awake_late_night_secs
        );
    }
}
