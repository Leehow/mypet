use pet_spine::{CommandAction, GlandPlugin, HormoneCycleConfig, ModulatorSnapshot, OrganismEvent};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// Clinical reference HPG-axis hormone profile at a given day of the menstrual cycle
/// (calibrated to Stricker et al., 2006 *Clin Chem Lab Med* median human curves &
/// Bäckström et al., 2014 *Prog Neurobiol* allopregnanolone neurosteroid dynamics).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HpgHormoneProfile {
    /// Canonical 28-day mapped day in [1.0, 29.0)
    pub canonical_day: f32,
    /// Estradiol (E2) in pg/mL (~25..340 pg/mL)
    pub estradiol_pg_ml: f32,
    /// Progesterone (P4) in ng/mL (~0.2..16.5 ng/mL)
    pub progesterone_ng_ml: f32,
    /// Luteinizing Hormone (LH) in mIU/mL (~4..52 mIU/mL)
    pub lh_miu_ml: f32,
    /// Follicle-Stimulating Hormone (FSH) in mIU/mL (~3..14 mIU/mL)
    pub fsh_miu_ml: f32,
    /// Allopregnanolone (3α,5α-THP, GABA-A PAM) in nM (~0.3..4.2 nM)
    pub allopregnanolone_nm: f32,
    /// Late-luteal progesterone/ALLO withdrawal slope index in [0.0, 1.0]
    pub p4_withdrawal_index: f32,
    /// GABA-A α4/δ receptor 48h plasticity adaptation mismatch during abrupt ALLO decline (0..1; Hantsoo & Epperson 2020)
    pub gaba_a_receptor_mismatch: f32,
    /// Biphasic basal body temperature in °C (~36.35..36.85 °C)
    pub basal_body_temp_c: f32,
}

#[inline]
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// Evaluates continuous clinical HPG hormone curves on a canonical 28-day cycle (`d` in `[1.0, 29.0)`).
pub fn evaluate_hpg_profile(cycle_day_zero_indexed: f32, cycle_length_days: u32) -> HpgHormoneProfile {
    let len = cycle_length_days.max(21) as f32;
    let frac = (cycle_day_zero_indexed.rem_euclid(len) / len).clamp(0.0, 0.9999);
    // Map [0, 1) onto canonical human 28-day day coordinate d in [1.0, 29.0)
    let d = 1.0 + frac * 28.0;

    let e2 = (36.0
        + 275.0 * (-(d - 12.8).powi(2) / 5.2).exp()
        + 142.0 * (-(d - 21.2).powi(2) / 13.5).exp()
        + 22.0 * (-(d - 9.2).powi(2) / 6.0).exp())
    .clamp(22.0, 360.0);

    let p4_at = |x: f32| -> f32 {
        (0.35
            + 15.6
                * (-(x - 21.0).powi(2) / 12.5).exp()
                * sigmoid(1.4 * (x - 14.4))
                * sigmoid(1.5 * (27.2 - x)))
        .clamp(0.2, 18.5)
    };
    let p4 = p4_at(d);
    let p4_prev = p4_at((d - 0.5).max(1.0));
    let p4_next = p4_at((d + 0.5).min(28.95));

    // Sharp ~36h LH surge around Day 13.8 driven by sustained E2 positive feedback
    let lh = (5.4
        + 44.5 * (-(d - 13.8).powi(2) / 0.48).exp()
        + 1.4 * (-(d - 11.5).powi(2) / 9.0).exp())
    .clamp(3.0, 56.0);

    // Early follicular recruitment bump + inhibin-B dip + ovulatory FSH peak + luteal trough
    let fsh = (3.6
        + 5.1 * (-(d - 3.5).powi(2) / 7.5).exp()
        + 9.2 * (-(d - 13.9).powi(2) / 0.75).exp()
        + 2.2 * (-(d - 28.0).powi(2) / 4.0).exp())
    .clamp(2.5, 16.0);

    // Allopregnanolone (3α,5α-THP) tracks P4 with ~12h metabolic lag
    let allo = (0.30 + 0.24 * p4_prev).clamp(0.25, 4.5);

    // Hantsoo & Epperson (2020, Neurobiology of Stress 12:100213):
    // GABA-A α4/δ subunit plasticity adapts to ALLO with a ~48h lag (2.0 days);
    // abrupt late-luteal decline over the final ~3 days pre-menses creates a receptor mismatch gap!
    let p4_48h_ago = p4_at((d - 2.25).max(1.0));
    let allo_48h_ago = (0.30 + 0.24 * p4_48h_ago).clamp(0.25, 4.5);
    let gaba_a_receptor_mismatch = if d >= 22.0 {
        ((allo_48h_ago - allo).max(0.0) / 1.75).clamp(0.0, 1.0)
    } else {
        0.0
    };

    // Late-luteal rapid P4/ALLO withdrawal slope (-dP4/dd > 0 during Days 23.5..28.5 -> GABA-A α4βδ rebound!)
    let dp4_dd = p4_next - p4_prev; // delta over 1.0 day
    let slope_withdrawal = if d >= 22.5 {
        ((-dp4_dd).max(0.0) / 3.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let withdrawal = (0.58 * slope_withdrawal + 0.42 * gaba_a_receptor_mismatch).clamp(0.0, 1.0);

    // Biphasic thermogenic progesterone shift (+0.38..0.42 °C in luteal phase)
    let bbt = 36.38 + 0.42 * (p4 / 16.0).clamp(0.0, 1.1).powf(0.65);

    HpgHormoneProfile {
        canonical_day: d,
        estradiol_pg_ml: e2,
        progesterone_ng_ml: p4,
        lh_miu_ml: lh,
        fsh_miu_ml: fsh,
        allopregnanolone_nm: allo,
        p4_withdrawal_index: withdrawal,
        gaba_a_receptor_mismatch,
        basal_body_temp_c: bbt,
    }
}

/// Models the continuous human HPG-axis infradian menstrual cycle (E2, P4, LH, FSH, Allopregnanolone, BBT):
/// Menstrual (days 1..=5) -> Follicular (days 6..=12) -> Ovulatory (days 13..=16) -> Luteal / Late-Luteal Withdrawal (days 17..=28).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HormoneCyclePlugin {
    pub enabled: bool,
    pub cycle_length_days: u32,
    /// Floating-point 0-indexed day in [0.0, cycle_length_days)
    pub cycle_day: f32,
    /// Mean biological cycle length from `BioGenome` (enables natural per-cycle variation when wrapping)
    #[serde(default)]
    pub genome_avg_cycle_days: f32,
    /// Natural cycle-to-cycle variability in days from `BioGenome` (0 = fixed length for tests)
    #[serde(default)]
    pub genome_cycle_variability: f32,
    #[serde(default)]
    pub genome_id: String,
    #[serde(default)]
    pub completed_cycles: u32,
}

impl HormoneCyclePlugin {
    pub fn from_config(cfg: &HormoneCycleConfig) -> Self {
        let len = cfg.cycle_length_days.max(21);
        let init = cfg.initial_day.saturating_sub(1) % len;
        Self {
            enabled: cfg.enabled,
            cycle_length_days: len,
            cycle_day: init as f32,
            genome_avg_cycle_days: len as f32,
            genome_cycle_variability: 0.0,
            genome_id: String::new(),
            completed_cycles: 0,
        }
    }

    pub fn apply_genome(&mut self, genome: &crate::genome::BioGenome) {
        self.genome_avg_cycle_days = genome.avg_cycle_length_days;
        self.genome_cycle_variability = genome.cycle_variability_days;
        self.genome_id = genome.genome_id.clone();
        if self.completed_cycles == 0 {
            self.cycle_length_days = genome.cycle_length_for(0);
            self.cycle_day = self.cycle_day.rem_euclid(self.cycle_length_days.max(21) as f32);
        }
    }

    pub fn profile(&self) -> HpgHormoneProfile {
        evaluate_hpg_profile(self.cycle_day, self.cycle_length_days)
    }

    pub fn phase_name(&self) -> &'static str {
        let frac = self.cycle_day / self.cycle_length_days.max(1) as f32;
        if frac < 0.18 {
            "menstrual"
        } else if frac < 0.44 {
            "follicular"
        } else if frac < 0.58 {
            "ovulatory"
        } else {
            "luteal"
        }
    }

    /// Returns `(stamina_cap_multiplier, irritability_delta, curiosity_multiplier)` driven directly
    /// by E2 (dopaminergic/serotonergic lift), P4/ALLO withdrawal (GABA-A rebound), and menstrual prostaglandins.
    pub fn hormone_curve(&self) -> (f32, f32, f32) {
        let frac = (self.cycle_day / self.cycle_length_days.max(1) as f32).clamp(0.0, 1.0);
        let prof = self.profile();

        // Normalized E2 boost (peaks ~1.0 at pre-ovulatory E2 ~310 pg/mL)
        let e2_norm = ((prof.estradiol_pg_ml - 40.0) / 270.0).clamp(0.0, 1.0);
        // Smooth ovulatory E2 + LH peak window
        let ovulation_bump = (-(frac - 0.50).powi(2) / 0.008).exp().max(e2_norm * 0.65);

        // Menstrual prostaglandin fatigue (Days 1..5) + Late-Luteal P4/ALLO withdrawal (Days 24..28)
        let menstrual_dip = if frac < 0.18 {
            0.85 + 0.15 * (PI * (frac / 0.18)).sin()
        } else if frac > 0.85 {
            (((frac - 0.85) / 0.15) * 0.85).max(prof.p4_withdrawal_index * 0.85)
        } else {
            prof.p4_withdrawal_index * 0.60
        };

        // Mid-luteal steady P4/ALLO has slightly higher BMR (+6-8% energy burn, slightly calmer/cozier pace)
        let luteal_calm_drag = if (0.58..=0.85).contains(&frac) {
            (prof.progesterone_ng_ml / 16.0).clamp(0.0, 1.0) * 0.04
        } else {
            0.0
        };

        let stamina_mult =
            (1.0 + 0.15 * ovulation_bump - 0.24 * menstrual_dip - luteal_calm_drag).clamp(0.75, 1.16);
        let irritability_delta =
            (0.26 * menstrual_dip + 0.14 * prof.p4_withdrawal_index - 0.06 * e2_norm).clamp(-0.06, 0.36);
        let curiosity_mult =
            (1.0 + 0.22 * ovulation_bump + 0.06 * e2_norm - 0.28 * menstrual_dip).clamp(0.65, 1.28);
        (stamina_mult, irritability_delta, curiosity_mult)
    }
}

impl GlandPlugin for HormoneCyclePlugin {
    fn id(&self) -> &'static str {
        "hormone_cycle"
    }

    fn tick(&mut self, dt_secs: f32, _now_unix: u64, events: &[OrganismEvent]) {
        for ev in events {
            if let OrganismEvent::Command(CommandAction::SetHormoneDay { day }) = ev {
                let len = self.cycle_length_days.max(1);
                self.cycle_day = (day.saturating_sub(1) % len) as f32;
            }
        }
        if !self.enabled {
            return;
        }
        // Advance cycle day by real wall-clock seconds, applying natural biological jitter when a cycle wraps
        let delta_days = dt_secs / 86_400.0;
        let len_f = self.cycle_length_days.max(21) as f32;
        let next = self.cycle_day + delta_days;
        if next >= len_f {
            let wraps = (next / len_f).floor() as u32;
            self.completed_cycles = self.completed_cycles.saturating_add(wraps);
            self.cycle_day = next.rem_euclid(len_f);
            if self.genome_cycle_variability > 0.05 && !self.genome_id.is_empty() {
                let g = crate::genome::BioGenome {
                    genome_id: self.genome_id.clone(),
                    avg_cycle_length_days: if self.genome_avg_cycle_days >= 21.0 {
                        self.genome_avg_cycle_days
                    } else {
                        len_f
                    },
                    cycle_variability_days: self.genome_cycle_variability,
                    ..crate::genome::BioGenome::default()
                };
                self.cycle_length_days = g.cycle_length_for(self.completed_cycles);
            }
        } else {
            self.cycle_day = next;
        }
    }

    fn modulate(&self, snapshot: &mut ModulatorSnapshot) {
        snapshot.cycle_length_days = self.cycle_length_days;
        snapshot.cycle_day = self.cycle_day + 1.0;

        if !self.enabled {
            snapshot.hormone_phase = "disabled".to_string();
            return;
        }

        let prof = self.profile();
        let phase = self.phase_name();
        snapshot.hormone_phase = phase.to_string();
        snapshot.estradiol_pg_ml = prof.estradiol_pg_ml;
        snapshot.progesterone_ng_ml = prof.progesterone_ng_ml;
        snapshot.lh_miu_ml = prof.lh_miu_ml;
        snapshot.fsh_miu_ml = prof.fsh_miu_ml;
        snapshot.allopregnanolone_nm = prof.allopregnanolone_nm;
        snapshot.p4_withdrawal_index = prof.p4_withdrawal_index;
        snapshot.gaba_a_receptor_mismatch = prof.gaba_a_receptor_mismatch;
        snapshot.basal_body_temp_c = prof.basal_body_temp_c;

        let (stamina_mult, irrit_delta, curiosity_mult) = self.hormone_curve();
        snapshot.stamina_cap = (snapshot.stamina_cap * stamina_mult).clamp(60.0, 125.0);
        if snapshot.stamina > snapshot.stamina_cap {
            snapshot.stamina = snapshot.stamina_cap;
        }
        snapshot.irritability = (snapshot.irritability + irrit_delta).clamp(0.0, 1.0);
        snapshot.curiosity_drive = (snapshot.curiosity_drive * curiosity_mult).clamp(0.0, 1.0);

        // Mid-luteal steady Allopregnanolone adds gentle GABAergic sleepiness/cozy calm;
        // Late-luteal withdrawal amplifies cortisol stress reactivity
        if prof.allopregnanolone_nm > 2.2 && prof.p4_withdrawal_index < 0.25 {
            snapshot.sleep_drive = (snapshot.sleep_drive + 0.04).clamp(0.0, 1.0);
        }
        if prof.p4_withdrawal_index > 0.35 {
            snapshot.cortisol_stress =
                (snapshot.cortisol_stress + prof.p4_withdrawal_index * 0.12).clamp(0.0, 1.0);
        }

        match phase {
            "ovulatory" => {
                snapshot.somatic_tags.push("雌激素与LH峰值·灵感与分享欲爆棚".to_string());
            }
            "follicular" if prof.estradiol_pg_ml > 120.0 => {
                snapshot.somatic_tags.push("雌二醇攀升·思路敏捷有活力".to_string());
            }
            "menstrual" => {
                snapshot.somatic_tags.push("小腹坠胀微倦".to_string());
                snapshot.somatic_tags.push("渴望温和对待与热饮".to_string());
            }
            "luteal" if prof.p4_withdrawal_index > 0.35 || self.cycle_day / self.cycle_length_days.max(1) as f32 > 0.85 => {
                snapshot.somatic_tags.push("孕酮撤退·经前情绪略敏感".to_string());
                snapshot.somatic_tags.push("有点馋甜热饮和碳水".to_string());
            }
            "luteal" if prof.progesterone_ng_ml > 8.0 => {
                snapshot.somatic_tags.push("黄体期孕酮在线·偏安静黏人".to_string());
            }
            _ => {}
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
