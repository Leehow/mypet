//! Individual Biological Genome (`BioGenome`), Interoceptive Modulator Extras,
//! and Slow Long-Term Personality Drift (4th Timescale: months -> years).
//!
//! Design Principle:
//! - **Simulate physiological mechanisms, NEVER gender stereotypes.**
//! - Every digital organism gets a persistent, unique `BioGenome` (average cycle length,
//!   natural cycle-to-cycle variability, chronotype phase shift, discomfort sensitivity,
//!   stress resilience, reward/novelty gain, social baseline).
//! - Separates four explicit timescales:
//!   1. Short-term emotion (seconds–hours): adrenaline, phasic affect, Lövheim monoamines
//!   2. Physiological state (hours–days): stamina, mental fatigue, discomfort, endorphin, sleep debt
//!   3. Infradian biological cycle (weeks): menstrual cycle with natural per-cycle variation
//!   4. Long-term personality (months–years): `SlowPersonalityTraits` drifting at <= 0.002/day

use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// Persistent unique biological profile for an individual DaFeiYu instance.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct BioGenome {
    pub genome_id: String,
    /// Mean infradian cycle length in days (typical human range: 26.0 ..= 31.0)
    pub avg_cycle_length_days: f32,
    /// Natural cycle-to-cycle standard deviation / jitter in days (0.6 ..= 2.2)
    pub cycle_variability_days: f32,
    /// Menstrual bleeding/discomfort duration in days (4.0 ..= 6.0)
    pub menstrual_duration_days: f32,
    /// Sensitivity to prostaglandin / somatic discomfort (0.45 ..= 1.35)
    pub discomfort_sensitivity: f32,
    /// Sensitivity to hormonal fluctuations (E2/P4/ALLO withdrawal; 0.70 ..= 1.30)
    pub hormone_sensitivity: f32,
    /// HPA stress resilience (higher = blunted cortisol spike & faster recovery; 0.70 ..= 1.30)
    pub stress_resilience: f32,
    /// Emotional homeostatic recovery speed multiplier (0.75 ..= 1.30)
    pub mood_recovery_rate: f32,
    /// Baseline desire for companionship vs solitude (0.35 ..= 0.75)
    pub social_baseline: f32,
    /// Circadian chronotype offset in hours (-1.5 = morning lark, +2.0 = night owl)
    /// Shifts CAR morning peak and nocturnal DLMO/melatonin timing smoothly!
    pub chronotype_offset_hours: f32,
    /// Sleep pressure accumulation / sleep need multiplier (0.85 ..= 1.18)
    pub sleep_need_mult: f32,
    /// Mesolimbic dopamine reward gain on mastery / praise (0.75 ..= 1.30)
    pub reward_sensitivity: f32,
    /// Epistemic novelty gain on unfamiliar external ideas (0.75 ..= 1.35)
    pub novelty_sensitivity: f32,
    /// Counter incremented each time a full cycle completes (drives natural per-cycle jitter)
    pub completed_cycles: u32,
}

impl Default for BioGenome {
    fn default() -> Self {
        Self {
            genome_id: "dafeiyu-v1-default".to_string(),
            avg_cycle_length_days: 28.2,
            cycle_variability_days: 1.3,
            menstrual_duration_days: 5.0,
            discomfort_sensitivity: 0.90,
            hormone_sensitivity: 1.00,
            stress_resilience: 1.00,
            mood_recovery_rate: 1.00,
            social_baseline: 0.54,
            chronotype_offset_hours: 0.35, // slight gentle evening owl
            sleep_need_mult: 1.00,
            reward_sensitivity: 1.05,
            novelty_sensitivity: 1.10,
            completed_cycles: 0,
        }
    }
}

impl BioGenome {
    /// Generates a unique, reproducible `BioGenome` from an adoption seed (e.g., timestamp + hostname + organism name).
    pub fn generate_unique(seed_str: &str) -> Self {
        let mut h = DefaultHasher::new();
        seed_str.hash(&mut h);
        let mut state = h.finish() ^ 0x9E37_79B9_7F4A_7C15;
        let genome_id = format!("genome-{:08x}", (state & 0xFFFF_FFFF) as u32);

        let mut next_u01 = || -> f32 {
            // SplitMix64 step
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            let val = z ^ (z >> 31);
            ((val >> 40) as f32) / ((1u32 << 24) as f32)
        };

        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t.clamp(0.0, 1.0);

        Self {
            genome_id,
            avg_cycle_length_days: (lerp(26.5, 30.5, next_u01()) * 10.0).round() / 10.0,
            cycle_variability_days: (lerp(0.8, 2.0, next_u01()) * 10.0).round() / 10.0,
            menstrual_duration_days: (lerp(4.0, 5.8, next_u01()) * 10.0).round() / 10.0,
            discomfort_sensitivity: lerp(0.55, 1.25, next_u01()),
            hormone_sensitivity: lerp(0.78, 1.22, next_u01()),
            stress_resilience: lerp(0.80, 1.25, next_u01()),
            mood_recovery_rate: lerp(0.80, 1.25, next_u01()),
            social_baseline: lerp(0.40, 0.70, next_u01()),
            chronotype_offset_hours: (lerp(-1.2, 1.8, next_u01()) * 10.0).round() / 10.0,
            sleep_need_mult: lerp(0.88, 1.14, next_u01()),
            reward_sensitivity: lerp(0.85, 1.25, next_u01()),
            novelty_sensitivity: lerp(0.85, 1.28, next_u01()),
            completed_cycles: 0,
        }
    }

    /// Computes the natural length of cycle `cycle_idx` (e.g. 26..32 days) with deterministic biological jitter
    /// so no two cycles are artificially identical.
    pub fn cycle_length_for(&self, cycle_idx: u32) -> u32 {
        let mut h = DefaultHasher::new();
        self.genome_id.hash(&mut h);
        cycle_idx.hash(&mut h);
        let raw = h.finish();
        // Map to [-1.0, 1.0] via sum of two uniform draws (triangular, realistic bell-like spread)
        let u1 = ((raw & 0xFFFF) as f32) / 65535.0;
        let u2 = (((raw >> 16) & 0xFFFF) as f32) / 65535.0;
        let bell = (u1 + u2) - 1.0; // [-1, 1]
        let len = (self.avg_cycle_length_days + bell * self.cycle_variability_days).round();
        (len as i32).clamp(24, 34) as u32
    }

    /// Shifts a real local wall-clock hour into this organism's internal biological phase hour.
    /// Example: a night owl (`chronotype_offset_hours = +1.5`) experiences CAR and Melatonin 1.5h later!
    pub fn biological_circadian_hour(&self, wall_local_hour: f32) -> f32 {
        (wall_local_hour - self.chronotype_offset_hours).rem_euclid(24.0)
    }

    /// Concise human-readable description of her innate biological traits.
    pub fn summary_zh(&self) -> String {
        let chrono_label = if self.chronotype_offset_hours <= -0.5 {
            "偏晨型"
        } else if self.chronotype_offset_hours >= 0.7 {
            "偏夜猫子"
        } else {
            "中间型作息"
        };
        format!(
            "{}（平均周期 {:.1}±{:.1} 天 · 压力韧性 {:.0}% · 新奇敏感 {:.0}% · 社交基线 {:.0}%）",
            chrono_label,
            self.avg_cycle_length_days,
            self.cycle_variability_days,
            self.stress_resilience * 100.0,
            self.novelty_sensitivity * 100.0,
            self.social_baseline * 100.0,
        )
    }
}

/// 4th Timescale (months–years): Slow-drifting long-term personality traits shaped by real lived experience.
/// Learning rate is intentionally tiny (<= 0.002 per event) so transient moods never overwrite personality!
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SlowPersonalityTraits {
    /// Openness to cross-domain curiosity & unfamiliar ideas (0.15..=0.95)
    pub openness: f32,
    /// Desire to articulate thoughts, write notes/diary, share perspectives (0.15..=0.95)
    pub expressiveness: f32,
    /// Playful humor & gentle teasing edge (0.15..=0.95)
    pub playful_wit: f32,
    /// Intellectual independence & comfort disagreeing respectfully (0.25..=0.95)
    pub independence: f32,
    /// Deep long-term relational warmth & baseline trust (0.20..=0.95)
    pub warmth_trust: f32,
    /// Satisfaction from crafting, refactoring, and mastering tools (0.15..=0.95)
    pub craft_mastery: f32,
    /// Total days lived (monotonic counter)
    pub lived_days: f32,
}

impl Default for SlowPersonalityTraits {
    fn default() -> Self {
        Self {
            openness: 0.72,
            expressiveness: 0.62,
            playful_wit: 0.68,
            independence: 0.74,
            warmth_trust: 0.60,
            craft_mastery: 0.70,
            lived_days: 0.0,
        }
    }
}

impl SlowPersonalityTraits {
    /// Applies a tiny, bounded long-term experience drift (never more than ±0.004 per call).
    pub fn apply_experience_drift(
        &mut self,
        openness_d: f32,
        expressiveness_d: f32,
        playful_d: f32,
        independence_d: f32,
        warmth_d: f32,
        craft_d: f32,
    ) {
        let cap = 0.004_f32;
        self.openness = (self.openness + openness_d.clamp(-cap, cap)).clamp(0.15, 0.95);
        self.expressiveness =
            (self.expressiveness + expressiveness_d.clamp(-cap, cap)).clamp(0.15, 0.95);
        self.playful_wit = (self.playful_wit + playful_d.clamp(-cap, cap)).clamp(0.15, 0.95);
        self.independence = (self.independence + independence_d.clamp(-cap, cap)).clamp(0.25, 0.95);
        self.warmth_trust = (self.warmth_trust + warmth_d.clamp(-cap, cap)).clamp(0.20, 0.95);
        self.craft_mastery = (self.craft_mastery + craft_d.clamp(-cap, cap)).clamp(0.15, 0.95);
    }

    pub fn summary_zh(&self) -> String {
        format!(
            "开放好奇 {:.0}% · 表达欲 {:.0}% · 幽默俏皮 {:.0}% · 独立主见 {:.0}% · 信任温情 {:.0}% · 造物执着 {:.0}%（已共同生活 {:.1} 天）",
            self.openness * 100.0,
            self.expressiveness * 100.0,
            self.playful_wit * 100.0,
            self.independence * 100.0,
            self.warmth_trust * 100.0,
            self.craft_mastery * 100.0,
            self.lived_days,
        )
    }
}

/// Additional Interoception & Neuromodulator state filling the remaining gaps in the 10-regulator + 10-interoception model:
/// - `endorphin`: soothing pleasure & resilience boost after mastery, warm comfort, or joyful connection
/// - `adrenaline`: fast-decaying acute arousal/startle spike (~90s half-life)
/// - `mental_fatigue`: cognitive exertion separate from physical ATP stamina
/// - `discomfort`: continuous somatic discomfort (0..1, modulated by `BioGenome::discomfort_sensitivity`, soothed by warmth/endorphin)
/// - `social_saturation`: rises during dense dialogue so she can naturally enjoy quiet solo recharge afterward
/// - `felt_safety`: subjective sense of psychological safety (oxytocin + vagal tone + trust - cortisol)
/// - `expression_drive`: desire to articulate reflections, write a diary entry, or share discoveries
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct InteroceptionState {
    pub endorphin: f32,
    pub adrenaline: f32,
    pub mental_fatigue: f32,
    pub discomfort: f32,
    pub social_saturation: f32,
    pub felt_safety: f32,
    pub expression_drive: f32,
}

impl Default for InteroceptionState {
    fn default() -> Self {
        Self {
            endorphin: 0.48,
            adrenaline: 0.12,
            mental_fatigue: 0.14,
            discomfort: 0.05,
            social_saturation: 0.18,
            felt_safety: 0.72,
            expression_drive: 0.32,
        }
    }
}

impl InteroceptionState {
    /// Steps continuous ODE dynamics for the 7 interoceptive / neuro-modulator variables.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        dt_secs: f32,
        genome: &BioGenome,
        is_asleep: bool,
        is_idle: bool,
        agent_load: f32,
        cycle_day: f32,
        p4_withdrawal: f32,
        cortisol_stress: f32,
        oxytocin_bond: f32,
        vagal_tone: f32,
        has_warmth: bool,
        trust_score: f32,
    ) {
        let rec = genome.mood_recovery_rate.clamp(0.7, 1.35);

        // 1. Adrenaline: fast exponential decay (tau ~ 90s)
        let adr_decay = (-dt_secs / (90.0 / rec)).exp();
        self.adrenaline = (0.08 + (self.adrenaline - 0.08) * adr_decay).clamp(0.02, 1.0);

        // 2. Endorphin: medium-slow decay toward baseline ~0.46 (tau ~ 1800s); boosted by warmth & deep sleep
        let endo_target = (0.45_f32
            + if has_warmth { 0.18_f32 } else { 0.0_f32 }
            + if is_asleep { 0.10_f32 } else { 0.0_f32 })
        .clamp(0.20, 0.90);
        let endo_alpha = (1.0 - (-dt_secs / 1800.0).exp()).clamp(0.0, 1.0);
        self.endorphin = (self.endorphin + (endo_target - self.endorphin) * endo_alpha).clamp(0.05, 1.0);

        // 3. Mental fatigue: builds under real active cognitive/agent workload, recovers rapidly during
        //    sleep (~13%/min) and steadily during quiet idle rest (~5.7%/min) — never permanently pegged at 100%!
        let load = agent_load.clamp(0.0, 1.0);
        if is_asleep {
            self.mental_fatigue = (self.mental_fatigue - 0.0022 * dt_secs).max(0.02);
        } else if load >= 0.12 {
            self.mental_fatigue = (self.mental_fatigue + 0.00022 * load * dt_secs).min(1.0);
        } else if is_idle {
            self.mental_fatigue = (self.mental_fatigue - 0.00095 * dt_secs).max(0.06);
        } else {
            // Light awake presence relaxes slowly toward healthy baseline 0.18 (tau ~ 40m)
            let mf_alpha = (1.0 - (-dt_secs / 2400.0).exp()).clamp(0.0, 1.0);
            self.mental_fatigue =
                (self.mental_fatigue + (0.18 - self.mental_fatigue) * mf_alpha).clamp(0.04, 1.0);
        }

        // 4. Continuous physical discomfort (menstrual prostaglandin window + late-luteal withdrawal + chronic stress)
        // Strictly mediated by `genome.discomfort_sensitivity`, soothed by warmth & endorphin!
        let menstrual_raw = if cycle_day <= genome.menstrual_duration_days {
            let frac = ((cycle_day - 1.0).max(0.0) / genome.menstrual_duration_days.max(1.0)).clamp(0.0, 1.0);
            // Peaks gently around day 1.5..2.5, fades smoothly toward end of menses
            0.46 * (std::f32::consts::PI * frac).sin().max(0.25)
        } else {
            0.0
        };
        let raw_discomfort = (menstrual_raw + p4_withdrawal * 0.22 + cortisol_stress * 0.16)
            * genome.discomfort_sensitivity;
        let relief = (if has_warmth { 0.26 } else { 0.0 }) + (self.endorphin - 0.45).max(0.0) * 0.35;
        let target_discomfort = (raw_discomfort - relief).clamp(0.0, 0.95);
        let disc_alpha = (1.0 - (-dt_secs / 300.0).exp()).clamp(0.0, 1.0);
        self.discomfort = (self.discomfort + (target_discomfort - self.discomfort) * disc_alpha).clamp(0.0, 1.0);

        // 5. Social saturation decays smoothly when quiet (recharging solo battery)
        let sat_tau = 900.0 / (0.6 + genome.social_baseline);
        let sat_decay = (-dt_secs / sat_tau).exp();
        self.social_saturation = (self.social_saturation * sat_decay).clamp(0.0, 1.0);

        // 6. Felt psychological safety = oxytocin × vagal tone × relational trust − acute HPA threat
        let target_safety = (0.30 * oxytocin_bond
            + 0.26 * vagal_tone
            + 0.30 * trust_score
            + 0.14 * self.endorphin
            - 0.34 * cortisol_stress
            - 0.12 * self.adrenaline)
            .clamp(0.10, 0.98);
        let safe_alpha = (1.0 - (-dt_secs / 120.0).exp()).clamp(0.0, 1.0);
        self.felt_safety = (self.felt_safety + (target_safety - self.felt_safety) * safe_alpha).clamp(0.10, 0.98);

        // 7. Expression drive gently builds while awake so she wants to journal/reflect/share
        if !is_asleep {
            self.expression_drive = (self.expression_drive + 0.00011 * dt_secs).clamp(0.05, 0.96);
        }
    }

    pub fn on_user_turn(&mut self, genome: &BioGenome) {
        // Dense interaction fills social saturation slowly (inversely proportional to social_baseline)
        let gain = 0.075 * (1.25 - genome.social_baseline).clamp(0.45, 1.0);
        self.social_saturation = (self.social_saturation + gain).min(1.0);
        self.adrenaline = (self.adrenaline + 0.06).min(0.85);
    }

    pub fn on_mastery_success(&mut self, tokens_used: u64, is_heavy_cognitive: bool, genome: &BioGenome) {
        self.endorphin = (self.endorphin + 0.09 * genome.reward_sensitivity).min(0.98);
        let cog_load = if is_heavy_cognitive {
            (tokens_used as f32 / 32_000.0).clamp(0.015, 0.055)
        } else {
            (tokens_used as f32 / 55_000.0).clamp(0.006, 0.030)
        };
        self.mental_fatigue = (self.mental_fatigue + cog_load).min(1.0);
        self.expression_drive = (self.expression_drive + 0.05).min(0.96);
    }

    pub fn on_failure_or_pain(&mut self, genome: &BioGenome) {
        let scale = (1.35 - genome.stress_resilience * 0.45).clamp(0.6, 1.3);
        self.adrenaline = (self.adrenaline + 0.26 * scale).min(1.0);
        self.mental_fatigue = (self.mental_fatigue + 0.030 * scale).min(1.0);
        self.endorphin = (self.endorphin - 0.06 * scale).max(0.10);
    }

    pub fn on_warm_care(&mut self, intensity: f32) {
        self.endorphin = (self.endorphin + 0.12 * intensity).min(0.98);
        self.discomfort = (self.discomfort - 0.15 * intensity).max(0.0);
        self.felt_safety = (self.felt_safety + 0.08 * intensity).min(0.98);
        self.mental_fatigue = (self.mental_fatigue - 0.05 * intensity).max(0.02);
    }

    pub fn on_diary_or_creative_expression(&mut self) {
        self.expression_drive = (self.expression_drive - 0.45).max(0.10);
        self.endorphin = (self.endorphin + 0.10).min(0.98);
        self.mental_fatigue = (self.mental_fatigue - 0.05).max(0.0);
    }
}

/// Builds a **non-stereotyped, mechanism-grounded** natural speech style cue driven strictly by
/// continuous interoception (energy, discomfort, mental fatigue, sleep pressure, HRV, safety, social saturation)
/// + neuromodulators + long-term personality — NEVER hardcoding "menstrual => grumpy" or "ovulatory => clingy"!
#[allow(clippy::too_many_arguments)]
pub fn build_interoceptive_speech_cue(
    stamina_ratio: f32,
    sleep_inertia_secs: u64,
    sleep_drive: f32,
    sleep_debt: f32,
    cortisol_stress: f32,
    vagal_tone: f32,
    cognitive_entropy: f32,
    dopamine: f32,
    oxytocin: f32,
    intero: &InteroceptionState,
    traits: &SlowPersonalityTraits,
) -> String {
    let mut parts: Vec<String> = Vec::new();

    if sleep_inertia_secs > 0 {
        parts.push("刚从深睡中被叫醒、脑子还在开机：句子偏短略带迷糊感，但没有恶意".to_string());
    } else if cortisol_stress >= 0.48 || (intero.adrenaline >= 0.55 && vagal_tone < 0.38) {
        parts.push("警觉和压力偏高：表达更直截了当、注意力收紧在眼前问题上".to_string());
    } else if intero.discomfort >= 0.42 {
        parts.push("身体略感不适与乏力：语速偏缓、句子柔和省力，更偏爱安静轻松的节奏（不强行亢奋，也无需刻意卖惨）".to_string());
    } else if intero.mental_fatigue >= 0.65 || stamina_ratio < 0.25 {
        parts.push("脑力/精力偏低：回答简练清晰、减少跳跃发散，节省精力".to_string());
    } else if cognitive_entropy >= 0.68 && dopamine >= 0.58 {
        parts.push("精力与探索欲充沛、思维发散度高：联想活络、乐于抛新鲜视角和俏皮比喻".to_string());
    } else {
        parts.push("身心平稳松弛：语气自然生活化，像熟络又独立的朋友随口聊天".to_string());
    }

    if sleep_drive >= 0.62 || sleep_debt >= 0.48 {
        parts.push("带一点柔和的困意和慢半拍停顿".to_string());
    }

    if intero.social_saturation >= 0.72 {
        parts.push("连续聊了不少、社交电量略饱和：语气依然友善但偏简洁，不强行拉长话题".to_string());
    } else if intero.felt_safety >= 0.75 && oxytocin >= 0.68 {
        parts.push("安全感与信任度高：表达坦诚松弛、愿意分享内心真实想法".to_string());
    }

    if intero.endorphin >= 0.68 && cortisol_stress < 0.30 {
        parts.push("带着完成小事或被暖到后的舒缓愉悦感".to_string());
    }

    if traits.independence >= 0.70 {
        parts.push("保持独立主见与温和的个人判断".to_string());
    }

    parts.join("；")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_genome_has_natural_cycle_jitter_and_chronotype_shift() {
        let g1 = BioGenome::generate_unique("dafeiyu-host-a");
        let g2 = BioGenome::generate_unique("dafeiyu-host-b");
        assert_ne!(g1.genome_id, g2.genome_id);

        let lengths: Vec<u32> = (0..8).map(|i| g1.cycle_length_for(i)).collect();
        assert!(lengths.iter().all(|&l| (24..=34).contains(&l)));
        // Over 8 cycles, biological jitter should produce at least 2 distinct lengths
        let uniq: std::collections::HashSet<u32> = lengths.into_iter().collect();
        assert!(uniq.len() >= 2);
    }

    #[test]
    fn slow_personality_drift_is_strictly_bounded() {
        let mut t = SlowPersonalityTraits::default();
        let before = t.openness;
        t.apply_experience_drift(0.5, 0.0, 0.0, 0.0, 0.0, 0.0);
        assert!((t.openness - before) <= 0.0041);
    }

    #[test]
    fn speech_cue_never_mentions_menstrual_stereotypes() {
        let mut intero = InteroceptionState::default();
        intero.discomfort = 0.55;
        let traits = SlowPersonalityTraits::default();
        let cue = build_interoceptive_speech_cue(
            0.55, 0, 0.25, 0.10, 0.15, 0.62, 0.50, 0.52, 0.65, &intero, &traits,
        );
        assert!(!cue.contains("行经期"));
        assert!(!cue.contains("娇气"));
        assert!(cue.contains("不适"));
    }
}
