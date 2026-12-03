import Foundation
import Combine
import Darwin

/// Async full-duplex Unix Domain Socket client connected to Ring 0 `pet-stem` (`~/.pet/run/stem.sock`).
/// Uses SEPARATE `readQueue` and `writeQueue` so outbound commands (`UserPrompt`, `Feed`, `SwitchModel`)
/// NEVER block behind the inbound read loop!
@MainActor
final class StemUdsClient: ObservableObject {
    @Published var connected: Bool = false
    @Published var snapshot: ModulatorSnapshot = .initial
    @Published var endocrineHistory: [ModulatorSnapshot] = []
    /// Real recorded past sleep-stage & energy history (loaded from `~/.pet/live/sleep_history.json` + live updated!)
    @Published var sleepHistory: [SleepEnergySample] = []
    /// Timestamp when the current eating animation started (drives multi-stage bowl -> chomp -> full belly!)
    var eatingStartRefTime: TimeInterval = 0
    var activeEatingItemId: String? = nil
    @Published var messages: [ChatLogEntry] = []
    /// Message IDs / tipKeys already tipped (`1A`: once per message, synced between floating bubble & chat history)
    @Published var tippedMessageIds: Set<String> = []
    /// Non-intrusive side toast shown beside DaFeiYu on tip rewards so her reply bubble is NEVER overwritten!
    @Published var sideToastText: String? = nil
    @Published var activeBubble: FloatingBubbleState? = FloatingBubbleState(
        messageId: "welcome",
        mode: .activity,
        thoughtText: nil,
        contentText: "嗨！我是蓝色大肥鱼喵~ 单击看我在做什么，双击聊天，右键设置 ✨",
        providerLabel: nil,
        updatedAt: Date()
    )
    @Published var surfing: SurfingStatus = SurfingStatus()
    @Published var pendingSignOff: PendingSignOff?
    @Published var ghostCursor: GhostCursorState = GhostCursorState()
    @Published var lastNotice: String?
    @Published var remoteStatus: RemoteStatusState = RemoteStatusState()
    /// Authoritative Music / Video co-presence state owned by BrainEngine ("off" | "music" | "video")
    @Published var mediaCompanion: MediaCompanionState = MediaCompanionState()
    /// L4 Persistent Situation Cognition & Attention Gate telemetry
    @Published var situationState: SituationState = SituationState()
    /// Live conversational facial expression pushed by BrainEngine / Jev (e.g., grumpy_tired when teased!)
    @Published var liveReactionMood: String?
    /// True when the user clicked the floating bubble to pin it open past the auto-hide timer
    @Published var isBubblePinned: Bool = false
    /// True while the user's pointer is hovering over the floating bubble (pauses auto-hide)
    @Published var isBubbleHovered: Bool = false
    /// True once an auto-hide countdown has been armed (immediately for autonomous popups;
    /// for host-initiated replies, only after user starts typing or clicks elsewhere!).
    @Published var isBubbleCountdownArmed: Bool = false
    /// Configurable bubble auto-hide timeout in seconds (default 10s; <= 0 disables auto-hide)
    var bubbleAutoHideSecs: Double = 10.0

    var onWindowSnapshotRequested: ((String, String?, String) -> Void)?
    /// Fires when DaFeiYu finishes speaking a chat reply or proactive/consumable message: `(text, isProactiveOrInteraction)`.
    var onAssistantSpeechReady: ((String, Bool) -> Void)?

    private let socketPath: String
    private let chatHistoryPath: String
    private let sleepHistoryPath: String
    private nonisolated(unsafe) var fd: Int32 = -1
    private let readQueue = DispatchQueue(label: "cyberpet.uds.read", qos: .userInitiated)
    private let writeQueue = DispatchQueue(label: "cyberpet.uds.write", qos: .userInitiated)
    private let writeLock = NSLock()
    private nonisolated(unsafe) var running = false
    private var activityAutoHideWork: DispatchWorkItem?
    private var reactionMoodResetWork: DispatchWorkItem?
    private var sideToastHideWork: DispatchWorkItem?
    private var lastSideToastText: String?
    private var lastSideToastAt: Date = .distantPast

    init(socketPath: String? = nil) {
        let home = ProcessInfo.processInfo.environment["PET_HOME"]
            ?? (NSHomeDirectory() + "/.pet")
        self.chatHistoryPath = home + "/live/chat-history.json"
        self.sleepHistoryPath = home + "/live/sleep_history.json"
        if let custom = socketPath {
            self.socketPath = custom
        } else if let env = ProcessInfo.processInfo.environment["PET_STEM_SOCKET"], !env.isEmpty {
            self.socketPath = env
        } else {
            self.socketPath = home + "/run/stem.sock"
        }
        loadChatHistory()
        loadSleepHistory()
        isBubbleCountdownArmed = true
        scheduleBubbleAutoHide(after: bubbleAutoHideSecs, expectedMessageId: "welcome")
    }

    func start() {
        guard !running else { return }
        running = true
        readQueue.async { [weak self] in
            self?.connectionLoop()
        }
    }

    func stop() {
        running = false
        closeSocket()
    }

    func dismissBubble() {
        activityAutoHideWork?.cancel()
        isBubblePinned = false
        isBubbleHovered = false
        isBubbleCountdownArmed = false
        activeBubble = nil
    }

    /// Hovering over the text bubble pauses any armed auto-dismiss timer; leaving resumes it ONLY if already armed & unpinned.
    func setBubbleHovered(_ hovering: Bool) {
        isBubbleHovered = hovering
        if hovering {
            activityAutoHideWork?.cancel()
        } else if isBubbleCountdownArmed && !isBubblePinned,
                  let cur = activeBubble,
                  (cur.mode == .reply || cur.mode == .activity) {
            scheduleBubbleAutoHide(after: bubbleAutoHideSecs, expectedMessageId: cur.messageId)
        }
    }

    /// Arms the configurable auto-hide countdown (default 10s) for a host-initiated reply bubble
    /// when the user starts typing in the input box or clicks somewhere else outside the bubble.
    func armBubbleAutoHideCountdown(reason: String) {
        guard let cur = activeBubble, (cur.mode == .reply || cur.mode == .activity) else { return }
        guard !isBubblePinned else { return }
        guard bubbleAutoHideSecs > 0.5 else { return }
        // Don't keep restarting the countdown if already armed for this bubble!
        guard !isBubbleCountdownArmed else { return }
        isBubbleCountdownArmed = true
        if !isBubbleHovered {
            scheduleBubbleAutoHide(after: bubbleAutoHideSecs, expectedMessageId: cur.messageId)
        }
    }

    /// Clicking the text bubble pins it open until manually dismissed (`×`) or a new message arrives.
    func pinBubble() {
        guard activeBubble != nil else { return }
        isBubblePinned = true
        isBubbleCountdownArmed = false
        activityAutoHideWork?.cancel()
    }

    func clearChatHistory() {
        messages.removeAll()
        saveChatHistory()
    }

    private func appendUserChatEntry(_ entry: ChatLogEntry) {
        messages.append(entry)
        if messages.count > 200 {
            messages.removeFirst(messages.count - 200)
        }
        saveChatHistory()
    }

    private func loadChatHistory() {
        guard let data = FileManager.default.contents(atPath: chatHistoryPath) else { return }
        let dec = JSONDecoder()
        dec.dateDecodingStrategy = .iso8601
        if let loaded = try? dec.decode([ChatLogEntry].self, from: data) {
            self.messages = loaded
            for entry in loaded where entry.tippedCoins > 0 {
                self.tippedMessageIds.insert(entry.tipKey)
            }
        }
    }

    private func saveChatHistory() {
        let enc = JSONEncoder()
        enc.dateEncodingStrategy = .iso8601
        if let data = try? enc.encode(messages) {
            try? data.write(to: URL(fileURLWithPath: chatHistoryPath))
            try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: chatHistoryPath)
        }
    }

    func loadSleepHistory() {
        guard let data = FileManager.default.contents(atPath: sleepHistoryPath),
              let loaded = try? JSONDecoder().decode([SleepEnergySample].self, from: data) else {
            return
        }
        let cutoff = UInt64(max(0, Date().timeIntervalSince1970 - 24 * 3600))
        self.sleepHistory = loaded.filter { $0.ts_unix >= cutoff }
    }

    private func recordLiveSleepHistory(from snap: ModulatorSnapshot) {
        let ts = snap.timestamp_unix > 0 ? snap.timestamp_unix : UInt64(max(0, Date().timeIntervalSince1970))
        let last = sleepHistory.last
        let stageChanged = last != nil && last?.sleep_stage != snap.sleep_stage
        let due = last == nil || ts >= (last!.ts_unix + 60)
        guard stageChanged || due else { return }
        let pct = snap.stamina_cap > 0 ? min(100.0, max(0.0, (snap.stamina / snap.stamina_cap) * 100.0)) : 0.0
        sleepHistory.append(SleepEnergySample(
            ts_unix: ts,
            sleep_stage: snap.sleep_stage,
            stamina_pct: (pct * 10.0).rounded() / 10.0,
            heart_rate_bpm: snap.heart_rate_bpm.rounded(),
            sleep_debt_pct: ((snap.sleep_debt * 100.0) * 10.0).rounded() / 10.0
        ))
        let cutoff = ts > 24 * 3600 ? ts - 24 * 3600 : 0
        if sleepHistory.count > 1600 || (sleepHistory.first?.ts_unix ?? ts) < cutoff {
            sleepHistory = sleepHistory.filter { $0.ts_unix >= cutoff }
            if sleepHistory.count > 1600 {
                sleepHistory.removeFirst(sleepHistory.count - 1600)
            }
        }
    }

    // MARK: - Outbound Shell -> Stem -> Kernel Actions

    func sendUserPrompt(_ text: String, ticket: CapabilityTicket? = nil, imagePaths: [String] = []) {
        let effectiveText = text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !imagePaths.isEmpty
            ? "帮我看看这张图"
            : text
        appendUserChatEntry(ChatLogEntry(
            isUser: true,
            text: effectiveText,
            mood: "user",
            surfUrl: nil,
            toolTrace: ticket != nil ? ["drag-to-grant"] : (imagePaths.isEmpty ? [] : ["pasted-image:\(imagePaths.count)"]),
            timestamp: Date(),
            imagePaths: imagePaths
        ))

        // Optimistic immediate thought bubble at T=0ms so host gets instant feedback
        activityAutoHideWork?.cancel()
        isBubblePinned = false
        isBubbleCountdownArmed = false
        activeBubble = FloatingBubbleState(
            messageId: "pending-\(UUID().uuidString)",
            mode: .thinking,
            thoughtText: imagePaths.isEmpty ? "正在思考中…" : "🖼️ 正在端侧识图并思考中…",
            contentText: "",
            providerLabel: nil,
            updatedAt: Date(),
            stayUntilUserLeaves: true
        )

        // Merge any pasted image paths into a read-only CapabilityTicket so Seatbelt scripts can inspect them too!
        let mergedTicket: CapabilityTicket? = {
            if imagePaths.isEmpty {
                return ticket
            }
            var paths = ticket?.granted_paths ?? []
            for p in imagePaths where !paths.contains(p) {
                paths.append(p)
            }
            return CapabilityTicket(
                ticket_id: ticket?.ticket_id ?? UUID().uuidString,
                granted_paths: paths,
                read_only: ticket?.read_only ?? true,
                allow_network: ticket?.allow_network ?? false,
                expires_at_unix: ticket?.expires_at_unix ?? UInt64(Date().timeIntervalSince1970) + 180
            )
        }()

        let dispatchEnvelope: (String?) -> Void = { [weak self] ocrText in
            guard let self = self else { return }
            var eventDict: [String: Any] = [
                "event_type": "user_prompt",
                "text": effectiveText
            ]
            if !imagePaths.isEmpty {
                eventDict["image_paths"] = imagePaths
            }
            if let ocr = ocrText, !ocr.isEmpty {
                eventDict["image_ocr_text"] = ocr
            }
            if let tk = mergedTicket {
                eventDict["attached_ticket"] = [
                    "ticket_id": tk.ticket_id,
                    "granted_paths": tk.granted_paths,
                    "read_only": tk.read_only,
                    "allow_network": tk.allow_network,
                    "expires_at_unix": tk.expires_at_unix
                ]
            }
            self.sendEnvelope(message: [
                "type": "organism_event",
                "event": eventDict
            ])
        }

        if imagePaths.isEmpty {
            dispatchEnvelope(nil)
        } else {
            Task {
                let ocr = await ClipboardImageHelper.runLocalVisionOCR(imagePaths: imagePaths)
                await MainActor.run {
                    dispatchEnvelope(ocr)
                }
            }
        }
    }

    func sendConsumable(_ itemId: String) {
        sendEnvelope(message: [
            "type": "organism_event",
            "event": [
                "event_type": "consumable_fed",
                "item_id": itemId
            ]
        ])
    }

    /// Host clicks `🐚 投币` under DaFeiYu's message (`1A`: +10 Shell Coins + Dopamine/Oxytocin boost, once per message).
    func sendTip(amount: Int = 10, messageId: String, excerpt: String) {
        let key = messageId.isEmpty ? "tip-\(UUID().uuidString)" : messageId
        guard !tippedMessageIds.contains(key) else { return }
        tippedMessageIds.insert(key)
        for idx in messages.indices where messages[idx].tipKey == key || messages[idx].id.uuidString == key {
            messages[idx].tippedCoins = amount
        }
        saveChatHistory()
        // Optimistic UI balance bump + side toast beside DaFeiYu (never overwrites her speech reply!)
        snapshot.shell_coins += amount
        snapshot.total_coins_earned += amount
        snapshot.total_tips_received += 1
        showSideToast("🐚 +\(amount) 贝壳币！多巴胺拉满 ✨（钱包 \(snapshot.shell_coins) 🐚）")
        sendEnvelope(message: [
            "type": "organism_event",
            "event": [
                "event_type": "user_tipped",
                "amount": amount,
                "message_id": key,
                "excerpt": String(excerpt.prefix(80))
            ]
        ])
    }

    /// Buys a food/care item or wishlist keepsake strictly spending DaFeiYu's own Shell Coins (`2A`).
    func buyShopItem(_ itemId: String) {
        sendCommand([
            "action": "buy_shop_item",
            "item_id": itemId,
            "autonomous": false
        ])
    }

    /// Deterministic preview helper for testing Kaduk 2026 hunger & autonomous shopping / coin-asking.
    func simulateHunger(_ hunger: Double) {
        sendCommand([
            "action": "simulate_hunger",
            "hunger": hunger
        ])
    }

    func sendPetted(intensity: Double = 0.8) {
        sendEnvelope(message: [
            "type": "organism_event",
            "event": [
                "event_type": "user_petted",
                "intensity": intensity
            ]
        ])
    }

    func sendDesktopDigest(app: String, bundleId: String, title: String, ocrDiff: String, idleSecs: UInt64, privacyRedacted: Bool) {
        sendEnvelope(message: [
            "type": "organism_event",
            "event": [
                "event_type": "desktop_digest_changed",
                "app": app,
                "bundle_id": bundleId,
                "title": title,
                "ocr_diff": ocrDiff,
                "idle_secs": idleSecs,
                "privacy_redacted": privacyRedacted
            ]
        ])
    }

    func sendAudioListening(
        playing: Bool,
        sourceApp: String,
        trackTitle: String,
        bpm: Double,
        energy: Double,
        bass: Double,
        mid: Double,
        treble: Double,
        vibeLabel: String,
        isVideoContext: Bool = false,
        lyricsSnippet: String = ""
    ) {
        sendEnvelope(message: [
            "type": "organism_event",
            "event": [
                "event_type": "audio_listening",
                "playing": playing,
                "source_app": sourceApp,
                "track_title": trackTitle,
                "bpm": bpm,
                "energy": energy,
                "bass_energy": bass,
                "mid_energy": mid,
                "treble_energy": treble,
                "vibe_label": vibeLabel,
                "is_video_context": isVideoContext,
                "lyrics_snippet": lyricsSnippet
            ]
        ])
    }

    func sendVideoFrameDigest(
        sourceApp: String,
        windowTitle: String,
        framePath: String?,
        transcriptChunk: String,
        sceneChangeScore: Double,
        audioSpike: Double,
        isMusicLyrics: Bool = false
    ) {
        var event: [String: Any] = [
            "event_type": "video_frame_digest",
            "source_app": sourceApp,
            "window_title": windowTitle,
            "transcript_chunk": transcriptChunk,
            "scene_change_score": sceneChangeScore,
            "audio_spike": audioSpike,
            "is_music_lyrics": isMusicLyrics
        ]
        if let fp = framePath {
            event["frame_path"] = fp
        }
        sendEnvelope(message: [
            "type": "organism_event",
            "event": event
        ])
    }

    /// Periodic screen glance (see `ScreenGlanceManager`): path of a rolling JPEG + what was in focus.
    func sendScreenGlance(framePath: String, sourceApp: String, windowTitle: String, changeScore: Double, idleSecs: UInt64) {
        sendEnvelope(message: [
            "type": "organism_event",
            "event": [
                "event_type": "screen_glance",
                "frame_path": framePath,
                "source_app": sourceApp,
                "window_title": windowTitle,
                "change_score": changeScore,
                "idle_secs": idleSecs
            ]
        ])
    }

    func setMediaCompanion(mode: String, targetApp: String? = nil, title: String? = nil, invited: Bool = true) {
        var payload: [String: Any] = [
            "action": "set_media_companion",
            "mode": mode,
            "invited": invited
        ]
        if let app = targetApp, !app.isEmpty { payload["target_app"] = app }
        if let t = title, !t.isEmpty { payload["source_title"] = t }
        sendCommand(payload)
    }

    func setPrivacyPause(paused: Bool, durationSecs: UInt64? = nil, clearCache: Bool = false) {
        if paused {
            let until: UInt64 = (durationSecs ?? 0) > 0
                ? UInt64(max(0, Date().timeIntervalSince1970)) + (durationSecs ?? 0)
                : UInt64.max
            PrivacyFirewall.setUpstreamPausedUntil(until)
        } else {
            PrivacyFirewall.setUpstreamPausedUntil(nil)
        }
        var payload: [String: Any] = [
            "action": "set_privacy_pause",
            "paused": paused,
            "clear_cache": clearCache
        ]
        if let d = durationSecs { payload["duration_secs"] = d }
        sendCommand(payload)
    }

    func querySituationState() {
        sendCommand(["action": "query_situation_state"])
    }

    func sendCommand(_ commandPayload: [String: Any]) {
        sendEnvelope(message: [
            "type": "organism_event",
            "event": [
                "event_type": "command",
                "action": commandPayload["action"] ?? ""
            ].merging(commandPayload) { _, new in new }
        ])
    }

    func sendOvertime(hours: UInt64) {
        let until = UInt64(Date().timeIntervalSince1970) + hours * 3600
        sendEnvelope(message: [
            "type": "organism_event",
            "event": [
                "event_type": "schedule_updated",
                "duty_windows": [],
                "overtime_until": until
            ]
        ])
    }

    func sendSignOffDecision(requestId: String, approved: Bool, note: String? = nil) {
        if pendingSignOff?.requestId == requestId {
            pendingSignOff = nil
        }
        var msg: [String: Any] = [
            "type": "sign_off_decision",
            "request_id": requestId,
            "approved": approved
        ]
        if let n = note { msg["note"] = n }
        sendEnvelope(message: msg)
    }

    func sendWindowSnapshotReply(requestId: String, imageBase64: String?, redacted: Bool, error: String? = nil) {
        var msg: [String: Any] = [
            "type": "window_snapshot_reply",
            "request_id": requestId,
            "mime_type": "image/png",
            "redacted": redacted
        ]
        if let img = imageBase64 { msg["image_base64"] = img }
        if let err = error { msg["error"] = err }
        sendEnvelope(message: msg)
    }

    func sendCuaUserYield(reason: String = "host moved physical mouse") {
        ghostCursor.visible = false
        sendEnvelope(message: [
            "type": "cua_user_yield",
            "reason": reason
        ])
    }

    func setRemoteControl(enabled: Bool, relayOrigin: String? = nil) {
        var payload: [String: Any] = [
            "action": "set_remote_control",
            "enabled": enabled
        ]
        if let origin = relayOrigin, !origin.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            payload["relay_origin"] = origin.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        sendCommand(payload)
    }

    func rotateRemoteRoom() {
        sendCommand(["action": "rotate_remote_room"])
    }

    func queryRemoteStatus() {
        sendCommand(["action": "query_remote_status"])
    }

    // MARK: - Low-level Full-Duplex Framed UDS Loop

    private func sendEnvelope(message: [String: Any]) {
        let env: [String: Any] = [
            "id": UUID().uuidString.lowercased(),
            "ts_unix_ms": UInt64(Date().timeIntervalSince1970 * 1000.0),
            "message": message
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: env) else { return }
        writeQueue.async { [weak self] in
            self?.writeFrame(data)
        }
    }

    nonisolated private func connectionLoop() {
        while running {
            let sock = connectUnixSocket(path: socketPath)
            if sock < 0 {
                Task { @MainActor in self.connected = false }
                Thread.sleep(forTimeInterval: 1.0)
                continue
            }

            writeLock.lock()
            fd = sock
            writeLock.unlock()

            Task { @MainActor in
                self.connected = true
                self.sendEnvelope(message: [
                    "type": "hello",
                    "client_name": "macos-shell",
                    "version": "0.2.0"
                ])
                self.querySituationState()
            }

            while running {
                // This loop never returns to GCD, so the queue's own autorelease
                // pool never drains. Without a per-frame pool every frame's
                // JSONSerialization objects (strings, dictionaries, numbers)
                // stayed alive forever and the shell grew past 1 GB.
                let keepGoing: Bool = autoreleasepool {
                    guard let frameData = readFrame(fd: sock) else { return false }
                    handleInboundFrame(frameData)
                    return true
                }
                if !keepGoing { break }
            }

            closeSocket()
            Task { @MainActor in self.connected = false }
            Thread.sleep(forTimeInterval: 0.6)
        }
    }

    nonisolated private func handleInboundFrame(_ data: Data) {
        guard let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let msg = obj["message"] as? [String: Any],
              let type = msg["type"] as? String else {
            return
        }

        Task { @MainActor in
            switch type {
            case "modulator_snapshot":
                if let snapDict = msg["snapshot"],
                   let snapData = try? JSONSerialization.data(withJSONObject: snapDict),
                   let parsed = try? JSONDecoder().decode(ModulatorSnapshot.self, from: snapData) {
                    self.snapshot = parsed
                    if parsed.avatar_pose_hint.hasPrefix("eating:") {
                        let item = String(parsed.avatar_pose_hint.dropFirst("eating:".count))
                        if self.activeEatingItemId != item {
                            self.activeEatingItemId = item
                            self.eatingStartRefTime = Date().timeIntervalSinceReferenceDate
                        }
                    } else {
                        self.activeEatingItemId = nil
                    }
                    self.recordLiveSleepHistory(from: parsed)
                    self.endocrineHistory.append(parsed)
                    if self.endocrineHistory.count > 180 {
                        self.endocrineHistory.removeFirst(self.endocrineHistory.count - 180)
                    }
                }

            case "stream_event":
                let mid = msg["message_id"] as? String ?? UUID().uuidString
                let kind = msg["kind"] as? String ?? ""
                let delta = msg["delta"] as? String ?? ""
                let provider = msg["provider"] as? String
                let mood = msg["mood"] as? String
                self.handleStreamEvent(messageId: mid, kind: kind, delta: delta, mood: mood, provider: provider)

            case "assistant_message":
                let text = msg["text"] as? String ?? ""
                let mood = msg["mood"] as? String ?? "active_happy"
                let surfUrl = msg["surf_url"] as? String
                let trace = msg["tool_trace"] as? [String] ?? []
                let imagePaths = msg["image_paths"] as? [String] ?? []
                let isBackgroundMsg = trace.contains("autonomous_headless_surf") || trace.contains("proactive_companion")
                // Strictly keep ONLY real host <-> DaFeiYu chat turns in chat history (exclude background self-actions, config/feed notices!)
                let isSelfActivityOrSystem = trace.contains(where: { t in
                    t == "autonomous_headless_surf"
                        || t == "rem_dream_study"
                        || t == "config.reload"
                        || t.hasPrefix("llm.switch")
                        || t.hasPrefix("consumable:")
                })
                if !text.isEmpty {
                    let bubbleTipKey = self.activeBubble?.messageId ?? "msg-\(UUID().uuidString)"
                    if !isSelfActivityOrSystem {
                        self.appendUserChatEntry(ChatLogEntry(
                            isUser: false,
                            text: text,
                            mood: mood,
                            surfUrl: surfUrl,
                            toolTrace: trace,
                            timestamp: Date(),
                            imagePaths: imagePaths,
                            tipKey: bubbleTipKey,
                            tippedCoins: self.tippedMessageIds.contains(bubbleTipKey) ? 10 : 0
                        ))
                    }
                    // Never let a background surf/proactive event overwrite an active user conversation!
                    let userTurnActive = (self.activeBubble?.mode == .thinking || self.activeBubble?.mode == .streaming)
                    if isBackgroundMsg && userTurnActive {
                        return
                    }
                    self.applyReactionMood(mood, durationSecs: 32.0, isActivityHint: false)
                    let isSilentSystem = trace.contains(where: { t in
                        t == "autonomous_headless_surf"
                            || t == "rem_dream_study"
                            || t == "config.reload"
                            || t.hasPrefix("llm.switch")
                    })
                    if !isSilentSystem {
                        let isProactiveOrInteraction = trace.contains("proactive_companion")
                            || trace.contains(where: { $0.hasPrefix("consumable:") || $0.hasPrefix("shop.") })
                        self.onAssistantSpeechReady?(text, isProactiveOrInteraction)
                    }
                    // Ensure bubble shows final text AND any extracted image thumbnails even if text already streamed!
                    if self.activeBubble == nil || self.activeBubble?.mode == .thinking {
                        let mid = bubbleTipKey
                        let isHostReply = !isBackgroundMsg && !isSelfActivityOrSystem
                        self.isBubblePinned = false
                        self.activityAutoHideWork?.cancel()
                        self.activeBubble = FloatingBubbleState(
                            messageId: mid,
                            mode: .reply,
                            thoughtText: self.activeBubble?.thoughtText,
                            contentText: text,
                            providerLabel: trace.first,
                            updatedAt: Date(),
                            stayUntilUserLeaves: isHostReply,
                            imagePaths: imagePaths
                        )
                        if isHostReply {
                            // Host-initiated reply stays visible until user starts typing or clicks elsewhere!
                            self.isBubbleCountdownArmed = false
                        } else {
                            self.isBubbleCountdownArmed = true
                            self.scheduleBubbleAutoHide(after: self.bubbleAutoHideSecs, expectedMessageId: mid)
                        }
                    } else if !imagePaths.isEmpty, var cur = self.activeBubble {
                        cur.imagePaths = imagePaths
                        cur.updatedAt = Date()
                        self.activeBubble = cur
                    }
                }

            case "surfing_status":
                self.surfing = SurfingStatus(
                    active: msg["active"] as? Bool ?? false,
                    paused: msg["paused"] as? Bool ?? false,
                    currentUrl: msg["current_url"] as? String,
                    pageTitle: msg["page_title"] as? String,
                    summary: msg["summary"] as? String
                )

            case "sign_off_request":
                self.pendingSignOff = PendingSignOff(
                    requestId: msg["request_id"] as? String ?? UUID().uuidString,
                    kind: msg["kind"] as? String ?? "action",
                    title: msg["title"] as? String ?? "待签字确认单",
                    summary: msg["summary"] as? String ?? "",
                    diffPreview: msg["diff_preview"] as? String,
                    riskLevel: msg["risk_level"] as? String ?? "medium"
                )

            case "ghost_cursor_command":
                self.ghostCursor = GhostCursorState(
                    visible: msg["visible"] as? Bool ?? false,
                    x: msg["x"] as? Double ?? 640,
                    y: msg["y"] as? Double ?? 400,
                    actionLabel: msg["action_label"] as? String ?? "",
                    clicking: msg["clicking"] as? Bool ?? false
                )

            case "request_window_snapshot":
                let reqId = msg["request_id"] as? String ?? ""
                let targetApp = msg["target_app"] as? String
                let reason = msg["reason"] as? String ?? ""
                self.onWindowSnapshotRequested?(reqId, targetApp, reason)

            case "evolution_status", "stem_notice":
                let text = msg["message"] as? String ?? ""
                if !text.isEmpty {
                    self.lastNotice = text
                    self.handleStreamEvent(messageId: "notice-\(UUID().uuidString)", kind: "activity", delta: text, mood: nil, provider: nil)
                }

            case "remote_status":
                self.remoteStatus = RemoteStatusState(
                    enabled: msg["enabled"] as? Bool ?? false,
                    status: msg["status"] as? String ?? "off",
                    pairUrl: msg["pair_url"] as? String,
                    relay: msg["relay"] as? String ?? "https://remote.deepwood.cn",
                    error: msg["error"] as? String
                )

            case "media_companion_status":
                let expNum = msg["expires_at_unix"] as? NSNumber
                self.mediaCompanion = MediaCompanionState(
                    mode: msg["mode"] as? String ?? "off",
                    invitedByHost: msg["invited_by_host"] as? Bool ?? false,
                    targetApp: msg["target_app"] as? String,
                    title: msg["title"] as? String,
                    reason: msg["reason"] as? String ?? "",
                    expiresAtUnix: expNum?.uint64Value
                )

            case "situation_status":
                let pausedNum = msg["privacy_paused_until"] as? NSNumber
                let pausedUntil = pausedNum?.uint64Value
                PrivacyFirewall.setUpstreamPausedUntil(pausedUntil)
                self.situationState = SituationState(
                    currentActivity: msg["current_activity"] as? String ?? "",
                    inferredGoal: msg["inferred_goal"] as? String ?? "",
                    completedSteps: msg["completed_steps"] as? [String] ?? [],
                    activeBlockers: msg["active_blockers"] as? [String] ?? [],
                    confidence: (msg["confidence"] as? NSNumber)?.doubleValue ?? 0.0,
                    flowDepth: (msg["flow_depth"] as? NSNumber)?.doubleValue ?? 0.0,
                    interruptibility: (msg["interruptibility"] as? NSNumber)?.doubleValue ?? 0.55,
                    attentionBudgetUsedHour: (msg["attention_budget_used_hour"] as? NSNumber)?.intValue ?? 0,
                    attentionBudgetLimitHour: (msg["attention_budget_limit_hour"] as? NSNumber)?.intValue ?? 8,
                    privacyPausedUntil: pausedUntil,
                    updatedUnix: (msg["updated_unix"] as? NSNumber)?.uint64Value ?? 0,
                    workstreams: (msg["workstreams"] as? [[String: Any]] ?? []).map { w in
                        HostWorkstream(
                            title: w["title"] as? String ?? "",
                            kind: w["kind"] as? String ?? "",
                            goal: w["goal"] as? String ?? "",
                            status: w["status"] as? String ?? "",
                            blockers: w["blockers"] as? [String] ?? [],
                            lastActiveUnix: (w["last_active_unix"] as? NSNumber)?.uint64Value ?? 0,
                            active: w["active"] as? Bool ?? false
                        )
                    }
                )

            default:
                break
            }
        }
    }

    private func isGenericIdleOrSurfMood(_ m: String) -> Bool {
        switch m {
        case "active_happy", "surfing_idle", "idle_daydream", "idle_curious", "joy_wave", "cur_magnify", "cur_browse_tablet":
            return true
        default:
            return false
        }
    }

    private func isPhysiologicallyLowEnergy(_ snap: ModulatorSnapshot) -> Bool {
        let staminaRatio = snap.stamina_cap > 0 ? (snap.stamina / snap.stamina_cap) : 0.8
        return snap.sleep_stage == "Drowsy"
            || snap.sleep_drive >= 0.62
            || snap.mental_fatigue >= 0.65
            || snap.sleep_debt >= 0.45
            || snap.discomfort >= 0.30
            || staminaRatio < 0.25
            || snap.mindset_state.contains("疲惫")
            || snap.mindset_state.contains("用脑过度")
            || snap.mindset_state.contains("低电量")
            || snap.mindset_state.contains("犯困")
    }

    private func applyReactionMood(_ rawMood: String?, durationSecs: Double = 24.0, isActivityHint: Bool = false) {
        guard let m = rawMood, !m.isEmpty else { return }
        // Never let a generic background activity/status hint (e.g. `active_happy`, `surfing_idle`, `cur_magnify`)
        // overwrite DaFeiYu's genuine tired / drowsy / fatigued / discomfort face!
        if isActivityHint && isGenericIdleOrSurfMood(m) && isPhysiologicallyLowEnergy(snapshot) {
            return
        }
        reactionMoodResetWork?.cancel()
        liveReactionMood = m
        let work = DispatchWorkItem { [weak self] in
            Task { @MainActor in
                self?.liveReactionMood = nil
            }
        }
        reactionMoodResetWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + durationSecs, execute: work)
    }

    private func handleStreamEvent(messageId: String, kind: String, delta: String, mood: String?, provider: String?) {
        let isProactive = (provider == "proactive")
        let userTurnBusy = (activeBubble?.mode == .thinking || activeBubble?.mode == .streaming) && activeBubble?.providerLabel != "proactive"
        if isProactive && userTurnBusy {
            // Never let a background proactive nudge hijack an in-flight user conversation!
            return
        }

        switch kind {
        case "thinking_start":
            applyReactionMood(mood, durationSecs: 24.0)
            isBubblePinned = false
            isBubbleCountdownArmed = false
            activityAutoHideWork?.cancel()
            activeBubble = FloatingBubbleState(
                messageId: messageId,
                mode: .thinking,
                thoughtText: delta.isEmpty ? "正在思考中…" : delta,
                contentText: "",
                providerLabel: provider,
                updatedAt: Date(),
                stayUntilUserLeaves: !isProactive
            )

        case "thinking_summary":
            applyReactionMood(mood, durationSecs: 24.0)
            if var cur = activeBubble, cur.messageId == messageId, cur.mode == .thinking {
                cur.thoughtText = delta
                if let p = provider { cur.providerLabel = p }
                cur.updatedAt = Date()
                activeBubble = cur
            } else if activeBubble == nil || activeBubble?.mode != .streaming {
                isBubblePinned = false
                isBubbleCountdownArmed = false
                activityAutoHideWork?.cancel()
                activeBubble = FloatingBubbleState(
                    messageId: messageId,
                    mode: .thinking,
                    thoughtText: delta,
                    contentText: "",
                    providerLabel: provider,
                    updatedAt: Date(),
                    stayUntilUserLeaves: !isProactive
                )
            }

        case "text_delta":
            applyReactionMood(mood, durationSecs: 26.0)
            activityAutoHideWork?.cancel()
            if var cur = activeBubble, cur.messageId == messageId {
                cur.mode = .streaming
                cur.contentText += delta
                cur.updatedAt = Date()
                activeBubble = cur
            } else {
                isBubblePinned = false
                isBubbleCountdownArmed = false
                activeBubble = FloatingBubbleState(
                    messageId: messageId,
                    mode: .streaming,
                    thoughtText: activeBubble?.thoughtText,
                    contentText: delta,
                    providerLabel: provider,
                    updatedAt: Date(),
                    stayUntilUserLeaves: !isProactive
                )
            }

        case "done":
            applyReactionMood(mood, durationSecs: 30.0)
            if var cur = activeBubble, cur.messageId == messageId {
                cur.mode = .reply
                cur.updatedAt = Date()
                activeBubble = cur
                if cur.stayUntilUserLeaves {
                    // Reply to user's message: stay open until user starts typing or clicks elsewhere!
                    isBubbleCountdownArmed = false
                    activityAutoHideWork?.cancel()
                } else {
                    // Self-initiated proactive nudge: auto-hide automatically after bubbleAutoHideSecs!
                    isBubbleCountdownArmed = true
                    scheduleBubbleAutoHide(after: bubbleAutoHideSecs, expectedMessageId: messageId)
                }
            }

        case "activity":
            // Tip, scheduled-sleep, and generic agent toast notifications
            // ALWAYS pop up as a non-intrusive side toast beside DaFeiYu and NEVER replace chat bubbles!
            if provider == "agent_toast" {
                showSideToast(delta, duration: 4.5, dedupeSecs: 25.0)
                return
            }
            if provider == "watch_together" {
                // Her watch-together remark is something she *says*, so voice it like a proactive line.
                let spoken = delta.replacingOccurrences(of: "🍿", with: "").trimmingCharacters(in: .whitespaces)
                if !spoken.isEmpty {
                    onAssistantSpeechReady?(spoken, true)
                }
            }
            if provider == "tip_toast" || provider == "sleep_toast" || delta.contains("贝壳币投币") {
                applyReactionMood(mood, durationSecs: provider == "sleep_toast" ? 18.0 : 12.0, isActivityHint: true)
                showSideToast(delta, duration: provider == "sleep_toast" ? 4.8 : 3.6)
                return
            }
            // Never interrupt an active user thinking/streaming reply OR a host-initiated chat reply!
            if let cur = activeBubble {
                if cur.mode == .thinking || cur.mode == .streaming {
                    return
                }
                if cur.mode == .reply && cur.stayUntilUserLeaves {
                    showSideToast(delta, duration: 3.6, dedupeSecs: 15.0)
                    return
                }
            }
            applyReactionMood(mood, durationSecs: max(14.0, bubbleAutoHideSecs), isActivityHint: true)
            isBubblePinned = false
            isBubbleCountdownArmed = true
            activeBubble = FloatingBubbleState(
                messageId: messageId,
                mode: .activity,
                thoughtText: nil,
                contentText: delta,
                providerLabel: provider,
                updatedAt: Date(),
                stayUntilUserLeaves: false
            )
            scheduleBubbleAutoHide(after: bubbleAutoHideSecs, expectedMessageId: messageId)

        default:
            break
        }
    }

    func showSideToast(_ text: String, duration: Double = 3.6, dedupeSecs: Double = 0) {
        let now = Date()
        if dedupeSecs > 0, lastSideToastText == text, now.timeIntervalSince(lastSideToastAt) < dedupeSecs {
            return
        }
        lastSideToastText = text
        lastSideToastAt = now
        sideToastHideWork?.cancel()
        sideToastText = text
        let work = DispatchWorkItem { [weak self] in
            Task { @MainActor in
                self?.sideToastText = nil
            }
        }
        sideToastHideWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + duration, execute: work)
    }

    private func scheduleBubbleAutoHide(after seconds: Double, expectedMessageId: String) {
        activityAutoHideWork?.cancel()
        guard seconds > 0.5 else { return }
        guard !isBubbleHovered && !isBubblePinned else { return }
        let work = DispatchWorkItem { [weak self] in
            Task { @MainActor in
                guard let self = self else { return }
                guard !self.isBubbleHovered && !self.isBubblePinned else { return }
                if let cur = self.activeBubble,
                   cur.messageId == expectedMessageId,
                   (cur.mode == .reply || cur.mode == .activity) {
                    self.activeBubble = nil
                }
            }
        }
        activityAutoHideWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds, execute: work)
    }

    nonisolated private func connectUnixSocket(path: String) -> Int32 {
        let sock = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard sock >= 0 else { return -1 }

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let maxLen = MemoryLayout.size(ofValue: addr.sun_path)
        let bytes = path.utf8CString
        guard bytes.count <= maxLen else {
            Darwin.close(sock)
            return -1
        }
        withUnsafeMutableBytes(of: &addr.sun_path) { rawBuf in
            bytes.withUnsafeBytes { src in
                rawBuf.copyMemory(from: src)
            }
        }

        let res = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.connect(sock, sockPtr, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        if res != 0 {
            Darwin.close(sock)
            return -1
        }
        return sock
    }

    nonisolated private func writeFrame(_ payload: Data) {
        writeLock.lock()
        let currentFd = fd
        writeLock.unlock()
        guard currentFd >= 0 else { return }

        var lenBE = UInt32(payload.count).bigEndian
        var framed = Data(bytes: &lenBE, count: 4)
        framed.append(payload)

        framed.withUnsafeBytes { buf in
            guard let base = buf.baseAddress else { return }
            var sent = 0
            while sent < framed.count {
                let n = Darwin.send(currentFd, base.advanced(by: sent), framed.count - sent, 0)
                if n <= 0 { break }
                sent += n
            }
        }
    }

    nonisolated private func readFrame(fd: Int32) -> Data? {
        guard let header = readExact(fd: fd, count: 4) else { return nil }
        let len = header.withUnsafeBytes { ptr -> UInt32 in
            ptr.load(as: UInt32.self).bigEndian
        }
        guard len > 0 && len <= 16 * 1024 * 1024 else { return nil }
        return readExact(fd: fd, count: Int(len))
    }

    nonisolated private func readExact(fd: Int32, count: Int) -> Data? {
        var data = Data(count: count)
        var offset = 0
        while offset < count {
            let n = data.withUnsafeMutableBytes { buf -> Int in
                guard let base = buf.baseAddress else { return -1 }
                return Darwin.recv(fd, base.advanced(by: offset), count - offset, 0)
            }
            if n <= 0 { return nil }
            offset += n
        }
        return data
    }

    nonisolated private func closeSocket() {
        writeLock.lock()
        if fd >= 0 {
            Darwin.close(fd)
            fd = -1
        }
        writeLock.unlock()
    }
}
