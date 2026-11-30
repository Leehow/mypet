import Foundation
import Combine
import Darwin

/// Async full-duplex Unix Domain Socket client connected to Ring 0 `pet-stem` (`~/.pet/run/stem.sock`).
/// Uses 4-byte big-endian length-prefixed JSON framing and auto-reconnects seamlessly across kernel hot-swaps.
@MainActor
final class StemUdsClient: ObservableObject {
    @Published var connected: Bool = false
    @Published var snapshot: ModulatorSnapshot = .initial
    @Published var messages: [ChatLogEntry] = [
        ChatLogEntry(
            isUser: false,
            text: "嗨！我是蓝色大肥鱼喵~ 左键点我可以聊天或看体力，右键点我可以随时配置 Grok / OpenCode Key 与预览情绪动画，拖文件到我身上就能只读授权分析，我无聊时还会用内置无头浏览器偷偷上网冲浪哦！",
            mood: "active_happy",
            surfUrl: nil,
            toolTrace: [],
            timestamp: Date()
        )
    ]
    @Published var surfing: SurfingStatus = SurfingStatus()
    @Published var pendingSignOff: PendingSignOff?
    @Published var ghostCursor: GhostCursorState = GhostCursorState()
    @Published var lastNotice: String?

    var onWindowSnapshotRequested: ((String, String?, String) -> Void)?

    private let socketPath: String
    private nonisolated(unsafe) var fd: Int32 = -1
    private let ioQueue = DispatchQueue(label: "cyberpet.uds.io", qos: .userInitiated)
    private let writeLock = NSLock()
    private nonisolated(unsafe) var running = false

    init(socketPath: String? = nil) {
        if let custom = socketPath {
            self.socketPath = custom
        } else if let env = ProcessInfo.processInfo.environment["PET_STEM_SOCKET"], !env.isEmpty {
            self.socketPath = env
        } else {
            let home = ProcessInfo.processInfo.environment["PET_HOME"]
                ?? (NSHomeDirectory() + "/.pet")
            self.socketPath = home + "/run/stem.sock"
        }
    }

    func start() {
        guard !running else { return }
        running = true
        ioQueue.async { [weak self] in
            self?.connectionLoop()
        }
    }

    func stop() {
        running = false
        closeSocket()
    }

    // MARK: - Outbound Shell -> Stem -> Kernel Actions

    func sendUserPrompt(_ text: String, ticket: CapabilityTicket? = nil) {
        messages.append(ChatLogEntry(
            isUser: true,
            text: text,
            mood: "user",
            surfUrl: nil,
            toolTrace: ticket != nil ? ["drag-to-grant"] : [],
            timestamp: Date()
        ))

        var eventDict: [String: Any] = [
            "event_type": "user_prompt",
            "text": text
        ]
        if let tk = ticket {
            eventDict["attached_ticket"] = [
                "ticket_id": tk.ticket_id,
                "granted_paths": tk.granted_paths,
                "read_only": tk.read_only,
                "allow_network": tk.allow_network,
                "expires_at_unix": tk.expires_at_unix
            ]
        }
        sendEnvelope(message: [
            "type": "organism_event",
            "event": eventDict
        ])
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

    // MARK: - Low-level Framed UDS Loop

    private func sendEnvelope(message: [String: Any]) {
        let env: [String: Any] = [
            "id": UUID().uuidString.lowercased(),
            "ts_unix_ms": UInt64(Date().timeIntervalSince1970 * 1000.0),
            "message": message
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: env) else { return }
        ioQueue.async { [weak self] in
            self?.writeFrame(data)
        }
    }

    nonisolated private func connectionLoop() {
        while running {
            let sock = connectUnixSocket(path: socketPath)
            if sock < 0 {
                Task { @MainActor in self.connected = false }
                Thread.sleep(forTimeInterval: 1.5)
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
                    "version": "0.1.0"
                ])
            }

            // Read frames until EOF/error
            while running {
                guard let frameData = readFrame(fd: sock) else {
                    break
                }
                handleInboundFrame(frameData)
            }

            closeSocket()
            Task { @MainActor in self.connected = false }
            Thread.sleep(forTimeInterval: 0.8)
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
            case "assistant_message":
                let text = msg["text"] as? String ?? ""
                let mood = msg["mood"] as? String ?? "active_happy"
                let surfUrl = msg["surf_url"] as? String
                let trace = msg["tool_trace"] as? [String] ?? []
                if !text.isEmpty {
                    self.messages.append(ChatLogEntry(
                        isUser: false,
                        text: text,
                        mood: mood,
                        surfUrl: surfUrl,
                        toolTrace: trace,
                        timestamp: Date()
                    ))
                    if self.messages.count > 80 {
                        self.messages.removeFirst(self.messages.count - 80)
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
                }
            default:
                break
            }
        }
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
