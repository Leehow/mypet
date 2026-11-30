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
    @Published var messages: [ChatLogEntry] = []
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

    private let socketPath: String
    private let chatHistoryPath: String
    private nonisolated(unsafe) var fd: Int32 = -1
    private let readQueue = DispatchQueue(label: "cyberpet.uds.read", qos: .userInitiated)
    private let writeQueue = DispatchQueue(label: "cyberpet.uds.write", qos: .userInitiated)
    private let writeLock = NSLock()
    private nonisolated(unsafe) var running = false
    private var activityAutoHideWork: DispatchWorkItem?
    private var reactionMoodResetWork: DispatchWorkItem?

    init(socketPath: String? = nil) {
        let home = ProcessInfo.processInfo.environment["PET_HOME"]
            ?? (NSHomeDirectory() + "/.pet")
        self.chatHistoryPath = home + "/live/chat-history.json"
        if let custom = socketPath {
            self.socketPath = custom
        } else if let env = ProcessInfo.processInfo.environment["PET_STEM_SOCKET"], !env.isEmpty {
            self.socketPath = env
        } else {
            self.socketPath = home + "/run/stem.sock"
        }
        loadChatHistory()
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
            }

            while running {
                guard let frameData = readFrame(fd: sock) else {
                    break
                }
                handleInboundFrame(frameData)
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
                    if !isSelfActivityOrSystem {
                        self.appendUserChatEntry(ChatLogEntry(
                            isUser: false,
                            text: text,
                            mood: mood,
                            surfUrl: surfUrl,
                            toolTrace: trace,
                            timestamp: Date(),
                            imagePaths: imagePaths
                        ))
                    }
                    // Never let a background surf/proactive event overwrite an active user conversation!
                    let userTurnActive = (self.activeBubble?.mode == .thinking || self.activeBubble?.mode == .streaming)
                    if isBackgroundMsg && userTurnActive {
                        return
                    }
                    self.applyReactionMood(mood, durationSecs: 14.0)
                    // Ensure bubble shows final text AND any extracted image thumbnails even if text already streamed!
                    if self.activeBubble == nil || self.activeBubble?.mode == .thinking {
                        let mid = "msg-\(UUID().uuidString)"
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

            default:
                break
            }
        }
    }

    private func applyReactionMood(_ rawMood: String?, durationSecs: Double = 10.0) {
        guard let m = rawMood, !m.isEmpty else { return }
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
            applyReactionMood(mood, durationSecs: 18.0)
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
            applyReactionMood(mood, durationSecs: 18.0)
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
            applyReactionMood(mood, durationSecs: 16.0)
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
            applyReactionMood(mood, durationSecs: 14.0)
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
            // Never interrupt an active user thinking/streaming reply with background whispers!
            if let cur = activeBubble, (cur.mode == .thinking || cur.mode == .streaming) {
                return
            }
            applyReactionMood(mood, durationSecs: max(8.0, bubbleAutoHideSecs))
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
