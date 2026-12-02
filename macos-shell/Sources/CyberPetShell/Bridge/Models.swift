import Foundation

struct ShopReceipt: Codable, Equatable, Identifiable {
    var id: String { "\(ts_unix)-\(item_id)-\(price_paid)" }
    var item_id: String
    var item_name: String
    var emoji: String
    var price_paid: Int
    var ts_unix: UInt64
    var autonomous: Bool
    var reason: String
}

/// Real recorded past sleep-stage & energy telemetry sample loaded from `~/.pet/live/sleep_history.json`.
struct SleepEnergySample: Codable, Equatable, Identifiable {
    var id: String { "\(ts_unix)-\(sleep_stage)" }
    var ts_unix: UInt64
    var sleep_stage: String
    var stamina_pct: Double
    var heart_rate_bpm: Double
    var sleep_debt_pct: Double

    init(ts_unix: UInt64, sleep_stage: String, stamina_pct: Double, heart_rate_bpm: Double, sleep_debt_pct: Double = 0.0) {
        self.ts_unix = ts_unix
        self.sleep_stage = sleep_stage
        self.stamina_pct = stamina_pct
        self.heart_rate_bpm = heart_rate_bpm
        self.sleep_debt_pct = sleep_debt_pct
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.ts_unix = try c.decode(UInt64.self, forKey: .ts_unix)
        self.sleep_stage = try c.decode(String.self, forKey: .sleep_stage)
        self.stamina_pct = try c.decode(Double.self, forKey: .stamina_pct)
        self.heart_rate_bpm = try c.decodeIfPresent(Double.self, forKey: .heart_rate_bpm) ?? 68.0
        self.sleep_debt_pct = try c.decodeIfPresent(Double.self, forKey: .sleep_debt_pct) ?? 0.0
    }
}

struct ModulatorSnapshot: Codable, Equatable {
    var lifecycle_phase: String
    var stamina: Double
    var stamina_cap: Double
    var sleep_drive: Double
    var curiosity_drive: Double
    var cortisol_stress: Double
    var irritability: Double
    var focus_guard: Double
    var max_react_steps: Int
    var somatic_tags: [String]
    var avatar_pose_hint: String
    var on_duty: Bool
    var sleep_inertia_secs: UInt64
    var hormone_phase: String
    var timestamp_unix: UInt64
    // Psychology-grounded subjective neuromodulators (Panksepp × Lövheim × SDT/Bowen)
    var dopamine_seeking: Double
    var serotonin_serenity: Double
    var noradrenaline_arousal: Double
    var oxytocin_bond: Double
    var autonomy_drive: Double
    var lovheim_affect: String
    var current_activity: String
    var social_longing: Double
    // Human Multi-Axis Clinical Neuroendocrine Biomarkers (Endocrine v2.0)
    var cycle_day: Double
    var cycle_length_days: Int
    var estradiol_pg_ml: Double
    var progesterone_ng_ml: Double
    var lh_miu_ml: Double
    var fsh_miu_ml: Double
    var allopregnanolone_nm: Double
    var p4_withdrawal_index: Double
    var basal_body_temp_c: Double
    var cortisol_ug_dl: Double
    var melatonin_pg_ml: Double
    var testosterone_ng_dl: Double
    var endocrine_behavior_summary: String
    // Autonomic Cardiac System (Endocrine v3.0)
    var heart_rate_bpm: Double
    var resting_hr_bpm: Double
    var hrv_rmssd_ms: Double
    var vagal_tone: Double
    var respiratory_rate_bpm: Double
    var cardiac_state_label: String
    /// Live Agent execution workload coupled into cardiac HR/HRV & Heart-Rate Recovery (0.0..1.0)
    var agent_workload: Double
    var active_agent_tasks: Int
    var agent_workload_label: String
    // Sleep Architecture & Circadian-Hormonal Sleep System
    var sleep_stage: String
    var sleep_depth: Double
    var sleep_efficiency: Double
    var sleep_debt: Double
    var sleep_spindle_index: Double
    var sleep_fragmentation: Double
    var last_sleep_quality: Double
    var sleep_cycles_completed: Int
    var circadian_local_hour: Double
    // Unified Whole-Body Coupling (Stamina × Entropy × Mindset × Motion × Speech)
    var metabolic_burn_mult: Double
    var cognitive_entropy: Double
    var mindset_resilience: Double
    var mindset_state: String
    var motion_energy: Double
    var voice_speed_mult: Double
    var voice_pitch_mult: Double
    var speech_style_cue: String
    // Gut-Brain Metabolic Axis & Receptor Plasticity (Kaduk 2026; Gibbons 2013; Hantsoo 2020)
    var blood_glucose_mg_dl: Double
    var ghrelin_pg_ml: Double
    var glp1_ng_l: Double
    var interoceptive_hunger: Double
    var gaba_a_receptor_mismatch: Double
    var metabolic_state_label: String
    // Personal Shell Coin Wallet, Autonomous Shop & Wishlist Keepsakes
    var shell_coins: Int
    var total_coins_earned: Int
    var total_tips_received: Int
    var owned_keepsakes: [String]
    var recent_purchases: [ShopReceipt]
    var current_craving_item: String?
    var current_craving_reason: String
    var hungry_begging_active: Bool
    // Personal Digital Life Interoception, Neuromodulators & Individuality (v4.0)
    var endorphin: Double
    var adrenaline: Double
    var mental_fatigue: Double
    var discomfort: Double
    var social_saturation: Double
    var felt_safety: Double
    var expression_drive: Double
    var dominant_motivation: String
    var genome_summary: String
    var personality_summary: String

    enum CodingKeys: String, CodingKey {
        case lifecycle_phase, stamina, stamina_cap, sleep_drive, curiosity_drive
        case cortisol_stress, irritability, focus_guard, max_react_steps
        case somatic_tags, avatar_pose_hint, on_duty, sleep_inertia_secs
        case hormone_phase, timestamp_unix
        case dopamine_seeking, serotonin_serenity, noradrenaline_arousal
        case oxytocin_bond, autonomy_drive, lovheim_affect, current_activity, social_longing
        case cycle_day, cycle_length_days, estradiol_pg_ml, progesterone_ng_ml
        case lh_miu_ml, fsh_miu_ml, allopregnanolone_nm, p4_withdrawal_index
        case basal_body_temp_c, cortisol_ug_dl, melatonin_pg_ml, testosterone_ng_dl
        case endocrine_behavior_summary
        case heart_rate_bpm, resting_hr_bpm, hrv_rmssd_ms, vagal_tone, respiratory_rate_bpm, cardiac_state_label
        case agent_workload, active_agent_tasks, agent_workload_label
        case sleep_stage, sleep_depth, sleep_efficiency, sleep_debt
        case sleep_spindle_index, sleep_fragmentation, last_sleep_quality, sleep_cycles_completed, circadian_local_hour
        case metabolic_burn_mult, cognitive_entropy, mindset_resilience, mindset_state
        case motion_energy, voice_speed_mult, voice_pitch_mult, speech_style_cue
        case blood_glucose_mg_dl, ghrelin_pg_ml, glp1_ng_l, interoceptive_hunger, gaba_a_receptor_mismatch, metabolic_state_label
        case shell_coins, total_coins_earned, total_tips_received, owned_keepsakes, recent_purchases
        case current_craving_item, current_craving_reason, hungry_begging_active
        case endorphin, adrenaline, mental_fatigue, discomfort, social_saturation
        case felt_safety, expression_drive, dominant_motivation, genome_summary, personality_summary
    }

    init(
        lifecycle_phase: String,
        stamina: Double,
        stamina_cap: Double,
        sleep_drive: Double,
        curiosity_drive: Double,
        cortisol_stress: Double,
        irritability: Double,
        focus_guard: Double,
        max_react_steps: Int,
        somatic_tags: [String],
        avatar_pose_hint: String,
        on_duty: Bool,
        sleep_inertia_secs: UInt64,
        hormone_phase: String,
        timestamp_unix: UInt64,
        dopamine_seeking: Double = 0.58,
        serotonin_serenity: Double = 0.70,
        noradrenaline_arousal: Double = 0.28,
        oxytocin_bond: Double = 0.52,
        autonomy_drive: Double = 0.55,
        lovheim_affect: String = "愉悦与沉浸 (Joy / Flow)",
        current_activity: String = "在桌面上安静打量世界~",
        social_longing: Double = 0.15,
        cycle_day: Double = 10.0,
        cycle_length_days: Int = 28,
        estradiol_pg_ml: Double = 110.0,
        progesterone_ng_ml: Double = 0.4,
        lh_miu_ml: Double = 6.5,
        fsh_miu_ml: Double = 6.2,
        allopregnanolone_nm: Double = 0.45,
        p4_withdrawal_index: Double = 0.0,
        basal_body_temp_c: Double = 36.42,
        cortisol_ug_dl: Double = 11.5,
        melatonin_pg_ml: Double = 3.5,
        testosterone_ng_dl: Double = 34.0,
        endocrine_behavior_summary: String = "卵泡期雌二醇稳步上升，多巴胺与血清素协同，思维敏捷、好奇心在线",
        heart_rate_bpm: Double = 68.0,
        resting_hr_bpm: Double = 65.0,
        hrv_rmssd_ms: Double = 56.0,
        vagal_tone: Double = 0.62,
        respiratory_rate_bpm: Double = 14.5,
        cardiac_state_label: String = "副交感占优·平稳松弛",
        agent_workload: Double = 0.0,
        active_agent_tasks: Int = 0,
        agent_workload_label: String = "空闲静息",
        sleep_stage: String = "Wake",
        sleep_depth: Double = 0.0,
        sleep_efficiency: Double = 0.88,
        sleep_debt: Double = 0.08,
        sleep_spindle_index: Double = 0.34,
        sleep_fragmentation: Double = 0.10,
        last_sleep_quality: Double = 0.84,
        sleep_cycles_completed: Int = 0,
        circadian_local_hour: Double = 10.0,
        metabolic_burn_mult: Double = 1.0,
        cognitive_entropy: Double = 0.58,
        mindset_resilience: Double = 0.72,
        mindset_state: String = "通透松弛·高弹性探索心流",
        motion_energy: Double = 0.72,
        voice_speed_mult: Double = 1.0,
        voice_pitch_mult: Double = 1.0,
        speech_style_cue: String = "节奏轻快自然、松弛有活人感，像熟络室友随口聊天",
        blood_glucose_mg_dl: Double = 92.0,
        ghrelin_pg_ml: Double = 380.0,
        glp1_ng_l: Double = 28.0,
        interoceptive_hunger: Double = 0.08,
        gaba_a_receptor_mismatch: Double = 0.0,
        metabolic_state_label: String = "血糖平稳·舒坦不饿",
        shell_coins: Int = 20,
        total_coins_earned: Int = 0,
        total_tips_received: Int = 0,
        owned_keepsakes: [String] = [],
        recent_purchases: [ShopReceipt] = [],
        current_craving_item: String? = nil,
        current_craving_reason: String = "",
        hungry_begging_active: Bool = false,
        endorphin: Double = 0.48,
        adrenaline: Double = 0.12,
        mental_fatigue: Double = 0.14,
        discomfort: Double = 0.05,
        social_saturation: Double = 0.18,
        felt_safety: Double = 0.68,
        expression_drive: Double = 0.32,
        dominant_motivation: String = "curiosity",
        genome_summary: String = "",
        personality_summary: String = ""
    ) {
        self.lifecycle_phase = lifecycle_phase
        self.stamina = stamina
        self.stamina_cap = stamina_cap
        self.sleep_drive = sleep_drive
        self.curiosity_drive = curiosity_drive
        self.cortisol_stress = cortisol_stress
        self.irritability = irritability
        self.focus_guard = focus_guard
        self.max_react_steps = max_react_steps
        self.somatic_tags = somatic_tags
        self.avatar_pose_hint = avatar_pose_hint
        self.on_duty = on_duty
        self.sleep_inertia_secs = sleep_inertia_secs
        self.hormone_phase = hormone_phase
        self.timestamp_unix = timestamp_unix
        self.dopamine_seeking = dopamine_seeking
        self.serotonin_serenity = serotonin_serenity
        self.noradrenaline_arousal = noradrenaline_arousal
        self.oxytocin_bond = oxytocin_bond
        self.autonomy_drive = autonomy_drive
        self.lovheim_affect = lovheim_affect
        self.current_activity = current_activity
        self.social_longing = social_longing
        self.cycle_day = cycle_day
        self.cycle_length_days = cycle_length_days
        self.estradiol_pg_ml = estradiol_pg_ml
        self.progesterone_ng_ml = progesterone_ng_ml
        self.lh_miu_ml = lh_miu_ml
        self.fsh_miu_ml = fsh_miu_ml
        self.allopregnanolone_nm = allopregnanolone_nm
        self.p4_withdrawal_index = p4_withdrawal_index
        self.basal_body_temp_c = basal_body_temp_c
        self.cortisol_ug_dl = cortisol_ug_dl
        self.melatonin_pg_ml = melatonin_pg_ml
        self.testosterone_ng_dl = testosterone_ng_dl
        self.endocrine_behavior_summary = endocrine_behavior_summary
        self.heart_rate_bpm = heart_rate_bpm
        self.resting_hr_bpm = resting_hr_bpm
        self.hrv_rmssd_ms = hrv_rmssd_ms
        self.vagal_tone = vagal_tone
        self.respiratory_rate_bpm = respiratory_rate_bpm
        self.cardiac_state_label = cardiac_state_label
        self.agent_workload = agent_workload
        self.active_agent_tasks = active_agent_tasks
        self.agent_workload_label = agent_workload_label
        self.sleep_stage = sleep_stage
        self.sleep_depth = sleep_depth
        self.sleep_efficiency = sleep_efficiency
        self.sleep_debt = sleep_debt
        self.sleep_spindle_index = sleep_spindle_index
        self.sleep_fragmentation = sleep_fragmentation
        self.last_sleep_quality = last_sleep_quality
        self.sleep_cycles_completed = sleep_cycles_completed
        self.circadian_local_hour = circadian_local_hour
        self.metabolic_burn_mult = metabolic_burn_mult
        self.cognitive_entropy = cognitive_entropy
        self.mindset_resilience = mindset_resilience
        self.mindset_state = mindset_state
        self.motion_energy = motion_energy
        self.voice_speed_mult = voice_speed_mult
        self.voice_pitch_mult = voice_pitch_mult
        self.speech_style_cue = speech_style_cue
        self.blood_glucose_mg_dl = blood_glucose_mg_dl
        self.ghrelin_pg_ml = ghrelin_pg_ml
        self.glp1_ng_l = glp1_ng_l
        self.interoceptive_hunger = interoceptive_hunger
        self.gaba_a_receptor_mismatch = gaba_a_receptor_mismatch
        self.metabolic_state_label = metabolic_state_label
        self.shell_coins = shell_coins
        self.total_coins_earned = total_coins_earned
        self.total_tips_received = total_tips_received
        self.owned_keepsakes = owned_keepsakes
        self.recent_purchases = recent_purchases
        self.current_craving_item = current_craving_item
        self.current_craving_reason = current_craving_reason
        self.hungry_begging_active = hungry_begging_active
        self.endorphin = endorphin
        self.adrenaline = adrenaline
        self.mental_fatigue = mental_fatigue
        self.discomfort = discomfort
        self.social_saturation = social_saturation
        self.felt_safety = felt_safety
        self.expression_drive = expression_drive
        self.dominant_motivation = dominant_motivation
        self.genome_summary = genome_summary
        self.personality_summary = personality_summary
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.lifecycle_phase = try c.decodeIfPresent(String.self, forKey: .lifecycle_phase) ?? "ActiveWork"
        self.stamina = try c.decodeIfPresent(Double.self, forKey: .stamina) ?? 85
        self.stamina_cap = try c.decodeIfPresent(Double.self, forKey: .stamina_cap) ?? 100
        self.sleep_drive = try c.decodeIfPresent(Double.self, forKey: .sleep_drive) ?? 0.12
        self.curiosity_drive = try c.decodeIfPresent(Double.self, forKey: .curiosity_drive) ?? 0.35
        self.cortisol_stress = try c.decodeIfPresent(Double.self, forKey: .cortisol_stress) ?? 0.08
        self.irritability = try c.decodeIfPresent(Double.self, forKey: .irritability) ?? 0.05
        self.focus_guard = try c.decodeIfPresent(Double.self, forKey: .focus_guard) ?? 0.2
        self.max_react_steps = try c.decodeIfPresent(Int.self, forKey: .max_react_steps) ?? 24
        self.somatic_tags = try c.decodeIfPresent([String].self, forKey: .somatic_tags) ?? []
        self.avatar_pose_hint = try c.decodeIfPresent(String.self, forKey: .avatar_pose_hint) ?? "active_happy"
        self.on_duty = try c.decodeIfPresent(Bool.self, forKey: .on_duty) ?? false
        self.sleep_inertia_secs = try c.decodeIfPresent(UInt64.self, forKey: .sleep_inertia_secs) ?? 0
        self.hormone_phase = try c.decodeIfPresent(String.self, forKey: .hormone_phase) ?? "follicular"
        self.timestamp_unix = try c.decodeIfPresent(UInt64.self, forKey: .timestamp_unix) ?? 0
        self.dopamine_seeking = try c.decodeIfPresent(Double.self, forKey: .dopamine_seeking) ?? 0.58
        self.serotonin_serenity = try c.decodeIfPresent(Double.self, forKey: .serotonin_serenity) ?? 0.70
        self.noradrenaline_arousal = try c.decodeIfPresent(Double.self, forKey: .noradrenaline_arousal) ?? 0.28
        self.oxytocin_bond = try c.decodeIfPresent(Double.self, forKey: .oxytocin_bond) ?? 0.52
        self.autonomy_drive = try c.decodeIfPresent(Double.self, forKey: .autonomy_drive) ?? 0.55
        self.lovheim_affect = try c.decodeIfPresent(String.self, forKey: .lovheim_affect) ?? "愉悦与沉浸 (Joy / Flow)"
        self.current_activity = try c.decodeIfPresent(String.self, forKey: .current_activity) ?? "在桌面上安静打量世界~"
        self.social_longing = try c.decodeIfPresent(Double.self, forKey: .social_longing) ?? 0.15
        self.cycle_day = try c.decodeIfPresent(Double.self, forKey: .cycle_day) ?? 10.0
        self.cycle_length_days = try c.decodeIfPresent(Int.self, forKey: .cycle_length_days) ?? 28
        self.estradiol_pg_ml = try c.decodeIfPresent(Double.self, forKey: .estradiol_pg_ml) ?? 110.0
        self.progesterone_ng_ml = try c.decodeIfPresent(Double.self, forKey: .progesterone_ng_ml) ?? 0.4
        self.lh_miu_ml = try c.decodeIfPresent(Double.self, forKey: .lh_miu_ml) ?? 6.5
        self.fsh_miu_ml = try c.decodeIfPresent(Double.self, forKey: .fsh_miu_ml) ?? 6.2
        self.allopregnanolone_nm = try c.decodeIfPresent(Double.self, forKey: .allopregnanolone_nm) ?? 0.45
        self.p4_withdrawal_index = try c.decodeIfPresent(Double.self, forKey: .p4_withdrawal_index) ?? 0.0
        self.basal_body_temp_c = try c.decodeIfPresent(Double.self, forKey: .basal_body_temp_c) ?? 36.42
        self.cortisol_ug_dl = try c.decodeIfPresent(Double.self, forKey: .cortisol_ug_dl) ?? 11.5
        self.melatonin_pg_ml = try c.decodeIfPresent(Double.self, forKey: .melatonin_pg_ml) ?? 3.5
        self.testosterone_ng_dl = try c.decodeIfPresent(Double.self, forKey: .testosterone_ng_dl) ?? 34.0
        self.endocrine_behavior_summary = try c.decodeIfPresent(String.self, forKey: .endocrine_behavior_summary) ?? ""
        self.heart_rate_bpm = try c.decodeIfPresent(Double.self, forKey: .heart_rate_bpm) ?? 68.0
        self.resting_hr_bpm = try c.decodeIfPresent(Double.self, forKey: .resting_hr_bpm) ?? 65.0
        self.hrv_rmssd_ms = try c.decodeIfPresent(Double.self, forKey: .hrv_rmssd_ms) ?? 56.0
        self.vagal_tone = try c.decodeIfPresent(Double.self, forKey: .vagal_tone) ?? 0.62
        self.respiratory_rate_bpm = try c.decodeIfPresent(Double.self, forKey: .respiratory_rate_bpm) ?? 14.5
        self.cardiac_state_label = try c.decodeIfPresent(String.self, forKey: .cardiac_state_label) ?? "副交感占优·平稳松弛"
        self.agent_workload = try c.decodeIfPresent(Double.self, forKey: .agent_workload) ?? 0.0
        self.active_agent_tasks = try c.decodeIfPresent(Int.self, forKey: .active_agent_tasks) ?? 0
        self.agent_workload_label = try c.decodeIfPresent(String.self, forKey: .agent_workload_label) ?? "空闲静息"
        self.sleep_stage = try c.decodeIfPresent(String.self, forKey: .sleep_stage) ?? "Wake"
        self.sleep_depth = try c.decodeIfPresent(Double.self, forKey: .sleep_depth) ?? 0.0
        self.sleep_efficiency = try c.decodeIfPresent(Double.self, forKey: .sleep_efficiency) ?? 0.88
        self.sleep_debt = try c.decodeIfPresent(Double.self, forKey: .sleep_debt) ?? 0.08
        self.sleep_spindle_index = try c.decodeIfPresent(Double.self, forKey: .sleep_spindle_index) ?? 0.34
        self.sleep_fragmentation = try c.decodeIfPresent(Double.self, forKey: .sleep_fragmentation) ?? 0.10
        self.last_sleep_quality = try c.decodeIfPresent(Double.self, forKey: .last_sleep_quality) ?? 0.84
        self.sleep_cycles_completed = try c.decodeIfPresent(Int.self, forKey: .sleep_cycles_completed) ?? 0
        self.circadian_local_hour = try c.decodeIfPresent(Double.self, forKey: .circadian_local_hour) ?? 10.0
        self.metabolic_burn_mult = try c.decodeIfPresent(Double.self, forKey: .metabolic_burn_mult) ?? 1.0
        self.cognitive_entropy = try c.decodeIfPresent(Double.self, forKey: .cognitive_entropy) ?? 0.58
        self.mindset_resilience = try c.decodeIfPresent(Double.self, forKey: .mindset_resilience) ?? 0.72
        self.mindset_state = try c.decodeIfPresent(String.self, forKey: .mindset_state) ?? "通透松弛·探索心流"
        self.motion_energy = try c.decodeIfPresent(Double.self, forKey: .motion_energy) ?? 0.72
        self.voice_speed_mult = try c.decodeIfPresent(Double.self, forKey: .voice_speed_mult) ?? 1.0
        self.voice_pitch_mult = try c.decodeIfPresent(Double.self, forKey: .voice_pitch_mult) ?? 1.0
        self.speech_style_cue = try c.decodeIfPresent(String.self, forKey: .speech_style_cue) ?? ""
        self.blood_glucose_mg_dl = try c.decodeIfPresent(Double.self, forKey: .blood_glucose_mg_dl) ?? 92.0
        self.ghrelin_pg_ml = try c.decodeIfPresent(Double.self, forKey: .ghrelin_pg_ml) ?? 380.0
        self.glp1_ng_l = try c.decodeIfPresent(Double.self, forKey: .glp1_ng_l) ?? 28.0
        self.interoceptive_hunger = try c.decodeIfPresent(Double.self, forKey: .interoceptive_hunger) ?? 0.08
        self.gaba_a_receptor_mismatch = try c.decodeIfPresent(Double.self, forKey: .gaba_a_receptor_mismatch) ?? 0.0
        self.metabolic_state_label = try c.decodeIfPresent(String.self, forKey: .metabolic_state_label) ?? "血糖平稳·舒坦不饿"
        self.shell_coins = try c.decodeIfPresent(Int.self, forKey: .shell_coins) ?? 20
        self.total_coins_earned = try c.decodeIfPresent(Int.self, forKey: .total_coins_earned) ?? 0
        self.total_tips_received = try c.decodeIfPresent(Int.self, forKey: .total_tips_received) ?? 0
        self.owned_keepsakes = try c.decodeIfPresent([String].self, forKey: .owned_keepsakes) ?? []
        self.recent_purchases = try c.decodeIfPresent([ShopReceipt].self, forKey: .recent_purchases) ?? []
        self.current_craving_item = try c.decodeIfPresent(String.self, forKey: .current_craving_item)
        self.current_craving_reason = try c.decodeIfPresent(String.self, forKey: .current_craving_reason) ?? ""
        self.hungry_begging_active = try c.decodeIfPresent(Bool.self, forKey: .hungry_begging_active) ?? false
        self.endorphin = try c.decodeIfPresent(Double.self, forKey: .endorphin) ?? 0.48
        self.adrenaline = try c.decodeIfPresent(Double.self, forKey: .adrenaline) ?? 0.12
        self.mental_fatigue = try c.decodeIfPresent(Double.self, forKey: .mental_fatigue) ?? 0.14
        self.discomfort = try c.decodeIfPresent(Double.self, forKey: .discomfort) ?? 0.05
        self.social_saturation = try c.decodeIfPresent(Double.self, forKey: .social_saturation) ?? 0.18
        self.felt_safety = try c.decodeIfPresent(Double.self, forKey: .felt_safety) ?? 0.68
        self.expression_drive = try c.decodeIfPresent(Double.self, forKey: .expression_drive) ?? 0.32
        self.dominant_motivation = try c.decodeIfPresent(String.self, forKey: .dominant_motivation) ?? "curiosity"
        self.genome_summary = try c.decodeIfPresent(String.self, forKey: .genome_summary) ?? ""
        self.personality_summary = try c.decodeIfPresent(String.self, forKey: .personality_summary) ?? ""
    }

    static let initial = ModulatorSnapshot(
        lifecycle_phase: "ActiveWork",
        stamina: 88,
        stamina_cap: 100,
        sleep_drive: 0.12,
        curiosity_drive: 0.35,
        cortisol_stress: 0.08,
        irritability: 0.05,
        focus_guard: 0.2,
        max_react_steps: 24,
        somatic_tags: ["元气满满"],
        avatar_pose_hint: "active_happy",
        on_duty: false,
        sleep_inertia_secs: 0,
        hormone_phase: "follicular",
        timestamp_unix: 0
    )
}

struct CapabilityTicket: Codable {
    var ticket_id: String
    var granted_paths: [String]
    var read_only: Bool
    var allow_network: Bool
    var expires_at_unix: UInt64
}

struct ChatLogEntry: Identifiable, Equatable, Codable {
    var id: UUID = UUID()
    let isUser: Bool
    let text: String
    let mood: String
    let surfUrl: String?
    let toolTrace: [String]
    let timestamp: Date
    var imagePaths: [String] = []
    /// Links ChatLogEntry with active FloatingBubbleState.messageId so tipping in either place stays 100% synced (`1A`).
    var tipKey: String = ""
    var tippedCoins: Int = 0

    enum CodingKeys: String, CodingKey {
        case id, isUser, text, mood, surfUrl, toolTrace, timestamp, imagePaths, tipKey, tippedCoins
    }

    init(
        id: UUID = UUID(),
        isUser: Bool,
        text: String,
        mood: String,
        surfUrl: String?,
        toolTrace: [String],
        timestamp: Date,
        imagePaths: [String] = [],
        tipKey: String = "",
        tippedCoins: Int = 0
    ) {
        self.id = id
        self.isUser = isUser
        self.text = text
        self.mood = mood
        self.surfUrl = surfUrl
        self.toolTrace = toolTrace
        self.timestamp = timestamp
        self.imagePaths = imagePaths
        self.tipKey = tipKey.isEmpty ? id.uuidString : tipKey
        self.tippedCoins = tippedCoins
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let decodedId = try c.decodeIfPresent(UUID.self, forKey: .id) ?? UUID()
        self.id = decodedId
        self.isUser = try c.decode(Bool.self, forKey: .isUser)
        self.text = try c.decode(String.self, forKey: .text)
        self.mood = try c.decode(String.self, forKey: .mood)
        self.surfUrl = try c.decodeIfPresent(String.self, forKey: .surfUrl)
        self.toolTrace = try c.decodeIfPresent([String].self, forKey: .toolTrace) ?? []
        self.timestamp = try c.decode(Date.self, forKey: .timestamp)
        self.imagePaths = try c.decodeIfPresent([String].self, forKey: .imagePaths) ?? []
        self.tipKey = try c.decodeIfPresent(String.self, forKey: .tipKey) ?? decodedId.uuidString
        self.tippedCoins = try c.decodeIfPresent(Int.self, forKey: .tippedCoins) ?? 0
    }
}

struct SurfingStatus: Equatable {
    var active: Bool = false
    var paused: Bool = false
    var currentUrl: String?
    var pageTitle: String?
    var summary: String?
}

struct PendingSignOff: Identifiable, Equatable {
    var id: String { requestId }
    let requestId: String
    let kind: String
    let title: String
    let summary: String
    let diffPreview: String?
    let riskLevel: String
}

struct GhostCursorState: Equatable {
    var visible: Bool = false
    var x: Double = 640
    var y: Double = 400
    var actionLabel: String = ""
    var clicking: Bool = false
}

enum FloatingBubbleMode: Equatable {
    case thinking
    case streaming
    case reply
    case activity
}

struct FloatingBubbleState: Equatable {
    var messageId: String
    var mode: FloatingBubbleMode
    var thoughtText: String?
    var contentText: String
    var providerLabel: String?
    var updatedAt: Date
    /// True for replies to host-initiated conversation (stays open until user starts typing or clicks elsewhere);
    /// false for DaFeiYu's self-initiated popups (activity whispers, proactive nudges, welcome) which auto-hide right away.
    var stayUntilUserLeaves: Bool = false
    /// Optional local PNG/JPG paths extracted from PDF/PPTX documents to show inline as clickable thumbnails!
    var imagePaths: [String] = []
}

struct RemoteStatusState: Equatable {
    var enabled: Bool = false
    /// "off" | "connecting" | "ready" | "paired" | "error"
    var status: String = "off"
    var pairUrl: String? = nil
    var relay: String = "https://remote.deepwood.cn"
    var error: String? = nil
}

/// Authoritative Music / Video co-presence mode owned by DaFeiYu's brain ("off" | "music" | "video").
struct MediaCompanionState: Equatable {
    var mode: String = "off"
    var invitedByHost: Bool = false
    var targetApp: String? = nil
    var title: String? = nil
    var reason: String = "安静待机中"
    var expiresAtUnix: UInt64? = nil

    var isActive: Bool { mode == "music" || mode == "video" }
}

/// One of the host's parallel lines of work/play, as the pet keeps track of them.
struct HostWorkstream: Equatable {
    var title: String
    var kind: String
    var goal: String
    var status: String
    var blockers: [String]
    var lastActiveUnix: UInt64
    var active: Bool
}

/// L4 Persistent Cognitive Situation State & Attention Gate telemetry pushed from Rust BrainEngine.
struct SituationState: Equatable {
    var currentActivity: String = ""
    var inferredGoal: String = ""
    var completedSteps: [String] = []
    var activeBlockers: [String] = []
    var confidence: Double = 0.0
    var flowDepth: Double = 0.0
    var interruptibility: Double = 0.55
    var attentionBudgetUsedHour: Int = 0
    var attentionBudgetLimitHour: Int = 8
    var privacyPausedUntil: UInt64? = nil
    var updatedUnix: UInt64 = 0
    var workstreams: [HostWorkstream] = []

    var isPrivacyPaused: Bool {
        guard let until = privacyPausedUntil else { return false }
        if until == UInt64.max { return true }
        return UInt64(max(0, Date().timeIntervalSince1970)) < until
    }
}
