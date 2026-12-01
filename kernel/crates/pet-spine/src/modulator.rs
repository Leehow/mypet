use crate::shop::ShopReceipt;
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

    // --- Human Multi-Axis Clinical Neuroendocrine Biomarkers (Endocrine v2.0) ---
    /// Current continuous day in the infradian menstrual cycle (1.0 ..= cycle_length_days)
    #[serde(default = "default_cycle_day")]
    pub cycle_day: f32,
    #[serde(default = "default_cycle_len")]
    pub cycle_length_days: u32,
    /// HPG Axis: Estradiol E2 in pg/mL (Stricker et al. 2006 reference: ~25..340 pg/mL)
    #[serde(default = "default_e2")]
    pub estradiol_pg_ml: f32,
    /// HPG Axis: Progesterone P4 in ng/mL (Stricker et al. 2006 reference: ~0.2..16.5 ng/mL)
    #[serde(default = "default_p4")]
    pub progesterone_ng_ml: f32,
    /// HPG Axis: Luteinizing Hormone LH in mIU/mL (~4..52 mIU/mL, sharp Day ~14 ovulatory surge)
    #[serde(default = "default_lh")]
    pub lh_miu_ml: f32,
    /// HPG Axis: Follicle-Stimulating Hormone FSH in mIU/mL (~3..14 mIU/mL)
    #[serde(default = "default_fsh")]
    pub fsh_miu_ml: f32,
    /// Progesterone-derived GABA-A positive allosteric neurosteroid Allopregnanolone in nM (~0.3..4.2 nM)
    #[serde(default = "default_allo")]
    pub allopregnanolone_nm: f32,
    /// Late-luteal progesterone/allopregnanolone withdrawal stress index (0..1, Bäckström et al. 2014)
    #[serde(default)]
    pub p4_withdrawal_index: f32,
    /// Biphasic basal body temperature in °C (~36.35 follicular -> ~36.80 luteal)
    #[serde(default = "default_bbt")]
    pub basal_body_temp_c: f32,
    /// HPA Axis: Circadian + acute stress Cortisol in ug/dL (CAR peak ~18-22, nadir ~2.5-4, Clow et al. 2010)
    #[serde(default = "default_cortisol_ug")]
    pub cortisol_ug_dl: f32,
    /// Pineal Circadian Axis: Melatonin in pg/mL (daytime ~2-4, nocturnal peak ~65, Borbély Two-Process)
    #[serde(default = "default_melatonin")]
    pub melatonin_pg_ml: f32,
    /// HPG/Adrenal Androgen: Female physiological Testosterone in ng/dL (~18..68 ng/dL, Dual-Hormone Mehta & Prasad 2015)
    #[serde(default = "default_testosterone")]
    pub testosterone_ng_dl: f32,
    /// Concise human-readable summary of how current endocrine state shapes cognition/mood/behavior
    #[serde(default)]
    pub endocrine_behavior_summary: String,

    // --- Autonomic Cardiac System (Endocrine v3.0: HR / HRV / Vagal Tone / Respiration) ---
    /// Live instantaneous heart rate in BPM (~46..132 bpm; includes circadian, menstrual, sleep-stage & event phasic dynamics)
    #[serde(default = "default_hr")]
    pub heart_rate_bpm: f32,
    /// Baseline resting heart rate in BPM modulated by menstrual P4/BBT (+3..4.6 bpm luteal; Jasinski 2024, Goodale 2019)
    #[serde(default = "default_rhr")]
    pub resting_hr_bpm: f32,
    /// Vagally-mediated Heart Rate Variability (RMSSD in ms, ~14..98 ms; Schmalenberger 2019, Thayer & Lane 2009)
    #[serde(default = "default_hrv")]
    pub hrv_rmssd_ms: f32,
    /// Normalized cardiac vagal / parasympathetic control index (0..1; buffers HPA stress & enables mindset flexibility)
    #[serde(default = "default_vagal")]
    pub vagal_tone: f32,
    /// Live respiratory rate in breaths/min (~9.5..22.0; drives 60Hz avatar breathing cadence)
    #[serde(default = "default_resp")]
    pub respiratory_rate_bpm: f32,
    /// Human-readable autonomic cardiac state label
    #[serde(default = "default_cardiac_label")]
    pub cardiac_state_label: String,
    /// Real-time agent cognitive/execution workload (0.0 idle ..= 1.0 peak reasoning/CUA/forging/evolution)
    #[serde(default)]
    pub agent_workload: f32,
    /// Number of currently running agent tasks (LLM stream, headless surf, CUA, DreamForge, Evolver)
    #[serde(default)]
    pub active_agent_tasks: u32,
    /// Human-readable live agent workload status
    #[serde(default = "default_workload_label")]
    pub agent_workload_label: String,

    // --- Sleep Architecture & Circadian-Hormonal Sleep Coupling (Borbély 2022; Baker & Lee 2018; Somers 1993) ---
    /// Fine-grained sleep stage: "Wake" | "Drowsy" | "N1" | "N2" | "N3" | "REM"
    #[serde(default = "default_sleep_stage")]
    pub sleep_stage: String,
    /// Instantaneous sleep depth (0.0 awake -> 0.95 deep N3 SWS; ~0.72 REM)
    #[serde(default)]
    pub sleep_depth: f32,
    /// Restorative sleep efficiency (0.45..0.98; reduced by P4 withdrawal, high cortisol, or caffeine)
    #[serde(default = "default_sleep_eff")]
    pub sleep_efficiency: f32,
    /// Accumulated homeostatic sleep debt (0..1; impairs stamina cap, HRV & mindset until repaid by N3+REM)
    #[serde(default = "default_sleep_debt")]
    pub sleep_debt: f32,
    /// N2 sleep spindle density index (0..1; boosted by mid-luteal Progesterone/Allopregnanolone on GABA-A, Baker & Lee 2018)
    #[serde(default = "default_spindle")]
    pub sleep_spindle_index: f32,
    /// Sleep fragmentation / micro-arousal risk (0..1; elevated by cortisol/CRH & late-luteal P4 withdrawal, Buckley & Schatzberg 2005)
    #[serde(default = "default_frag")]
    pub sleep_fragmentation: f32,
    /// Quality score of most recent completed sleep bout (0..1)
    #[serde(default = "default_sleep_qual")]
    pub last_sleep_quality: f32,
    /// Completed ultradian NREM->REM sleep cycles in current/recent sleep session
    #[serde(default)]
    pub sleep_cycles_completed: u32,
    /// Effective local circadian hour in [0, 24) (real wall clock or interactive preview hour)
    #[serde(default = "default_circ_hour")]
    pub circadian_local_hour: f32,

    // --- Unified Whole-Body Coupling: Stamina × Cognitive Entropy × Mindset × Animation × Speech/Voice ---
    /// Basal + sympathetic metabolic ATP burn rate multiplier (0.72..1.45; luteal BBT thermogenesis & high HR raise burn)
    #[serde(default = "default_one")]
    pub metabolic_burn_mult: f32,
    /// Physiological-cognitive exploration entropy (0..1; Aston-Jones & Cohen LC-NE gain × HRV flexibility × E2/DA × REM)
    #[serde(default = "default_mid")]
    pub cognitive_entropy: f32,
    /// Neurovisceral mindset resilience & emotion-regulation capacity (0..1; Thayer & Lane 2009; Goldstein & Walker 2014)
    #[serde(default = "default_high")]
    pub mindset_resilience: f32,
    /// Human-readable mindset label shaped by hormones × HRV × sleep
    #[serde(default = "default_mindset")]
    pub mindset_state: String,
    /// Unified 60Hz procedural rig kinetic energy multiplier (0.20..1.35)
    #[serde(default = "default_high")]
    pub motion_energy: f32,
    /// Live TTS speaking speed multiplier (0.86..1.14)
    #[serde(default = "default_one")]
    pub voice_speed_mult: f32,
    /// Live TTS speaking pitch multiplier (0.94..1.07; periovulatory E2 subtle lift, Bryant & Haselton 2009)
    #[serde(default = "default_one")]
    pub voice_pitch_mult: f32,
    /// Concrete speaking cadence, tone, and emotional expressiveness cue injected into BrainEngine
    #[serde(default)]
    pub speech_style_cue: String,

    // --- Gut-Brain Metabolic Axis & Receptor Plasticity (Kaduk 2026; Gibbons 2013; Hantsoo 2020) ---
    /// Interstitial/plasma blood glucose in mg/dL (fasting ~88, postprandial 95..138, hungry dip ~72..82; Kaduk 2026)
    #[serde(default = "default_glucose")]
    pub blood_glucose_mg_dl: f32,
    /// Plasma total ghrelin (hunger hormone) in pg/mL (post-meal ~220 -> fasting ~550..680; Gibbons 2013 Table 1)
    #[serde(default = "default_ghrelin")]
    pub ghrelin_pg_ml: f32,
    /// Plasma active GLP-1 (satiety incretin) in ng/L (fasting ~21 -> high-protein/fat meal ~55..70; Gibbons 2013)
    #[serde(default = "default_glp1")]
    pub glp1_ng_l: f32,
    /// Conscious interoceptive metabolic state (-1.0 full/sated .. +1.0 starving; mediates 68% of glucose->mood, Kaduk 2026)
    #[serde(default = "default_hunger")]
    pub interoceptive_hunger: f32,
    /// GABA-A α4/δ receptor 48h adaptation lag mismatch during rapid ALLO withdrawal (0..1; Hantsoo & Epperson 2020)
    #[serde(default)]
    pub gaba_a_receptor_mismatch: f32,
    /// Human-readable gut-brain metabolic state label
    #[serde(default = "default_metabolic_label")]
    pub metabolic_state_label: String,

    // --- Personal Shell Coin Wallet, Autonomous Shop & Wishlist Keepsakes ---
    /// DaFeiYu's personal Shell Coin allowance earned from host `🐚 投币` tips
    #[serde(default = "default_shell_coins")]
    pub shell_coins: u32,
    /// Lifetime Shell Coins earned from host tips
    #[serde(default)]
    pub total_coins_earned: u32,
    /// Lifetime tip count received from host
    #[serde(default)]
    pub total_tips_received: u32,
    /// Permanent wishlist keepsakes DaFeiYu has saved up and bought (`warm_blanket`, `coffee_corner`, `abyssal_crystal`)
    #[serde(default)]
    pub owned_keepsakes: Vec<String>,
    /// Recent shop purchase receipts (most recent first)
    #[serde(default)]
    pub recent_purchases: Vec<ShopReceipt>,
    /// Shop item ID DaFeiYu is currently physiologically craving (if any)
    #[serde(default)]
    pub current_craving_item: Option<String>,
    /// Human-readable explanation of why she wants that item right now
    #[serde(default)]
    pub current_craving_reason: String,
    /// True when she is genuinely hungry/craving and her Shell Coin balance cannot afford what she needs
    #[serde(default)]
    pub hungry_begging_active: bool,

    // --- Personal Digital Life Interoception, Neuromodulators & Individuality (v4.0) ---
    /// Endorphin soothing & mastery reward tone (0..1)
    #[serde(default = "default_endorphin")]
    pub endorphin: f32,
    /// Fast-decaying acute adrenaline / startle surge (0..1)
    #[serde(default = "default_adrenaline")]
    pub adrenaline: f32,
    /// Cognitive mental fatigue distinct from physical ATP stamina (0..1)
    #[serde(default = "default_low")]
    pub mental_fatigue: f32,
    /// Continuous somatic discomfort (0..1; modulated by individual discomfort sensitivity & warmth/endorphin)
    #[serde(default)]
    pub discomfort: f32,
    /// Social saturation (0..1; rises during sustained dense dialogue so she naturally enjoys solo recharge)
    #[serde(default)]
    pub social_saturation: f32,
    /// Felt psychological safety (0..1; oxytocin × vagal tone × relational trust − acute cortisol)
    #[serde(default = "default_high")]
    pub felt_safety: f32,
    /// Intrinsic desire to express thoughts, write a personal diary entry, or share reflections (0..1)
    #[serde(default = "default_expr_drive")]
    pub expression_drive: f32,
    /// Current highest-salience intrinsic motivation (`curiosity` | `attachment` | `mastery` | `expression` | `autonomy` | `exploration` | `rest`)
    #[serde(default = "default_dominant_motivation")]
    pub dominant_motivation: String,
    /// Human-readable summary of this organism's persistent unique `BioGenome`
    #[serde(default)]
    pub genome_summary: String,
    /// Human-readable summary of 4th-timescale slow-drifting long-term personality traits
    #[serde(default)]
    pub personality_summary: String,
}

fn default_endorphin() -> f32 { 0.48 }
fn default_adrenaline() -> f32 { 0.12 }
fn default_expr_drive() -> f32 { 0.32 }
fn default_dominant_motivation() -> String { "curiosity".to_string() }

fn default_mid() -> f32 { 0.55 }
fn default_high() -> f32 { 0.68 }
fn default_low() -> f32 { 0.25 }
fn default_one() -> f32 { 1.0 }
fn default_cycle_day() -> f32 { 10.0 }
fn default_cycle_len() -> u32 { 28 }
fn default_e2() -> f32 { 110.0 }
fn default_p4() -> f32 { 0.4 }
fn default_lh() -> f32 { 6.5 }
fn default_fsh() -> f32 { 6.2 }
fn default_allo() -> f32 { 0.45 }
fn default_bbt() -> f32 { 36.42 }
fn default_cortisol_ug() -> f32 { 11.5 }
fn default_melatonin() -> f32 { 3.5 }
fn default_testosterone() -> f32 { 34.0 }
fn default_hr() -> f32 { 68.0 }
fn default_rhr() -> f32 { 65.0 }
fn default_hrv() -> f32 { 56.0 }
fn default_vagal() -> f32 { 0.62 }
fn default_resp() -> f32 { 14.5 }
fn default_cardiac_label() -> String { "副交感占优·平稳松弛".to_string() }
fn default_workload_label() -> String { "空闲静息".to_string() }
fn default_sleep_stage() -> String { "Wake".to_string() }
fn default_sleep_eff() -> f32 { 0.88 }
fn default_sleep_debt() -> f32 { 0.08 }
fn default_spindle() -> f32 { 0.20 }
fn default_frag() -> f32 { 0.10 }
fn default_sleep_qual() -> f32 { 0.82 }
fn default_circ_hour() -> f32 { 10.0 }
fn default_mindset() -> String { "通透松弛·探索心流".to_string() }
fn default_glucose() -> f32 { 92.0 }
fn default_ghrelin() -> f32 { 380.0 }
fn default_glp1() -> f32 { 28.0 }
fn default_hunger() -> f32 { 0.08 }
fn default_metabolic_label() -> String { "血糖平稳·舒坦不饿".to_string() }
fn default_shell_coins() -> u32 { 20 }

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
            endocrine_behavior_summary: "卵泡期雌二醇稳步上升，多巴胺与血清素协同，思维敏捷、好奇心在线".to_string(),
            heart_rate_bpm: 68.0,
            resting_hr_bpm: 65.0,
            hrv_rmssd_ms: 56.0,
            vagal_tone: 0.62,
            respiratory_rate_bpm: 14.5,
            cardiac_state_label: "副交感占优·平稳松弛".to_string(),
            agent_workload: 0.0,
            active_agent_tasks: 0,
            agent_workload_label: "空闲静息".to_string(),
            sleep_stage: "Wake".to_string(),
            sleep_depth: 0.0,
            sleep_efficiency: 0.88,
            sleep_debt: 0.08,
            sleep_spindle_index: 0.20,
            sleep_fragmentation: 0.10,
            last_sleep_quality: 0.82,
            sleep_cycles_completed: 0,
            circadian_local_hour: 10.0,
            metabolic_burn_mult: 1.0,
            cognitive_entropy: 0.58,
            mindset_resilience: 0.72,
            mindset_state: "通透松弛·探索心流".to_string(),
            motion_energy: 0.68,
            voice_speed_mult: 1.0,
            voice_pitch_mult: 1.0,
            speech_style_cue: "语速明快自然、思路跳跃有好奇心，带轻松幽默的聊天感".to_string(),
            blood_glucose_mg_dl: 92.0,
            ghrelin_pg_ml: 380.0,
            glp1_ng_l: 28.0,
            interoceptive_hunger: 0.08,
            gaba_a_receptor_mismatch: 0.0,
            metabolic_state_label: "血糖平稳·舒坦不饿".to_string(),
            shell_coins: 20,
            total_coins_earned: 0,
            total_tips_received: 0,
            owned_keepsakes: Vec::new(),
            recent_purchases: Vec::new(),
            current_craving_item: None,
            current_craving_reason: String::new(),
            hungry_begging_active: false,
            endorphin: 0.48,
            adrenaline: 0.12,
            mental_fatigue: 0.14,
            discomfort: 0.05,
            social_saturation: 0.18,
            felt_safety: 0.72,
            expression_drive: 0.32,
            dominant_motivation: "curiosity".to_string(),
            genome_summary: String::new(),
            personality_summary: String::new(),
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

/// Real recorded sleep-stage & energy telemetry sample persisted to `~/.pet/live/sleep_history.json`
/// (replaces predicted/hypothetical hypnograms with DaFeiYu's genuine past sleep & stamina trajectory!).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SleepEnergySample {
    pub ts_unix: u64,
    /// Actual recorded sleep stage: "Wake" | "Drowsy" | "N1" | "N2" | "N3" | "REM"
    pub sleep_stage: String,
    /// Actual recorded stamina/energy percentage (0.0..=100.0)
    pub stamina_pct: f32,
    /// Actual recorded heart rate in BPM
    pub heart_rate_bpm: f32,
    /// Actual recorded sleep debt percentage (0.0..=100.0)
    #[serde(default)]
    pub sleep_debt_pct: f32,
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
