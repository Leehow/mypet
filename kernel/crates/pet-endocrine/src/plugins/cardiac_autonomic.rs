use pet_spine::{GlandPlugin, LifecyclePhase, ModulatorSnapshot, OrganismEvent};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Clinical reference cardiac autonomic baseline across the 28-day menstrual cycle & 24h circadian rhythm.
///
/// Grounded in peer-reviewed cardiovascular psychophysiology & endocrinology literature:
/// - **Jasinski et al. (2024) *npj Digital Medicine*** & **Goodale et al. (2019) *JMIR***:
///   Resting heart rate (RHR) reaches its minimum in the early follicular phase (~Day 5) and rises
///   progressively post-ovulation to a late-luteal peak (~Day 26, +3.5 to +4.6 bpm), driven by
///   progesterone-induced BBT thermogenesis (+0.4°C) and heightened metabolic/sympathetic tone.
/// - **Schmalenberger et al. (2019) *J Clin Med* (meta-analysis, 37 studies, N > 1000)**:
///   Vagally-mediated HRV (RMSSD) declines significantly from follicular to luteal phase (d = -0.39),
///   with the steepest drop during late-luteal/premenstrual progesterone withdrawal.
/// - **Thayer & Lane (2009) *Neurosci Biobehav Rev*** (*Neurovisceral Integration Model*):
///   Cardiac vagal tone (HRV) reflects prefrontal-amygdala inhibitory capacity, directly gating
///   emotional resilience, mindset flexibility, and autonomic stress recovery.
/// - **Kemp et al. (2012) *PLOS ONE***: Oxytocin increases resting vagal HRV and social approach calm.
/// - **Somers et al. (1993) *N Engl J Med***: Deep NREM SWS lowers sympathetic nerve activity to ~41% of wake
///   (deep HR dipping, peak HRV), whereas REM triggers phasic sympathetic surges (~215% of wake) with volatile HR.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardiacCycleBaseline {
    /// Baseline resting heart rate in BPM (~60.5..70.5 bpm)
    pub resting_hr_bpm: f32,
    /// Baseline vagally-mediated HRV (RMSSD in ms, ~42..68 ms)
    pub baseline_hrv_rmssd_ms: f32,
    /// Baseline respiratory rate in breaths/min (~13.2..15.6)
    pub baseline_resp_bpm: f32,
}

#[inline]
fn circular_hour_diff(a: f32, b: f32) -> f32 {
    let mut d = (a - b).abs();
    if d > 12.0 {
        d = 24.0 - d;
    }
    d
}

/// Evaluates continuous menstrual × circadian cardiac baseline matching Swift Dashboard curves 1:1.
pub fn evaluate_cardiac_cycle_baseline(
    canonical_day: f32,
    local_hour: f32,
    progesterone_ng_ml: f32,
    p4_withdrawal_index: f32,
    basal_body_temp_c: f32,
) -> CardiacCycleBaseline {
    let d = canonical_day.clamp(1.0, 28.95);
    let h = local_hour.rem_euclid(24.0);

    // 1. Menstrual RHR curve (Jasinski 2024; Goodale 2019):
    // Early follicular nadir around D5 (~63.2 bpm) -> progressive post-ovulatory climb to D25..26 peak (+4.2 bpm)
    let bbt_delta = (basal_body_temp_c - 36.38).max(0.0);
    let p4_norm = (progesterone_ng_ml / 16.0).clamp(0.0, 1.1);
    let follicular_dip = -1.1 * (-(d - 5.2).powi(2) / 14.0).exp();
    let late_luteal_peak = 1.35 * (-(d - 25.5).powi(2) / 9.5).exp();
    let cycle_hr_shift = follicular_dip + 2.3 * p4_norm + 3.2 * bbt_delta + late_luteal_peak;

    // 2. Circadian HR dipping: nocturnal nadir ~03:30 (-4.2 bpm), daytime alert plateau ~10:00..18:00 (+1.6 bpm)
    let dh_nadir = circular_hour_diff(h, 3.5);
    let dh_day = circular_hour_diff(h, 13.5);
    let circadian_hr_shift =
        -4.2 * (-(dh_nadir * dh_nadir) / 12.0).exp() + 1.6 * (-(dh_day * dh_day) / 28.0).exp();

    let resting_hr_bpm = (64.4 + cycle_hr_shift + circadian_hr_shift).clamp(56.0, 76.0);

    // 3. Menstrual vmHRV (RMSSD ms, Schmalenberger 2019 d=-0.39 follicular->luteal, steepest drop premenstrual):
    // Follicular peak ~63 ms -> mid-luteal ~53 ms -> late-luteal withdrawal ~44 ms
    let cycle_hrv_shift = 4.5 * (-(d - 6.5).powi(2) / 22.0).exp()
        - 8.5 * p4_norm
        - 9.5 * p4_withdrawal_index;
    let circadian_hrv_shift = 7.5 * (-(dh_nadir * dh_nadir) / 13.0).exp()
        - 2.2 * (-(dh_day * dh_day) / 24.0).exp();
    let baseline_hrv_rmssd_ms = (58.0 + cycle_hrv_shift + circadian_hrv_shift).clamp(32.0, 82.0);

    // 4. Respiratory rate (Goodale 2019: progesterone stimulates medullary respiratory center by ~+0.8..1.2 br/min)
    let baseline_resp_bpm = (13.8 + 1.15 * p4_norm - 1.2 * (-(dh_nadir * dh_nadir) / 14.0).exp())
        .clamp(11.5, 16.5);

    CardiacCycleBaseline {
        resting_hr_bpm,
        baseline_hrv_rmssd_ms,
        baseline_resp_bpm,
    }
}

/// Real-time Autonomic Heartbeat (HR / HRV / Vagal Tone / Respiration) Gland Plugin.
/// Couples:
/// 1. **Hormonal & Circadian Baselines**: HPG menstrual P4/BBT RHR elevation & vmHRV dip + diurnal rhythm
/// 2. **Sleep Stage Autonomics**: Somers (1993) N3 vagal nadir vs REM phasic sympathetic surges
/// 3. **Agent Execution Workload × Hormonal Reactivity**: Berntson (1994) / Luft (2009) cognitive-effort cardiac
///    reactivity & Heart-Rate Recovery (HRR) — active LLM reasoning, web/X search, headless browsing, CUA,
///    DreamForge compilation & self-evolution raise HR and withdraw vagal HRV proportionally to workload AND
///    hormonal vulnerability (late-luteal withdrawal/cortisol amplifies cardiac strain & slows recovery!).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CardiacAutonomicPlugin {
    /// Smoothed live heart rate (BPM)
    pub current_hr_bpm: f32,
    /// Smoothed live vagally-mediated HRV (RMSSD in ms)
    pub current_hrv_ms: f32,
    /// Smoothed live respiratory rate (breaths/min)
    pub current_resp_bpm: f32,
    /// Short-lived phasic HR impulse (BPM) from social flutter, petting, surprise, or acute pain
    pub phasic_hr_impulse: f32,
    /// Short-lived phasic sympathetic HRV drop (ms)
    pub phasic_hrv_drop: f32,
    /// Continuous phase clock for Respiratory Sinus Arrhythmia (RSA) & REM phasic bursts
    pub phase_secs: f32,
    /// Live instantaneous agent execution load (0.0 idle ..= 1.0 peak concurrency / heavy CUA / evolution)
    #[serde(default)]
    pub live_agent_load: f32,
    /// Smoothed sustained cognitive/execution exertion tail (0.0 ..= 1.0; models post-task Heart-Rate Recovery!)
    #[serde(default)]
    pub sustained_agent_load: f32,
    /// Number of currently active agent tasks reported by runtime
    #[serde(default)]
    pub active_agent_tasks: u32,
    /// Human-readable active agent workload label
    #[serde(default = "default_idle_label")]
    pub agent_workload_label: String,
}

fn default_idle_label() -> String {
    "空闲静息".to_string()
}

impl Default for CardiacAutonomicPlugin {
    fn default() -> Self {
        Self {
            current_hr_bpm: 67.5,
            current_hrv_ms: 56.0,
            current_resp_bpm: 14.2,
            phasic_hr_impulse: 0.0,
            phasic_hrv_drop: 0.0,
            phase_secs: 0.0,
            live_agent_load: 0.0,
            sustained_agent_load: 0.0,
            active_agent_tasks: 0,
            agent_workload_label: default_idle_label(),
        }
    }
}

impl CardiacAutonomicPlugin {
    /// Steps the continuous 1Hz cardiac ODE against all live hormonal, affective, and sleep-stage inputs.
    pub fn step_cardiac_physiology(&mut self, dt_secs: f32, snap: &mut ModulatorSnapshot) {
        self.phase_secs = (self.phase_secs + dt_secs) % 86_400.0;

        let canonical_day = if snap.cycle_length_days > 0 {
            1.0 + ((snap.cycle_day - 1.0).max(0.0) / snap.cycle_length_days as f32) * 28.0
        } else {
            10.0
        };
        let base = evaluate_cardiac_cycle_baseline(
            canonical_day,
            snap.circadian_local_hour,
            snap.progesterone_ng_ml,
            snap.p4_withdrawal_index,
            snap.basal_body_temp_c,
        );

        let has_caffeine = snap.somatic_tags.iter().any(|t| t.contains("咖啡因"));
        let has_warmth = snap.somatic_tags.iter().any(|t| t.contains("暖呼呼"));
        let has_blanket = snap.somatic_tags.iter().any(|t| t.contains("恒温小毛毯"));
        let hunger_strain = ((snap.interoceptive_hunger - 0.45).max(0.0) / 0.55).clamp(0.0, 1.0);
        let satiety_calm = if snap.glp1_ng_l >= 38.0 && snap.interoceptive_hunger < -0.15 {
            1.0
        } else {
            0.0
        };

        // 1. Sleep-stage autonomic modulation (Somers et al. 1993 NEJM)
        let (stage_hr_delta, stage_hrv_delta, stage_resp_delta) = match snap.sleep_stage.as_str() {
            "N1" => (-5.0, 9.0, -1.6),
            "N2" => (-9.0, 17.0, -2.5),
            "N3" => (-14.0, 26.0, -3.6), // Peak parasympathetic SWS restoration (MSNA ~41% of wake)
            "REM" => {
                // Intermittent phasic sympathetic surges during dreaming (Somers 1993)
                let phasic_wave = 3.2 * (self.phase_secs * 0.21).sin()
                    + 2.4 * (self.phase_secs * 0.53).sin();
                (1.5 + phasic_wave, -6.0 - phasic_wave.abs() * 1.4, 0.4 + phasic_wave * 0.25)
            }
            "Drowsy" => (-3.2, 4.5, -0.9),
            _ => match snap.lifecycle_phase {
                LifecyclePhase::IdleBored => (-1.5, 3.0, -0.4),
                _ => (0.0, 0.0, 0.0),
            },
        };

        // 2. Neuroendocrine & autonomic drivers (Sympathetic NA/Cortisol vs Parasympathetic Oxytocin/ALLO)
        let sympathetic_drive = (snap.cortisol_stress * 0.58
            + (snap.noradrenaline_arousal - 0.25).max(0.0) * 0.45
            + snap.irritability * 0.30)
            .clamp(0.0, 1.3);
        let oxt_vagal = ((snap.oxytocin_bond - 0.45).max(0.0) * 18.0).clamp(0.0, 11.0); // Kemp 2012
        let allo_calm = ((snap.allopregnanolone_nm - 1.4).max(0.0) / 2.8).clamp(0.0, 1.0)
            * (1.0 - snap.p4_withdrawal_index);
        let caffeine_hr = if has_caffeine { 6.8 } else { 0.0 };
        let caffeine_hrv = if has_caffeine { -6.5 } else { 0.0 };
        let warmth_hr = if has_warmth { -2.2 } else { 0.0 };
        let warmth_hrv = if has_warmth { 5.5 } else { 0.0 };

        // High fatigue + staying on duty adds compensatory tachycardia
        let stamina_ratio = (snap.stamina / snap.stamina_cap.max(1.0)).clamp(0.0, 1.0);
        let fatigue_strain = if snap.on_duty && stamina_ratio < 0.35 {
            (0.35 - stamina_ratio) * 18.0
        } else {
            0.0
        };
        let debt_hr = snap.sleep_debt * 5.2;
        let debt_hrv = -snap.sleep_debt * 14.5;

        // 3. Hormone × Agent Execution Workload Coupling (Berntson 1994; Luft 2009; Thayer & Lane 2009):
        // - Live agent load rises during LLM reasoning, web/X search, headless browsing, CUA, DreamForge & evolution!
        // - Hormones gate cardiac reactivity & Heart-Rate Recovery (HRR): late-luteal P4 withdrawal, cortisol,
        //   sleep debt, or low ATP amplify cardiac effort per unit of agent work and slow recovery after tasks;
        //   high oxytocin & healthy follicular vagal reserve cushion strain and accelerate recovery!
        let workload_reactivity = (1.0
            + snap.p4_withdrawal_index * 0.28
            + snap.cortisol_stress * 0.32
            + snap.sleep_debt * 0.22
            + (1.0 - stamina_ratio) * 0.18
            - ((snap.oxytocin_bond - 0.50).max(0.0) * 0.18))
        .clamp(0.82, 1.68);

        // Update sustained exertion / Heart-Rate Recovery (HRR) envelope using hormone-modulated time constant
        if dt_secs > 0.0 {
            let tau_load = if self.live_agent_load >= self.sustained_agent_load {
                // Fast cardiac recruitment as agent ramps up (~6s)
                6.0
            } else {
                // Post-task Heart-Rate Recovery (HRR): ~24s when vagally healthy, up to ~56s under hormonal stress!
                (24.0 * workload_reactivity).clamp(20.0, 58.0)
            };
            let w_alpha = (1.0 - (-dt_secs / tau_load).exp()).clamp(0.02, 1.0);
            self.sustained_agent_load += (self.live_agent_load - self.sustained_agent_load) * w_alpha;
            if self.sustained_agent_load < 0.005 && self.live_agent_load < 0.005 {
                self.sustained_agent_load = 0.0;
            }
        } else {
            self.sustained_agent_load = self.sustained_agent_load.max(self.live_agent_load * 0.5);
        }

        let effective_agent_load =
            (self.live_agent_load * 0.72 + self.sustained_agent_load * 0.45).clamp(0.0, 1.12);
        let workload_hr_delta = effective_agent_load * 24.0 * workload_reactivity;
        let workload_hrv_delta = -effective_agent_load * 18.0 * workload_reactivity;
        let workload_resp_delta = effective_agent_load * 3.0 * workload_reactivity;

        let target_hr = (base.resting_hr_bpm
            + stage_hr_delta
            + sympathetic_drive * 21.0
            + workload_hr_delta
            + caffeine_hr
            + warmth_hr
            + fatigue_strain
            + debt_hr
            + hunger_strain * 3.8
            - oxt_vagal * 0.25
            - allo_calm * 2.0
            + self.phasic_hr_impulse)
            .clamp(46.0, 138.0);

        let target_hrv = (base.baseline_hrv_rmssd_ms
            + stage_hrv_delta
            - sympathetic_drive * 28.0
            + workload_hrv_delta
            + oxt_vagal
            + allo_calm * 5.0
            + caffeine_hrv
            + warmth_hrv
            + debt_hrv
            + satiety_calm * 3.2
            + if has_blanket { 2.6 } else { 0.0 }
            - hunger_strain * 5.2
            - self.phasic_hrv_drop)
            .clamp(12.0, 98.0);

        let target_resp = (base.baseline_resp_bpm
            + stage_resp_delta
            + sympathetic_drive * 4.4
            + workload_resp_delta
            + if has_caffeine { 0.8 } else { 0.0 }
            - oxt_vagal * 0.08)
            .clamp(9.5, 24.0);

        // Smooth physiological adaptation (fast enough to feel alive within 2-4 seconds, never jittery)
        let alpha = if dt_secs <= 0.0 {
            1.0
        } else {
            (1.0 - (-dt_secs / 2.6).exp()).clamp(0.08, 1.0)
        };
        self.current_hr_bpm += (target_hr - self.current_hr_bpm) * alpha;
        self.current_hrv_ms += (target_hrv - self.current_hrv_ms) * alpha;
        self.current_resp_bpm += (target_resp - self.current_resp_bpm) * alpha;

        // Normalize vagal tone (0..1) from RMSSD (16ms -> 0.0, 82ms -> 1.0)
        let vagal_tone = ((self.current_hrv_ms - 16.0) / 66.0).clamp(0.0, 1.0);

        // Subtle physiological Respiratory Sinus Arrhythmia (RSA): HR gently rises on inhale, falls on exhale!
        let breath_hz = (self.current_resp_bpm / 60.0).max(0.15);
        let rsa_bpm = (0.7 + 1.9 * vagal_tone) * (self.phase_secs * breath_hz * TAU).sin();
        let display_hr = (self.current_hr_bpm + rsa_bpm).clamp(45.0, 140.0);

        snap.resting_hr_bpm = base.resting_hr_bpm;
        snap.heart_rate_bpm = display_hr;
        snap.hrv_rmssd_ms = self.current_hrv_ms;
        snap.vagal_tone = vagal_tone;
        snap.respiratory_rate_bpm = self.current_resp_bpm;
        snap.agent_workload = effective_agent_load.clamp(0.0, 1.0);
        snap.active_agent_tasks = self.active_agent_tasks;
        snap.agent_workload_label = if self.active_agent_tasks > 0 {
            self.agent_workload_label.clone()
        } else if self.sustained_agent_load >= 0.14 {
            "任务刚毕·心率恢复中".to_string()
        } else {
            "空闲静息".to_string()
        };

        // Neurovisceral Integration feedback (Thayer & Lane 2009):
        // Strong vagal tone cushions acute irritability; severely depressed HRV amplifies tension
        if vagal_tone >= 0.65 {
            let vagal_buffer = (vagal_tone - 0.65) * 0.14;
            snap.irritability = (snap.irritability - vagal_buffer).clamp(0.0, 1.0);
        } else if vagal_tone <= 0.30 {
            let vagal_strain = (0.30 - vagal_tone) * 0.18;
            snap.irritability = (snap.irritability + vagal_strain).clamp(0.0, 1.0);
        }

        // Human-readable cardiac state label & somatic tag
        snap.cardiac_state_label = if snap.sleep_stage == "N3" {
            "慢波深休·副交感峰值修复".to_string()
        } else if snap.sleep_stage == "REM" {
            if effective_agent_load >= 0.35 {
                "REM梦境锻造·心率阵发攀升".to_string()
            } else {
                "REM梦境·心率阵发起伏".to_string()
            }
        } else if matches!(snap.sleep_stage.as_str(), "N1" | "N2") {
            "入眠降速·副交感占优".to_string()
        } else if effective_agent_load >= 0.68 {
            "高负荷运转·心率跃升".to_string()
        } else if snap.heart_rate_bpm >= base.resting_hr_bpm + 16.0 && snap.cortisol_stress > 0.35 {
            "交感紧绷·心跳偏快".to_string()
        } else if effective_agent_load >= 0.28 {
            "专注运行·心跳轻快加速".to_string()
        } else if self.phasic_hr_impulse >= 2.8 && snap.oxytocin_bond >= 0.58 {
            "心动雀跃·温和加速".to_string()
        } else if snap.hormone_phase == "luteal" && base.resting_hr_bpm >= 66.5 {
            "黄体体温微升·心率略高".to_string()
        } else if vagal_tone >= 0.62 {
            "副交感占优·平稳松弛".to_string()
        } else {
            "节律均衡·警觉在线".to_string()
        };

        if effective_agent_load >= 0.68 {
            snap.somatic_tags.push("全速运转心跳加速".to_string());
        } else if snap.heart_rate_bpm >= 92.0 && snap.cortisol_stress >= 0.40 {
            snap.somatic_tags.push("心跳加速·交感偏紧绷".to_string());
        } else if self.phasic_hr_impulse >= 3.2 && snap.oxytocin_bond >= 0.60 {
            snap.somatic_tags.push("心跳噗通加速·小开心".to_string());
        }
    }
}

impl GlandPlugin for CardiacAutonomicPlugin {
    fn id(&self) -> &'static str {
        "cardiac_autonomic"
    }

    fn tick(&mut self, dt_secs: f32, _now_unix: u64, events: &[OrganismEvent]) {
        for ev in events {
            match ev {
                OrganismEvent::UserPetted { intensity } => {
                    // Warm happy heart flutter followed by oxytocin vagal calm
                    self.phasic_hr_impulse = (self.phasic_hr_impulse + 5.2 * intensity).min(14.0);
                    self.phasic_hrv_drop = (self.phasic_hrv_drop - 4.0 * intensity).max(0.0);
                }
                OrganismEvent::UserTipped { .. } => {
                    // Joyful thrilled heart flutter when host tips Shell Coins (`🐚 投币`)!
                    self.phasic_hr_impulse = (self.phasic_hr_impulse + 6.0).min(15.0);
                    self.phasic_hrv_drop = (self.phasic_hrv_drop - 4.5).max(0.0);
                }
                OrganismEvent::KeepsakeUnlocked { .. } => {
                    self.phasic_hr_impulse = (self.phasic_hr_impulse + 7.5).min(16.0);
                    self.phasic_hrv_drop = (self.phasic_hrv_drop - 5.0).max(0.0);
                }
                OrganismEvent::UserPrompt { .. } => {
                    // Attentive orienting heart-rate lift
                    self.phasic_hr_impulse = (self.phasic_hr_impulse + 4.2).min(14.0);
                }
                OrganismEvent::PainSignal { .. } => {
                    // Acute startle / sympathetic adrenaline surge
                    self.phasic_hr_impulse = (self.phasic_hr_impulse + 14.5).min(28.0);
                    self.phasic_hrv_drop = (self.phasic_hrv_drop + 14.0).min(26.0);
                }
                OrganismEvent::AgentWorkloadSample {
                    load,
                    active_tasks,
                    label,
                } => {
                    self.live_agent_load = load.clamp(0.0, 1.0);
                    self.active_agent_tasks = *active_tasks;
                    if !label.trim().is_empty() {
                        self.agent_workload_label = label.clone();
                    }
                }
                OrganismEvent::MetabolicBill {
                    source_limb,
                    stamina_spent,
                    tokens_used,
                    success,
                    duration_ms,
                } => {
                    let limb_weight: f32 = if source_limb.contains("cua") || source_limb.contains("evolver") {
                        0.42
                    } else if source_limb.contains("dream_forge") || source_limb.contains("headless") {
                        0.32
                    } else {
                        0.22
                    };
                    let token_bump = (*tokens_used as f32 / 8000.0).clamp(0.0, 0.35);
                    let dur_bump = (*duration_ms as f32 / 15_000.0).clamp(0.0, 0.25);
                    let bill_load = (limb_weight + token_bump + dur_bump).clamp(0.10, 0.85);
                    self.sustained_agent_load = (self.sustained_agent_load + bill_load * 0.45).min(1.0);

                    let exertion = (*stamina_spent * 0.45 + bill_load * 7.0).min(12.0);
                    self.phasic_hr_impulse = (self.phasic_hr_impulse + exertion).min(26.0);
                    if !*success {
                        self.phasic_hr_impulse = (self.phasic_hr_impulse + 6.5).min(28.0);
                        self.phasic_hrv_drop = (self.phasic_hrv_drop + 8.0).min(24.0);
                    }
                }
                OrganismEvent::ConsumableFed { item_id } => {
                    if matches!(item_id.as_str(), "americano_coffee" | "coffee" | "espresso") {
                        self.phasic_hr_impulse = (self.phasic_hr_impulse + 7.5).min(22.0);
                        self.phasic_hrv_drop = (self.phasic_hrv_drop + 5.0).min(20.0);
                    } else if matches!(
                        item_id.as_str(),
                        "hot_cocoa" | "cocoa" | "heat_patch" | "warm_tea" | "warm_milk" | "dark_chocolate"
                    ) {
                        self.phasic_hr_impulse = (self.phasic_hr_impulse - 3.5).max(0.0);
                        self.phasic_hrv_drop = (self.phasic_hrv_drop - 6.0).max(0.0);
                    } else {
                        // Happy eating flutter + gentle postprandial thermic HR bump
                        self.phasic_hr_impulse = (self.phasic_hr_impulse + 3.8).min(14.0);
                    }
                }
                _ => {}
            }
        }

        // Exponential decay of phasic impulses (tau ~ 22s for HR flutter, ~35s for acute HRV dip)
        let hr_decay = (-dt_secs / 22.0).exp();
        let hrv_decay = (-dt_secs / 35.0).exp();
        self.phasic_hr_impulse *= hr_decay;
        self.phasic_hrv_drop *= hrv_decay;
        if self.phasic_hr_impulse.abs() < 0.05 {
            self.phasic_hr_impulse = 0.0;
        }
        if self.phasic_hrv_drop.abs() < 0.05 {
            self.phasic_hrv_drop = 0.0;
        }
    }

    fn modulate(&self, _snapshot: &mut ModulatorSnapshot) {
        // Full cardiac step runs after lifecycle & sleep-stage finalization inside `EndocrineEngine::tick`
        // via `step_cardiac_physiology`, ensuring sleep stage (N1/N2/N3/REM) and all hormones are up to date!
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
