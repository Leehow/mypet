import Foundation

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

    enum CodingKeys: String, CodingKey {
        case lifecycle_phase, stamina, stamina_cap, sleep_drive, curiosity_drive
        case cortisol_stress, irritability, focus_guard, max_react_steps
        case somatic_tags, avatar_pose_hint, on_duty, sleep_inertia_secs
        case hormone_phase, timestamp_unix
        case dopamine_seeking, serotonin_serenity, noradrenaline_arousal
        case oxytocin_bond, autonomy_drive, lovheim_affect, current_activity, social_longing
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
        social_longing: Double = 0.15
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

    enum CodingKeys: String, CodingKey {
        case id, isUser, text, mood, surfUrl, toolTrace, timestamp, imagePaths
    }

    init(
        id: UUID = UUID(),
        isUser: Bool,
        text: String,
        mood: String,
        surfUrl: String?,
        toolTrace: [String],
        timestamp: Date,
        imagePaths: [String] = []
    ) {
        self.id = id
        self.isUser = isUser
        self.text = text
        self.mood = mood
        self.surfUrl = surfUrl
        self.toolTrace = toolTrace
        self.timestamp = timestamp
        self.imagePaths = imagePaths
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decodeIfPresent(UUID.self, forKey: .id) ?? UUID()
        self.isUser = try c.decode(Bool.self, forKey: .isUser)
        self.text = try c.decode(String.self, forKey: .text)
        self.mood = try c.decode(String.self, forKey: .mood)
        self.surfUrl = try c.decodeIfPresent(String.self, forKey: .surfUrl)
        self.toolTrace = try c.decodeIfPresent([String].self, forKey: .toolTrace) ?? []
        self.timestamp = try c.decode(Date.self, forKey: .timestamp)
        self.imagePaths = try c.decodeIfPresent([String].self, forKey: .imagePaths) ?? []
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
