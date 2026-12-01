import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import ServiceManagement

struct ShellPrefs: Codable {
    var onboardingCompleted: Bool = false
    var petSize: Double = 210.0
    /// Seconds before text bubbles auto-dismiss (default 10s; 0 = keep open until dismissed)
    var bubbleAutoHideSecs: Double = 10.0
    /// Active visual skin pack: "deepseek" | "grok" | "claude"
    var activeSkin: String = "deepseek"
    /// Automatically launch 大肥鱼 when logging into macOS (default ON)
    var launchAtLogin: Bool = true
    /// Listen to macOS system audio (ScreenCaptureKit, excludes own TTS, never uses mic) to dance on beat!
    var musicListeningEnabled: Bool = true
    /// Seconds between her watch-together remarks (0 = don't comment on her own).
    var watchCommentaryInterval: Double = 40.0
    /// Seconds between everyday screen glances (0 = off).
    var screenGlanceInterval: Double = 60.0
    /// Comma-separated app names / bundle ids she must never look at.
    var privacyBlockedApps: String = ""

    init(
        onboardingCompleted: Bool = false,
        petSize: Double = 210.0,
        bubbleAutoHideSecs: Double = 10.0,
        activeSkin: String = "deepseek",
        launchAtLogin: Bool = true,
        musicListeningEnabled: Bool = true,
        watchCommentaryInterval: Double = 40.0,
        screenGlanceInterval: Double = 60.0,
        privacyBlockedApps: String = ""
    ) {
        self.onboardingCompleted = onboardingCompleted
        self.petSize = petSize
        self.bubbleAutoHideSecs = bubbleAutoHideSecs
        self.activeSkin = activeSkin
        self.launchAtLogin = launchAtLogin
        self.musicListeningEnabled = musicListeningEnabled
        self.watchCommentaryInterval = watchCommentaryInterval
        self.screenGlanceInterval = screenGlanceInterval
        self.privacyBlockedApps = privacyBlockedApps
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.onboardingCompleted = try c.decodeIfPresent(Bool.self, forKey: .onboardingCompleted) ?? false
        self.petSize = try c.decodeIfPresent(Double.self, forKey: .petSize) ?? 210.0
        self.bubbleAutoHideSecs = try c.decodeIfPresent(Double.self, forKey: .bubbleAutoHideSecs) ?? 10.0
        self.activeSkin = try c.decodeIfPresent(String.self, forKey: .activeSkin) ?? "deepseek"
        self.launchAtLogin = try c.decodeIfPresent(Bool.self, forKey: .launchAtLogin) ?? true
        self.musicListeningEnabled = try c.decodeIfPresent(Bool.self, forKey: .musicListeningEnabled) ?? true
        self.watchCommentaryInterval = try c.decodeIfPresent(Double.self, forKey: .watchCommentaryInterval) ?? 40.0
        self.screenGlanceInterval = try c.decodeIfPresent(Double.self, forKey: .screenGlanceInterval) ?? 60.0
        self.privacyBlockedApps = try c.decodeIfPresent(String.self, forKey: .privacyBlockedApps) ?? ""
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
    @Published var openaiBaseUrl: String = "https://api.openai.com/v1"
    @Published var openaiApiKey: String = ""
    @Published var openaiModel: String = "gpt-4o-mini"
    @Published var openaiReasoning: String = ""
    @Published var jevApiKey: String = ""
    @Published var jevModel: String = "jev-1.13.0"
    @Published var decisionBackend: String = "auto"
    @Published var webSearchMode: String = "auto"

    // JellyToken TTS (`qwen-audio-3.1-tts-flash`) & Cute Sound Effects
    @Published var ttsEnabled: Bool = false
    @Published var ttsSpeakReplies: Bool = true
    @Published var ttsSpeakProactive: Bool = true
    @Published var ttsCuteSfxEnabled: Bool = true
    @Published var ttsBaseUrl: String = "https://aiservice.jellytoken.com"
    @Published var ttsApiKey: String = ""
    @Published var ttsModelKey: String = "qwen-audio-3.1-tts-flash"
    @Published var ttsVoiceRef: String = ""
    @Published var ttsVoiceName: String = "大肥鱼-软糯萌音"
    @Published var ttsVoiceDesignPrompt: String = "软糯可爱的元气二次元小萝莉少女音，声线甜美清亮带一点俏皮奶气和尾音上扬的撒娇感，吐字清晰自然，像古灵精怪的小桌宠"
    @Published var ttsSpeed: Double = 1.05
    @Published var ttsPitch: Double = 1.04
    @Published var ttsVolume: Double = 0.85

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
    @Published var launchAtLogin: Bool = true
    @Published var musicListeningEnabled: Bool = true
    /// Watch-together remark interval in seconds (0 = off). Mirrored to `live/watch_together.json` for the kernel.
    @Published var watchCommentaryInterval: Double = 40.0
    /// Everyday screen glance interval in seconds (0 = off). Drives `ScreenGlanceManager`.
    @Published var screenGlanceInterval: Double = 60.0
    /// Comma-separated apps she must never look at; fed into `PrivacyFirewall`.
    @Published var privacyBlockedApps: String = ""
    @Published var launchAtLoginActive: Bool = false
    @Published var launchAtLoginHint: String = "登录 macOS 时自动打开大肥鱼"

    // DeepWood Remote Control Settings
    @Published var remoteRelayOrigin: String = "https://remote.deepwood.cn"
    @Published var remoteUiName: String = "dafeiyu"

    @Published var grokLoggedIn: Bool = false
    @Published var grokCliFound: Bool = false
    @Published var opencodeEnvPresent: Bool = false
    @Published var openaiEnvPresent: Bool = false
    @Published var jevEnvPresent: Bool = false
    @Published var ttsEnvPresent: Bool = false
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

    var openaiCompatReady: Bool {
        let base = openaiBaseUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        let isLocal = base.hasPrefix("http://127.0.0.1") || base.hasPrefix("http://localhost")
        return !openaiApiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || openaiEnvPresent || isLocal
    }

    var resolvedTtsApiKey: String {
        let k = ttsApiKey.trimmingCharacters(in: .whitespacesAndNewlines)
        if !k.isEmpty { return k }
        if let env = ProcessInfo.processInfo.environment["JELLYTOKEN_API_KEY"], !env.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return env.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        return ""
    }

    var resolvedTtsBaseUrl: String {
        let b = ttsBaseUrl.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        return b.isEmpty ? "https://aiservice.jellytoken.com" : b
    }

    var resolvedTtsModelKey: String {
        let m = ttsModelKey.trimmingCharacters(in: .whitespacesAndNewlines)
        return m.isEmpty ? "qwen-audio-3.1-tts-flash" : m
    }

    var ttsReady: Bool {
        !resolvedTtsApiKey.isEmpty
    }

    var needsFirstLaunchOnboarding: Bool {
        !onboardingCompleted || (!grokLoggedIn && opencodeApiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !opencodeEnvPresent && !openaiCompatReady)
    }

    func ensureRuntimeDirectories() {
        let fm = FileManager.default
        let dirs = [
            petHome + "/live",
            petHome + "/live/sprites",
            petHome + "/run",
            petHome + "/workbench/runs",
            petHome + "/workbench/tools",
            petHome + "/workbench/skills",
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
        let env = ProcessInfo.processInfo.environment
        self.openaiEnvPresent = [env["PET_LLM_API_KEY"], env["OPENAI_API_KEY"], env["YUNWU_API_KEY"]]
            .compactMap { $0 }
            .contains { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        if let jKey = env["JEV_API_KEY"], !jKey.isEmpty {
            self.jevEnvPresent = true
        } else {
            self.jevEnvPresent = false
        }
        if let tKey = env["JELLYTOKEN_API_KEY"], !tKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            self.ttsEnvPresent = true
        } else {
            self.ttsEnvPresent = false
        }
        self.accessibilityGranted = AXIsProcessTrusted()
        self.screenRecordingGranted = CGPreflightScreenCaptureAccess()
        refreshLaunchAtLoginStatus()
    }

    private var launchAgentLabel: String { "dev.cyberpet.dafeiyu.autostart" }
    private var launchAgentPlistPath: String {
        NSHomeDirectory() + "/Library/LaunchAgents/\(launchAgentLabel).plist"
    }
    private var isRunningFromAppBundle: Bool {
        Bundle.main.bundleURL.pathExtension.lowercased() == "app"
    }

    private func preferredAppBundlePath() -> String? {
        if isRunningFromAppBundle {
            return Bundle.main.bundlePath
        }
        let installed = "/Applications/大肥鱼.app"
        if FileManager.default.fileExists(atPath: installed) {
            return installed
        }
        return nil
    }

    func refreshLaunchAtLoginStatus() {
        let smEnabled = isRunningFromAppBundle && (SMAppService.mainApp.status == .enabled)
        let agentExists = FileManager.default.fileExists(atPath: launchAgentPlistPath)
        self.launchAtLoginActive = smEnabled || agentExists
        if smEnabled {
            self.launchAtLoginHint = "已通过 macOS 系统登录项启用，开机登录自动打开大肥鱼。"
        } else if agentExists {
            self.launchAtLoginHint = "已通过用户启动项 (LaunchAgent) 启用，开机登录自动打开大肥鱼。"
        } else if launchAtLogin {
            self.launchAtLoginHint = "等待注册开机启动项（打包版 .app 启动后将自动生效）。"
        } else {
            self.launchAtLoginHint = "已关闭开机自动启动，需要时再手动打开大肥鱼。"
        }
    }

    /// Ensures the macOS Login Item / LaunchAgent matches `launchAtLogin` on app launch.
    /// Defaults to ON (`true`) so installed `大肥鱼.app` starts automatically after reboot/login.
    func syncLaunchAtLoginOnStartup() {
        guard isRunningFromAppBundle else {
            refreshLaunchAtLoginStatus()
            return
        }
        applyLaunchAtLogin(enabled: launchAtLogin)
    }

    /// Toggles Launch-at-Login immediately and persists the user preference to `shell-prefs.json`.
    func setLaunchAtLogin(_ enabled: Bool) {
        self.launchAtLogin = enabled
        saveShellPrefsOnly()
        applyLaunchAtLogin(enabled: enabled)
    }

    func applyLaunchAtLogin(enabled: Bool) {
        let fm = FileManager.default
        if enabled {
            // 1. Prefer native macOS 13+ SMAppService.mainApp when running inside a real .app bundle
            if isRunningFromAppBundle {
                do {
                    if SMAppService.mainApp.status != .enabled {
                        try SMAppService.mainApp.register()
                    }
                    if SMAppService.mainApp.status == .enabled {
                        // Remove fallback LaunchAgent so macOS never has duplicate autostart entries
                        try? fm.removeItem(atPath: launchAgentPlistPath)
                        refreshLaunchAtLoginStatus()
                        return
                    }
                    // If SMAppService requires manual approval or did not become `.enabled`,
                    // unregister it cleanly before using the reliable user LaunchAgent fallback.
                    try? SMAppService.mainApp.unregister()
                } catch {
                    try? SMAppService.mainApp.unregister()
                }
            }

            // 2. Fallback: standard per-user LaunchAgent plist (works cleanly even for local-signed .app)
            if let appPath = preferredAppBundlePath() {
                let agentsDir = NSHomeDirectory() + "/Library/LaunchAgents"
                try? fm.createDirectory(atPath: agentsDir, withIntermediateDirectories: true)
                let escapedAppPath = appPath
                    .replacingOccurrences(of: "&", with: "&amp;")
                    .replacingOccurrences(of: "<", with: "&lt;")
                    .replacingOccurrences(of: ">", with: "&gt;")
                    .replacingOccurrences(of: "\"", with: "&quot;")
                    .replacingOccurrences(of: "'", with: "&apos;")
                let plist = """
                <?xml version="1.0" encoding="UTF-8"?>
                <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
                <plist version="1.0">
                <dict>
                    <key>Label</key>
                    <string>\(launchAgentLabel)</string>
                    <key>ProgramArguments</key>
                    <array>
                        <string>/usr/bin/open</string>
                        <string>-a</string>
                        <string>\(escapedAppPath)</string>
                    </array>
                    <key>RunAtLoad</key>
                    <true/>
                    <key>LimitLoadToSessionType</key>
                    <string>Aqua</string>
                </dict>
                </plist>
                """
                try? plist.write(toFile: launchAgentPlistPath, atomically: true, encoding: .utf8)
            }
        } else {
            if isRunningFromAppBundle {
                try? SMAppService.mainApp.unregister()
            }
            try? fm.removeItem(atPath: launchAgentPlistPath)
        }
        refreshLaunchAtLoginStatus()
    }

    func openLoginItemsSettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.LoginItems-Settings.extension") {
            NSWorkspace.shared.open(url)
        }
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
            self.launchAtLogin = prefs.launchAtLogin
            self.musicListeningEnabled = prefs.musicListeningEnabled
            self.watchCommentaryInterval = prefs.watchCommentaryInterval
            self.screenGlanceInterval = prefs.screenGlanceInterval
            self.privacyBlockedApps = prefs.privacyBlockedApps
        }
        writeWatchTogetherPrefs()
        applyPrivacyBlockedApps()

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
            activeSkin: activeSkin,
            launchAtLogin: launchAtLogin,
            musicListeningEnabled: musicListeningEnabled,
            watchCommentaryInterval: watchCommentaryInterval,
            screenGlanceInterval: screenGlanceInterval,
            privacyBlockedApps: privacyBlockedApps
        )
        if let pData = try? JSONEncoder().encode(prefs) {
            try? pData.write(to: URL(fileURLWithPath: prefsPath))
        }
        writeWatchTogetherPrefs()
    }

    func applyPrivacyBlockedApps() {
        PrivacyFirewall.setCustomBlockedApps(
            privacyBlockedApps.components(separatedBy: CharacterSet(charactersIn: ",，、;；\n"))
        )
    }

    /// The kernel reads this file live (no restart) to pace her watch-together remarks.
    func writeWatchTogetherPrefs() {
        let obj: [String: Any] = ["commentary_interval_secs": Int(watchCommentaryInterval.rounded())]
        if let data = try? JSONSerialization.data(withJSONObject: obj) {
            try? data.write(to: URL(fileURLWithPath: petHome + "/live/watch_together.json"), options: .atomic)
        }
    }

    func saveAll(markOnboardingComplete: Bool = true) {
        ensureRuntimeDirectories()
        if markOnboardingComplete {
            self.onboardingCompleted = true
        }

        saveShellPrefsOnly()
        applyLaunchAtLogin(enabled: launchAtLogin)

        let cleanKey = opencodeApiKey.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "\"", with: "")
        let cleanOpenAiBase = openaiBaseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? "https://api.openai.com/v1"
            : openaiBaseUrl.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "\"", with: "")
        let cleanOpenAiKey = openaiApiKey.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "\"", with: "")
        let cleanOpenAiModel = openaiModel.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? "gpt-4o-mini"
            : openaiModel.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "\"", with: "")
        let cleanOpenAiReasoning = openaiReasoning.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "\"", with: "")
        let cleanJevKey = jevApiKey.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "\"", with: "")
        let cleanJevModel = jevModel.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? "jev-1.13.0"
            : jevModel.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "\"", with: "")
        let cleanDecisionBackend = ["auto", "jev", "llm", "heuristic"].contains(decisionBackend)
            ? decisionBackend
            : "auto"
        let cleanWebSearchMode = ["auto", "headless", "grok", "off"].contains(webSearchMode)
            ? webSearchMode
            : "auto"
        let cleanTtsBase = resolvedTtsBaseUrl.replacingOccurrences(of: "\"", with: "")
        let cleanTtsKey = ttsApiKey.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "\"", with: "")
        let cleanTtsModel = resolvedTtsModelKey.replacingOccurrences(of: "\"", with: "")
        let cleanTtsVoiceRef = ttsVoiceRef.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "\"", with: "")
        let cleanTtsVoiceName = ttsVoiceName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? "大肥鱼-软糯萌音"
            : ttsVoiceName.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "\"", with: "")
        let cleanTtsPrompt = ttsVoiceDesignPrompt
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "\"", with: "")
            .replacingOccurrences(of: "\n", with: " ")
        let cleanName = petName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? "大肥鱼"
            : petName.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "\"", with: "")
        let cleanRelayOrigin = remoteRelayOrigin.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? "https://remote.deepwood.cn"
            : remoteRelayOrigin.trimmingCharacters(in: .whitespacesAndNewlines)
                .trimmingCharacters(in: CharacterSet(charactersIn: "/"))
                .replacingOccurrences(of: "\"", with: "")
        let cleanRemoteUi = remoteUiName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? "dafeiyu"
            : remoteUiName.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "\"", with: "")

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
        openai_base_url = "\(cleanOpenAiBase)"
        openai_api_key = "\(cleanOpenAiKey)"
        openai_model = "\(cleanOpenAiModel)"
        openai_reasoning = "\(cleanOpenAiReasoning)"
        jev_api_key = "\(cleanJevKey)"
        jev_model = "\(cleanJevModel)"
        decision_backend = "\(cleanDecisionBackend)"
        web_search_mode = "\(cleanWebSearchMode)"
        aux_provider = "auto"
        base_url = "\(cleanOpenAiBase)"
        timeout_secs = 180

        [tts]
        enabled = \(ttsEnabled ? "true" : "false")
        speak_replies = \(ttsSpeakReplies ? "true" : "false")
        speak_proactive = \(ttsSpeakProactive ? "true" : "false")
        cute_sfx_enabled = \(ttsCuteSfxEnabled ? "true" : "false")
        provider = "jellytoken"
        base_url = "\(cleanTtsBase)"
        api_key = "\(cleanTtsKey)"
        model_key = "\(cleanTtsModel)"
        voice_ref = "\(cleanTtsVoiceRef)"
        voice_name = "\(cleanTtsVoiceName)"
        voice_design_prompt = "\(cleanTtsPrompt)"
        speed = \(String(format: "%.2f", ttsSpeed))
        pitch = \(String(format: "%.2f", ttsPitch))
        volume = \(String(format: "%.2f", ttsVolume))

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

        [remote]
        relay_origin = "\(cleanRelayOrigin)"
        ui_name = "\(cleanRemoteUi)"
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
            case ("llm", "openai_base_url"):
                if !unquoted.isEmpty { self.openaiBaseUrl = unquoted }
            case ("llm", "base_url"):
                if self.openaiBaseUrl == "https://api.openai.com/v1" && !unquoted.isEmpty {
                    self.openaiBaseUrl = unquoted
                }
            case ("llm", "openai_api_key"): self.openaiApiKey = unquoted
            case ("llm", "openai_model"):
                if !unquoted.isEmpty { self.openaiModel = unquoted }
            case ("llm", "openai_reasoning"): self.openaiReasoning = unquoted
            case ("llm", "jev_api_key"): self.jevApiKey = unquoted
            case ("llm", "jev_model"): self.jevModel = unquoted.isEmpty ? "jev-1.13.0" : unquoted
            case ("llm", "decision_backend"):
                let v = unquoted.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                self.decisionBackend = ["auto", "jev", "llm", "heuristic"].contains(v) ? v : "auto"
            case ("llm", "web_search_mode"):
                let v = unquoted.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                self.webSearchMode = ["auto", "headless", "grok", "off"].contains(v) ? v : "auto"
            case ("tts", "enabled"): self.ttsEnabled = (unquoted == "true")
            case ("tts", "speak_replies"): self.ttsSpeakReplies = (unquoted == "true")
            case ("tts", "speak_proactive"): self.ttsSpeakProactive = (unquoted == "true")
            case ("tts", "cute_sfx_enabled"): self.ttsCuteSfxEnabled = (unquoted == "true")
            case ("tts", "base_url"):
                if !unquoted.isEmpty { self.ttsBaseUrl = unquoted }
            case ("tts", "api_key"): self.ttsApiKey = unquoted
            case ("tts", "model_key"):
                if !unquoted.isEmpty { self.ttsModelKey = unquoted }
            case ("tts", "voice_ref"): self.ttsVoiceRef = unquoted
            case ("tts", "voice_name"):
                if !unquoted.isEmpty { self.ttsVoiceName = unquoted }
            case ("tts", "voice_design_prompt"):
                if !unquoted.isEmpty { self.ttsVoiceDesignPrompt = unquoted }
            case ("tts", "speed"):
                if let v = Double(unquoted) { self.ttsSpeed = max(0.7, min(1.5, v)) }
            case ("tts", "pitch"):
                if let v = Double(unquoted) { self.ttsPitch = max(0.7, min(1.4, v)) }
            case ("tts", "volume"):
                if let v = Double(unquoted) { self.ttsVolume = max(0.1, min(1.0, v)) }
            case ("duty_roster", "start_hour"): self.dutyStartHour = Int(unquoted) ?? 9
            case ("duty_roster", "start_minute"): self.dutyStartMinute = Int(unquoted) ?? 30
            case ("duty_roster", "end_hour"): self.dutyEndHour = Int(unquoted) ?? 18
            case ("duty_roster", "end_minute"): self.dutyEndMinute = Int(unquoted) ?? 30
            case ("hormone_cycle", "enabled"): self.hormoneEnabled = (unquoted == "true")
            case ("hormone_cycle", "initial_day"): self.hormoneDay = Int(unquoted) ?? 10
            case ("headless_browser", "idle_surf_enabled"): self.idleSurfEnabled = (unquoted == "true")
            case ("headless_browser", "surf_interval_secs"): self.surfIntervalSecs = Int(unquoted) ?? 180
            case ("remote", "relay_origin"):
                if !unquoted.isEmpty { self.remoteRelayOrigin = unquoted }
            case ("remote", "ui_name"):
                if !unquoted.isEmpty { self.remoteUiName = unquoted }
            default: break
            }
        }
    }
}
