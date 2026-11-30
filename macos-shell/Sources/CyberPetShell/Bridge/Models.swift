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

struct ChatLogEntry: Identifiable, Equatable {
    let id = UUID()
    let isUser: Bool
    let text: String
    let mood: String
    let surfUrl: String?
    let toolTrace: [String]
    let timestamp: Date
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
}
