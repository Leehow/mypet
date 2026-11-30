import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

struct ShellPrefs: Codable {
    var onboardingCompleted: Bool = false
    var petSize: Double = 210.0
    /// Seconds before text bubbles auto-dismiss (default 10s; 0 = keep open until dismissed)
    var bubbleAutoHideSecs: Double = 10.0
    /// Active visual skin pack: "deepseek" | "grok" | "claude"
    var activeSkin: String = "deepseek"

    init(
        onboardingCompleted: Bool = false,
        petSize: Double = 210.0,
        bubbleAutoHideSecs: Double = 10.0,
        activeSkin: String = "deepseek"
    ) {
        self.onboardingCompleted = onboardingCompleted
        self.petSize = petSize
        self.bubbleAutoHideSecs = bubbleAutoHideSecs
        self.activeSkin = activeSkin
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.onboardingCompleted = try c.decodeIfPresent(Bool.self, forKey: .onboardingCompleted) ?? false
        self.petSize = try c.decodeIfPresent(Double.self, forKey: .petSize) ?? 210.0
        self.bubbleAutoHideSecs = try c.decodeIfPresent(Double.self, forKey: .bubbleAutoHideSecs) ?? 10.0
        self.activeSkin = try c.decodeIfPresent(String.self, forKey: .activeSkin) ?? "deepseek"
    }
}

/// Manages `~/.pet/live/config.toml`, `~/.pet/live/shell-prefs.json`, and Grok/OpenCode credential checks.
@MainActor
final class ConfigManager: ObservableObject {
    @Published var petName: String = "大肥鱼"
    @Published var archetype: String = "geek_builder"
    @Published var evolutionMode: String = "conservative"
    @Published var proactiveChatEnabled: Bool = true

    @Published var llmProvider: String = "auto"
    @Published var grokModel: String = "grok-4.7-build-fast"
    @Published var grokReasoning: String = "low"
    @Published var opencodeModel: String = "deepseek-v4.1-flash"
    @Published var opencodeReasoning: String = "none"
    @Published var opencodeApiKey: String = ""
    @Published var jevApiKey: String = ""
    @Published var jevModel: String = "jev-1.13.0"

    @Published var dutyStartHour: Int = 9
    @Published var dutyStartMinute: Int = 30
    @Published var dutyEndHour: Int = 18
    @Published var dutyEndMinute: Int = 30

    @Published var hormoneEnabled: Bool = true
    @Published var hormoneDay: Int = 10

    @Published var idleSurfEnabled: Bool = true
    @Published var surfIntervalSecs: Int = 240
    @Published var petSize: Double = 210.0
    @Published var bubbleAutoHideSecs: Double = 10.0
    @Published var activeSkin: String = "deepseek"

    @Published var grokLoggedIn: Bool = false
    @Published var grokCliFound: Bool = false
    @Published var opencodeEnvPresent: Bool = false
    @Published var jevEnvPresent: Bool = false
    @Published var accessibilityGranted: Bool = false
    @Published var screenRecordingGranted: Bool = false
    @Published var onboardingCompleted: Bool = false

    let petHome: String

    init() {
        if let env = ProcessInfo.processInfo.environment["PET_HOME"], !env.isEmpty {
            self.petHome = env
        } else {
            self.petHome = NSHomeDirectory() + "/.pet"
        }
        ensureRuntimeDirectories()
        loadAll()
    }

    var configPath: String { petHome + "/live/config.toml" }
    var prefsPath: String { petHome + "/live/shell-prefs.json" }
    var customSpritesDir: URL { URL(fileURLWithPath: petHome + "/live/sprites", isDirectory: true) }

    var needsFirstLaunchOnboarding: Bool {
        !onboardingCompleted || (!grokLoggedIn && opencodeApiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !opencodeEnvPresent)
    }

    func ensureRuntimeDirectories() {
        let fm = FileManager.default
        let dirs = [
            petHome + "/live",
            petHome + "/live/sprites",
            petHome + "/run",
            petHome + "/workbench/runs",
            petHome + "/workbench/tools",
            petHome + "/workbench/browser-profile",
            petHome + "/crucible/cases",
            petHome + "/crucible/logs"
        ]
        for d in dirs {
            try? fm.createDirectory(atPath: d, withIntermediateDirectories: true)
        }
    }

    func refreshCredentialStatus() {
        let grokAuthPath = NSHomeDirectory() + "/.grok/auth.json"
        var loggedIn = false
        if let data = FileManager.default.contents(atPath: grokAuthPath),
           let dict = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
            for (_, val) in dict {
                if let entry = val as? [String: Any],
                   let key = entry["key"] as? String,
                   !key.isEmpty {
                    loggedIn = true
                    break
                }
            }
        }
        self.grokLoggedIn = loggedIn

        let grokCandidates = [
            NSHomeDirectory() + "/.local/bin/grok",
            "/opt/homebrew/bin/grok",
            "/usr/local/bin/grok"
        ]
        self.grokCliFound = grokCandidates.contains { FileManager.default.isExecutableFile(atPath: $0) }

        if let envKey = ProcessInfo.processInfo.environment["OPENCODE_GO_API_KEY"], !envKey.isEmpty {
            self.opencodeEnvPresent = true
        } else {
            self.opencodeEnvPresent = false
        }
        if let jKey = ProcessInfo.processInfo.environment["JEV_API_KEY"], !jKey.isEmpty {
            self.jevEnvPresent = true
        } else {
            self.jevEnvPresent = false
        }
        self.accessibilityGranted = AXIsProcessTrusted()
        self.screenRecordingGranted = CGPreflightScreenCaptureAccess()
    }

    func openAccessibilitySettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
            NSWorkspace.shared.open(url)
        }
    }

    func openScreenRecordingSettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture") {
            NSWorkspace.shared.open(url)
        }
    }

    func loadAll() {
        refreshCredentialStatus()

        if let data = FileManager.default.contents(atPath: prefsPath),
           let prefs = try? JSONDecoder().decode(ShellPrefs.self, from: data) {
            self.onboardingCompleted = prefs.onboardingCompleted
            self.petSize = max(140, min(300, prefs.petSize))
            self.bubbleAutoHideSecs = max(0, min(60, prefs.bubbleAutoHideSecs))
            self.activeSkin = prefs.activeSkin.isEmpty ? "deepseek" : prefs.activeSkin
        }

        guard let raw = try? String(contentsOfFile: configPath, encoding: .utf8) else {
            return
        }
        parseSimpleToml(raw)
    }

    func saveShellPrefsOnly() {
        ensureRuntimeDirectories()
        let prefs = ShellPrefs(
            onboardingCompleted: onboardingCompleted,
            petSize: petSize,
            bubbleAutoHideSecs: bubbleAutoHideSecs,
            activeSkin: activeSkin
        )
        if let pData = try? JSONEncoder().encode(prefs) {
            try? pData.write(to: URL(fileURLWithPath: prefsPath))
        }
    }

    func saveAll(markOnboardingComplete: Bool = true) {
        ensureRuntimeDirectories()
        if markOnboardingComplete {
            self.onboardingCompleted = true
        }

        saveShellPrefsOnly()

        let cleanKey = opencodeApiKey.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "\"", with: "")
        let cleanJevKey = jevApiKey.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "\"", with: "")
        let cleanJevModel = jevModel.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? "jev-1.13.0"
            : jevModel.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "\"", with: "")
        let cleanName = petName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? "大肥鱼"
            : petName.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "\"", with: "")

        let toml = """
        # Cyber-Pet (大肥鱼) Runtime Configuration (~/.pet/live/config.toml)

        [organism]
        name = "\(cleanName)"
        archetype = "\(archetype)"
        evolution_mode = "\(evolutionMode)"
        post_op_observation_secs = 1800
        proactive_chat_enabled = \(proactiveChatEnabled ? "true" : "false")
        proactive_min_silence_secs = 180

        [duty_roster]
        workdays = [0, 1, 2, 3, 4]
        start_hour = \(dutyStartHour)
        start_minute = \(dutyStartMinute)
        end_hour = \(dutyEndHour)
        end_minute = \(dutyEndMinute)

        [hormone_cycle]
        enabled = \(hormoneEnabled ? "true" : "false")
        cycle_length_days = 28
        initial_day = \(hormoneDay)

        [llm]
        provider = "\(llmProvider)"
        model = ""
        reasoning_effort = ""
        grok_model = "\(grokModel)"
        grok_reasoning = "\(grokReasoning)"
        opencode_model = "\(opencodeModel)"
        opencode_reasoning = "\(opencodeReasoning)"
        opencode_api_key = "\(cleanKey)"
        jev_api_key = "\(cleanJevKey)"
        jev_model = "\(cleanJevModel)"
        aux_provider = "opencode-go"
        base_url = ""
        timeout_secs = 180

        [headless_browser]
        enabled = true
        chrome_path = ""
        idle_surf_enabled = \(idleSurfEnabled ? "true" : "false")
        surf_interval_secs = \(surfIntervalSecs)
        seed_urls = [
          "https://news.ycombinator.com/",
          "https://github.com/trending",
          "https://lobste.rs/",
          "https://blog.rust-lang.org/"
        ]
        blocked_domains = [
          "1password.com",
          "icloud.com",
          "paypal.com"
        ]

        [evolver]
        surgeon = "agy"
        repo_root = ""
        """

        try? toml.write(toFile: configPath, atomically: true, encoding: .utf8)
        // Restrict file permissions because opencode_api_key may be stored here
        try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: configPath)
        refreshCredentialStatus()
    }

    /// Opens macOS Terminal to perform interactive `grok login` (browser/OAuth flow).
    func launchGrokLoginInTerminal() {
        let grokCmd = FileManager.default.isExecutableFile(atPath: NSHomeDirectory() + "/.local/bin/grok")
            ? "$HOME/.local/bin/grok login"
            : "grok login"
        let script = """
        tell application "Terminal"
            activate
            do script "\(grokCmd)"
        end tell
        """
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
        proc.arguments = ["-e", script]
        try? proc.run()
    }

    private func parseSimpleToml(_ raw: String) {
        var section = ""
        for line in raw.components(separatedBy: .newlines) {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.isEmpty || trimmed.hasPrefix("#") { continue }
            if trimmed.hasPrefix("[") && trimmed.hasSuffix("]") {
                section = String(trimmed.dropFirst().dropLast()).trimmingCharacters(in: .whitespaces)
                continue
            }
            guard let eq = trimmed.firstIndex(of: "=") else { continue }
            let key = trimmed[..<eq].trimmingCharacters(in: .whitespaces)
            var val = trimmed[trimmed.index(after: eq)...].trimmingCharacters(in: .whitespaces)
            if let comment = val.firstIndex(of: "#"), !val.hasPrefix("\"") {
                val = String(val[..<comment]).trimmingCharacters(in: .whitespaces)
            }
            let unquoted = val.trimmingCharacters(in: CharacterSet(charactersIn: "\"'"))

            switch (section, key) {
            case ("organism", "name"): self.petName = unquoted
            case ("organism", "archetype"): self.archetype = unquoted
            case ("organism", "evolution_mode"): self.evolutionMode = unquoted
            case ("organism", "proactive_chat_enabled"): self.proactiveChatEnabled = (unquoted == "true")
            case ("llm", "provider"): self.llmProvider = unquoted
            case ("llm", "grok_model"): self.grokModel = unquoted
            case ("llm", "grok_reasoning"): self.grokReasoning = unquoted
            case ("llm", "opencode_model"): self.opencodeModel = unquoted
            case ("llm", "opencode_reasoning"): self.opencodeReasoning = unquoted
            case ("llm", "opencode_api_key"): self.opencodeApiKey = unquoted
            case ("llm", "jev_api_key"): self.jevApiKey = unquoted
            case ("llm", "jev_model"): self.jevModel = unquoted.isEmpty ? "jev-1.13.0" : unquoted
            case ("duty_roster", "start_hour"): self.dutyStartHour = Int(unquoted) ?? 9
            case ("duty_roster", "start_minute"): self.dutyStartMinute = Int(unquoted) ?? 30
            case ("duty_roster", "end_hour"): self.dutyEndHour = Int(unquoted) ?? 18
            case ("duty_roster", "end_minute"): self.dutyEndMinute = Int(unquoted) ?? 30
            case ("hormone_cycle", "enabled"): self.hormoneEnabled = (unquoted == "true")
            case ("hormone_cycle", "initial_day"): self.hormoneDay = Int(unquoted) ?? 10
            case ("headless_browser", "idle_surf_enabled"): self.idleSurfEnabled = (unquoted == "true")
            case ("headless_browser", "surf_interval_secs"): self.surfIntervalSecs = Int(unquoted) ?? 180
            default: break
            }
        }
    }
}
