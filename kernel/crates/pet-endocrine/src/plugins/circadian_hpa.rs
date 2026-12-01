use chrono::{Local, TimeZone, Timelike};
use pet_spine::{CommandAction, GlandPlugin, ModulatorSnapshot, OrganismEvent};
use serde::{Deserialize, Serialize};

/// Evaluates baseline 24-hour circadian human biomarkers at local hour `h` in `[0.0, 24.0)`
/// and canonical cycle day `d` in `[1.0, 29.0)`:
/// - Baseline Cortisol (ug/dL): Cortisol Awakening Response (CAR ~08:20 peak, Clow et al. 2010) + diurnal slope
/// - Melatonin (pg/mL): Dim-Light Melatonin Onset (DLMO ~21:00) -> ~02:30 peak (~65 pg/mL, Borbély Two-Process)
/// - Testosterone (ng/dL, female physiological range): Morning peak × periovulatory surge (Roney & Simmons 2013)
pub fn evaluate_circadian_baseline(local_hour: f32, canonical_cycle_day: f32) -> (f32, f32, f32) {
    let h = local_hour.rem_euclid(24.0);

    // 1. Circadian Cortisol baseline (ug/dL, ~3.0 nadir at 00:30 -> ~18.6 CAR peak at 08:20 -> ~9.2 afternoon)
    let dh_car = circular_hour_diff(h, 8.3);
    let dh_aft = circular_hour_diff(h, 14.0);
    let dh_dawn = circular_hour_diff(h, 6.0);
    let cort_base = (3.0
        + 15.2 * (-(dh_car * dh_car) / 5.5).exp()
        + 6.2 * (-(dh_aft * dh_aft) / 18.0).exp()
        + 1.8 * (-(dh_dawn * dh_dawn) / 2.5).exp())
    .clamp(2.2, 22.0);

    // 2. Pineal Melatonin (pg/mL, daytime ~2.4..3.5 -> DLMO ~21:00 -> peak ~65 pg/mL at 02:30)
    let dh_mel = circular_hour_diff(h, 2.5);
    let melatonin = (2.4 + 63.0 * (-(dh_mel * dh_mel) / 8.8).exp()).clamp(2.0, 72.0);

    // 3. Female physiological Testosterone (ng/dL, ~24..54 ng/dL: morning peak × periovulatory ~+30% surge)
    let dh_t_am = circular_hour_diff(h, 8.5);
    let dh_t_pm = circular_hour_diff(h, 15.5);
    let t_diurnal = 25.0
        + 11.5 * (-(dh_t_am * dh_t_am) / 16.0).exp()
        + 4.5 * (-(dh_t_pm * dh_t_pm) / 24.0).exp();
    let ov_surge = 1.0 + 0.30 * (-(canonical_cycle_day - 13.5).powi(2) / 6.5).exp();
    let testosterone = (t_diurnal * ov_surge).clamp(15.0, 68.0);

    (cort_base, melatonin, testosterone)
}

#[inline]
fn circular_hour_diff(a: f32, b: f32) -> f32 {
    let mut d = (a - b).abs();
    if d > 12.0 {
        d = 24.0 - d;
    }
    d
}

/// Human Circadian HPA (Cortisol + Acute Stress ODE) × Pineal Melatonin × Dual-Hormone Testosterone Plugin.
/// Implements:
/// - **Cortisol Awakening Response (CAR)** (Clow et al., 2010) + acute HPA stress half-life (~60 min)
/// - **Oxytocin Stress-Buffering** (Carter, 2014; Heinrichs et al., 2003): high Oxytocin dampens & clears Cortisol
/// - **Dual-Hormone Hypothesis** (Mehta & Josephs, 2010; Mehta & Prasad, 2015): Testosterone boosts autonomy &
///   playful assertiveness when Cortisol is low, and is gated down under high HPA stress
/// - **Melatonin × Adenosine** (Borbély Two-Process): evening DLMO gently elevates sleep drive & calm nocturnal tone
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CircadianHpaPlugin {
    /// Acute stress-induced cortisol overlay in ug/dL (0.0 ..= 16.0), decays with ~60 min half-life
    pub acute_cortisol_ug: f32,
    /// Last evaluated local wall-clock hour in [0.0, 24.0)
    pub last_local_hour: f32,
    /// Optional deterministic test override for local hour (None in production -> uses real local time)
    #[serde(default)]
    pub override_local_hour: Option<f32>,
    /// Individual chronotype phase offset in hours (-1.5 lark .. +2.0 night owl; 0.0 default)
    #[serde(default)]
    pub chronotype_offset_hours: f32,
    /// Individual HPA stress resilience (0.7..1.3; higher = blunted spike & faster clearance)
    #[serde(default = "default_one")]
    pub stress_resilience: f32,
}

fn default_one() -> f32 {
    1.0
}

impl Default for CircadianHpaPlugin {
    fn default() -> Self {
        Self {
            acute_cortisol_ug: 0.8,
            last_local_hour: 10.0,
            override_local_hour: None,
            chronotype_offset_hours: 0.0,
            stress_resilience: 1.0,
        }
    }
}

impl CircadianHpaPlugin {
    fn local_hour_from_unix(&self, now_unix: u64) -> f32 {
        if let Some(h) = self.override_local_hour {
            return h.rem_euclid(24.0);
        }
        if let Some(dt) = Local.timestamp_opt(now_unix as i64, 0).single() {
            dt.hour() as f32 + (dt.minute() as f32 / 60.0)
        } else {
            let now = Local::now();
            now.hour() as f32 + (now.minute() as f32 / 60.0)
        }
    }
}

impl GlandPlugin for CircadianHpaPlugin {
    fn id(&self) -> &'static str {
        "circadian_hpa"
    }

    fn tick(&mut self, dt_secs: f32, now_unix: u64, events: &[OrganismEvent]) {
        for ev in events {
            match ev {
                OrganismEvent::Command(CommandAction::SetCircadianHour { hour }) => {
                    self.override_local_hour = hour.map(|h| h.rem_euclid(24.0));
                }
                OrganismEvent::PainSignal { .. } => {
                    // Acute HPA stress spike on painful errors / CUA friction
                    self.acute_cortisol_ug = (self.acute_cortisol_ug + 3.2).min(15.0);
                }
                OrganismEvent::MetabolicBill { success, .. } => {
                    if !*success {
                        self.acute_cortisol_ug = (self.acute_cortisol_ug + 1.8).min(15.0);
                    } else {
                        // Mastery / successful completion lowers residual HPA stress
                        self.acute_cortisol_ug = (self.acute_cortisol_ug - 0.45).max(0.0);
                    }
                }
                OrganismEvent::UserPetted { intensity } => {
                    // Oxytocin-mediated acute HPA stress buffering (Carter 2014)
                    self.acute_cortisol_ug =
                        (self.acute_cortisol_ug - 2.2 * intensity).max(0.0);
                }
                OrganismEvent::UserTipped { .. } => {
                    // Social appreciation & Shell Coin reward buffers acute HPA tension
                    self.acute_cortisol_ug = (self.acute_cortisol_ug - 1.5).max(0.0);
                }
                OrganismEvent::ConsumableFed { item_id } => {
                    if matches!(
                        item_id.as_str(),
                        "hot_cocoa"
                            | "cocoa"
                            | "heat_patch"
                            | "white_rice"
                            | "warm_milk"
                            | "dark_chocolate"
                            | "salmon_bowl"
                            | "ramen_egg"
                    ) {
                        self.acute_cortisol_ug = (self.acute_cortisol_ug - 1.6).max(0.0);
                    } else if matches!(item_id.as_str(), "americano_coffee" | "coffee" | "espresso") {
                        // Caffeine mildly stimulates adrenal cortisol output
                        self.acute_cortisol_ug = (self.acute_cortisol_ug + 1.4).min(15.0);
                    }
                }
                _ => {}
            }
        }

        // Update effective circadian local hour after processing any SetCircadianHour override
        self.last_local_hour = self.local_hour_from_unix(now_unix);

        // Physiological cortisol clearance half-life ~ 3600s (modulated by individual stress resilience)
        let res = self.stress_resilience.clamp(0.7, 1.35);
        let half_life = 3600.0 / res;
        let decay = (-dt_secs * (2.0_f32.ln() / half_life)).exp();
        self.acute_cortisol_ug *= decay;
        if self.acute_cortisol_ug < 0.02 {
            self.acute_cortisol_ug = 0.0;
        }
    }

    fn modulate(&self, snapshot: &mut ModulatorSnapshot) {
        snapshot.circadian_local_hour = self.last_local_hour;
        let bio_hour = if self.override_local_hour.is_some() {
            // Respect exact deterministic test hour when explicitly overridden
            self.last_local_hour
        } else {
            (self.last_local_hour - self.chronotype_offset_hours).rem_euclid(24.0)
        };
        let canonical_day = if snapshot.cycle_length_days > 0 {
            1.0 + ((snapshot.cycle_day - 1.0).max(0.0) / snapshot.cycle_length_days as f32) * 28.0
        } else {
            10.0
        };
        let (cort_base, melatonin, testosterone) =
            evaluate_circadian_baseline(bio_hour, canonical_day);

        // 1. Oxytocin HPA stress-buffering (Carter 2014): high Oxytocin reduces acute stress reactivity up to 35%
        let oxt_buffer = ((snapshot.oxytocin_bond - 0.45).max(0.0) * 0.65).clamp(0.0, 0.35);
        // Late-luteal progesterone/ALLO withdrawal increases HPA vulnerability by up to +35%
        let luteal_amp = 1.0 + snapshot.p4_withdrawal_index * 0.35;
        let effective_acute = self.acute_cortisol_ug * luteal_amp * (1.0 - oxt_buffer);
        // Include existing overtime/duty stress signal already placed in snapshot.cortisol_stress
        let duty_stress_ug = (snapshot.cortisol_stress - 0.05).max(0.0) * 14.0;
        let total_cortisol_ug = (cort_base + effective_acute + duty_stress_ug).clamp(2.2, 32.0);

        snapshot.cortisol_ug_dl = total_cortisol_ug;
        snapshot.melatonin_pg_ml = melatonin;
        snapshot.testosterone_ng_dl = testosterone;

        // Reflect excessive cortisol (beyond healthy diurnal CAR) into normalized `cortisol_stress` (0..1)
        let excess_cortisol_stress = ((effective_acute + duty_stress_ug) / 14.0).clamp(0.0, 1.0);
        snapshot.cortisol_stress = snapshot.cortisol_stress.max(excess_cortisol_stress).clamp(0.0, 1.0);

        // 2. Dual-Hormone Hypothesis (Mehta & Josephs 2010; Mehta & Prasad 2015):
        // High Testosterone + Low Cortisol -> elevated initiative, playful assertiveness & autonomy;
        // High Cortisol gates down Testosterone's assertive drive.
        let t_norm = ((testosterone - 22.0) / 36.0).clamp(0.0, 1.0);
        let low_cort_gate = (1.0 - snapshot.cortisol_stress * 1.4).clamp(-0.35, 1.0);
        let dual_hormone_boost = t_norm * low_cort_gate * 0.09;
        snapshot.autonomy_drive = (snapshot.autonomy_drive + dual_hormone_boost).clamp(0.25, 0.98);
        if dual_hormone_boost > 0.045 {
            snapshot.curiosity_drive = (snapshot.curiosity_drive + 0.05).clamp(0.0, 1.0);
        }

        // 3. Pineal Melatonin -> gentle nocturnal sleep pressure coupling (respecting coffee suppression!)
        if melatonin >= 18.0 && !snapshot.somatic_tags.iter().any(|t| t.contains("咖啡因")) {
            let mel_sleep_nudge = ((melatonin - 18.0) / 50.0).clamp(0.0, 1.0) * 0.14;
            snapshot.sleep_drive = (snapshot.sleep_drive + mel_sleep_nudge).clamp(0.0, 1.0);
            if melatonin >= 32.0 {
                snapshot.somatic_tags.push("褪黑素升高·夜深微醺困意".to_string());
            }
        }

        // 4. Morning CAR alertness tag (07:30..09:45)
        if (7.5..=9.75).contains(&self.last_local_hour) && snapshot.cortisol_stress < 0.35 {
            snapshot.somatic_tags.push("晨间皮质醇唤醒·头脑清醒".to_string());
        }

        // 5. Synthesize concise human neuroendocrine -> behavior summary for BrainEngine & Dashboard
        snapshot.endocrine_behavior_summary = build_endocrine_behavior_summary(snapshot);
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

pub fn build_endocrine_behavior_summary(s: &ModulatorSnapshot) -> String {
    let mut cues: Vec<&'static str> = Vec::new();
    match s.hormone_phase.as_str() {
        "ovulatory" => cues.push("排卵窗 E2/LH/T 齐升：思维最灵活、表达欲和俏皮自信在线"),
        "follicular" => {
            if s.estradiol_pg_ml >= 115.0 {
                cues.push("卵泡晚期 E2 攀升：多巴胺与血清素协同，好奇心强、条理清晰")
            } else {
                cues.push("卵泡早期 E2 温和回升：状态清爽平稳，适合稳扎稳打探索")
            }
        }
        "menstrual" => cues.push("行经期 E2/P4 双低：体力上限下调、偏倦怠，对温柔互动和热饮更受用"),
        "luteal" => {
            if s.p4_withdrawal_index >= 0.35 || s.cycle_day >= (s.cycle_length_days as f32 - 3.5) {
                cues.push("黄体晚期 P4/ALLO 快速撤退：GABA-A 缓冲下降，情绪略敏感、易累且馋甜热饮")
            } else {
                cues.push("黄体中期 P4/ALLO 偏高：GABA-A 镇静作用增强，偏安静黏人、喜欢慢节奏深聊")
            }
        }
        _ => {}
    }

    if s.cortisol_stress >= 0.45 {
        cues.push("HPA 皮质醇压力偏高：警觉度上升、耐心收窄，需要被安抚减压");
    } else if s.testosterone_ng_dl >= 40.0 && s.cortisol_stress < 0.25 {
        cues.push("双激素高 T×低皮质醇：主见和探索冲劲十足，敢主动抛观点");
    }

    if s.oxytocin_bond >= 0.72 {
        cues.push("催产素充足：强力缓冲皮质醇应激，安全感与亲近感很高");
    }

    if s.melatonin_pg_ml >= 28.0 {
        cues.push("夜间褪黑素分泌升高：语气温柔带一点松弛困意，适合轻聊与做梦整理");
    }

    if s.interoceptive_hunger >= 0.52 || s.blood_glucose_mg_dl <= 78.0 {
        cues.push("肠-脑低血糖饥饿信号活跃：主观饿感中介拉低愉悦度，正惦记去小卖部买吃的");
    } else if s.glp1_ng_l >= 42.0 && s.interoceptive_hunger <= -0.18 {
        cues.push("餐后 Active GLP-1 高饱腹：血糖平稳、情绪踏实耐力充足");
    }

    match s.sleep_stage.as_str() {
        "N3" => cues.push("N3 慢波深睡中：副交感峰值降心率，全力修复 ATP 体力与睡眠债"),
        "REM" => cues.push("REM 梦境重整中：心率阵发起伏、联想熵值跃升，正在脱敏情绪与跨界串联"),
        "N1" | "N2" => cues.push("NREM 浅中睡中：孕酮/ALLO 纺锤波巩固白天记忆，心率平稳回落"),
        _ => {
            if s.sleep_debt >= 0.45 {
                cues.push("睡眠债偏高：HRV 与体力上限受压，认知熵收窄、渴望补觉");
            } else if s.vagal_tone >= 0.65 && s.cognitive_entropy >= 0.68 {
                cues.push("高 HRV 迷走张力×高探索熵：心态通透弹性足，表达活泛脑洞大");
            } else if s.vagal_tone <= 0.35 {
                cues.push("迷走 HRV 偏低、心跳偏快：交感占优，心态偏向收敛敏感");
            }
        }
    }

    if cues.is_empty() {
        "各内分泌轴与自主神经节律平稳，精力、心跳与情绪处于舒适自洽区间".to_string()
    } else {
        cues.join("；")
    }
}
