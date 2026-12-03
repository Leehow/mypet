import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import ScreenCaptureKit
import Vision

/// Three-tier Desktop Visual Perception Funnel (Section 3.2):
/// - L0 (0 compute): NSWorkspace active app + window title + CGEventSource idle seconds (1Hz)
/// - L1 (0 cloud tokens): AXUIElement semantic tree -> Apple Neural Engine Vision.framework OCR + diff filter
/// - L2 (On-demand VLM): ScreenCaptureKit targeted window snapshot only when requested by kernel
@MainActor
final class DesktopPerceptionManager {
    private weak var client: StemUdsClient?
    private var timer: Timer?
    private var workspaceObserver: NSObjectProtocol?
    private var lastDigestSignature: String = ""
    private var lastL1ProbeTime: Date = .distantPast
    private var lastDigestSentTime: Date = .distantPast
    private var lastOcrSummary: String = ""
    private var ocrInFlight: Bool = false
    /// Last OCR result per window, keyed by a small grayscale fingerprint of the
    /// pixels it was read from. Re-reading an unchanged window with accurate Vision
    /// OCR was the shell's biggest CPU cost, so an unchanged window reuses its text.
    private var ocrCache: [String: CachedOcr] = [:]

    private struct CachedOcr {
        let thumb: [UInt8]
        let text: String
        let at: Date
    }

    /// Reuse cached text for at most this long even when the window looks unchanged.
    nonisolated private static let ocrReuseMaxAge: TimeInterval = 180
    /// Fingerprint size: fine enough that one changed line of text moves some pixels.
    nonisolated private static let thumbW = 160, thumbH = 100

    private struct VisibleWindowInfo {
        let windowID: CGWindowID
        let pid: pid_t
        let appName: String
        let bundleId: String
        let title: String
        let width: Int
        let height: Int
        var area: Int { width * height }
    }

    init(client: StemUdsClient) {
        self.client = client
        client.onWindowSnapshotRequested = { [weak self] reqId, targetApp, reason in
            Task { @MainActor in
                await self?.handleL2SnapshotRequest(requestId: reqId, targetApp: targetApp, reason: reason)
            }
        }
    }

    func start() {
        // L0: Subscribe to active application switches
        workspaceObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.sampleDesktop(forceL1: true)
            }
        }

        // L0 1Hz heartbeat & idle monitor
        timer = Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { [weak self] _ in
            Task { @MainActor in
                self?.sampleDesktop(forceL1: false)
            }
        }
    }

    func stop() {
        timer?.invalidate()
        timer = nil
        if let obs = workspaceObserver {
            NSWorkspace.shared.notificationCenter.removeObserver(obs)
            workspaceObserver = nil
        }
    }

    private func sampleDesktop(forceL1: Bool) {
        guard let client = client, client.connected else { return }
        // Upstream Privacy Hard-Gate: when host enabled Privacy Pause ("闭眼捂耳"),
        // perform ZERO window capture, ZERO OCR, and ZERO AX inspection!
        if PrivacyFirewall.isUpstreamPaused() {
            return
        }
        let anyInput = CGEventType(rawValue: ~0) ?? .mouseMoved
        let idleSecs = UInt64(max(0, CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: anyInput)))

        let axTrusted = AXIsProcessTrusted()
        let screenGranted = CGPreflightScreenCaptureAccess()

        // 1. Enumerate ALL visible on-screen non-DaFeiYu, non-sensitive normal windows in visual z-order!
        let visibleWindows = collectVisibleNonSensitiveWindows(axTrusted: axTrusted)

        // 2. Resolve primary workspace focus:
        //    If the user clicked DaFeiYu's own chat input / history window, keep looking at the
        //    topmost non-DaFeiYu window behind us so we NEVER lose sight of what they are working on!
        let rawFront = NSWorkspace.shared.frontmostApplication
        let rawFrontBid = rawFront?.bundleIdentifier ?? ""
        let rawFrontName = rawFront?.localizedName ?? "Desktop"
        let isSelfFront = (rawFrontBid == Bundle.main.bundleIdentifier)
            || rawFrontName == "大肥鱼"
            || rawFrontName == "CyberPetShell"

        let appName: String
        let bundleId: String
        let pid: pid_t
        let primaryWindowID: CGWindowID?
        if isSelfFront, let topOther = visibleWindows.first {
            appName = topOther.appName
            bundleId = topOther.bundleId
            pid = topOther.pid
            primaryWindowID = topOther.windowID
        } else {
            appName = rawFrontName
            bundleId = rawFrontBid
            pid = rawFront?.processIdentifier ?? 0
            primaryWindowID = visibleWindows.first(where: { $0.pid == pid })?.windowID
        }

        let axInfo = readAccessibilityTree(pid: pid)
        let cgTitle = axInfo.title.isEmpty
            ? (visibleWindows.first(where: { $0.pid == pid })?.title ?? readFrontWindowTitleViaCG(pid: pid))
            : axInfo.title
        let title = cgTitle

        // Source Privacy Firewall: redact immediately on Swift side
        if PrivacyFirewall.shouldRedact(bundleId: bundleId, windowTitle: title) {
            let sig = "REDACTED|\(bundleId)"
            if sig != lastDigestSignature || forceL1 {
                lastDigestSignature = sig
                client.sendDesktopDigest(
                    app: appName,
                    bundleId: bundleId,
                    title: "[隐私遮蔽]",
                    ocrDiff: "[隐私遮蔽]",
                    idleSecs: idleSecs,
                    privacyRedacted: true
                )
            }
            return
        }

        let senseTier = (axTrusted && screenGranted)
            ? "L1(辅助功能+OCR)"
            : (axTrusted ? "L1(辅助功能)" : (screenGranted ? "L1(屏幕录制OCR)" : "L0(应用级)"))

        // Format top visible on-screen windows (with real titles & screen sizes so side-by-side PPT/Browser/IDE are ALWAYS seen!)
        let visibleWinSummary: String = visibleWindows.prefix(6).enumerated().map { idx, w in
            let t = w.title.isEmpty ? "" : "《\(String(w.title.prefix(48)))》"
            return "[\(idx + 1)]\(w.appName)\(t)"
        }.joined(separator: "; ")

        let otherApps = collectVisibleNonSensitiveApps(excludingNames: Set(visibleWindows.prefix(6).map(\.appName)))
        let visibleMeta = visibleWinSummary.isEmpty ? "" : "同屏可见窗口: \(visibleWinSummary)"
        let otherAppsMeta = otherApps.isEmpty ? "" : "后台运行: \(otherApps.prefix(8).joined(separator: ", "))"

        // Pick a large side-by-side companion window (e.g. PowerPoint covering right half of screen while user chats on left!)
        let companionWindow: VisibleWindowInfo? = visibleWindows
            .filter { $0.pid != pid && $0.width >= 420 && $0.height >= 280 }
            .max(by: { $0.area < $1.area })

        var parts: [String] = ["感知层级=\(senseTier)"]
        if !visibleMeta.isEmpty { parts.append(visibleMeta) }
        if !axInfo.textSnippet.isEmpty { parts.append("前台文本: \(String(axInfo.textSnippet.prefix(320)))") }
        if !lastOcrSummary.isEmpty { parts.append(lastOcrSummary) }
        if !otherAppsMeta.isEmpty { parts.append(otherAppsMeta) }
        let baseSnippet = parts.joined(separator: " | ")

        // L1 Multi-Window Local Apple Neural Engine Vision OCR (zh-Hans + en-US):
        // Event-driven attention cadence: triggers on app/window switch OR every 24s while active
        // (cuts unnecessary background Neural Engine wakeups by >60% while keeping full fidelity!).
        let windowSignatureChanged = !lastDigestSignature.hasPrefix("\(bundleId)|\(title)|")
        let ocrIntervalElapsed = Date().timeIntervalSince(lastL1ProbeTime) > 24.0
        let shouldRunL1Ocr = screenGranted && !ocrInFlight && idleSecs < 45 && (forceL1 || windowSignatureChanged || ocrIntervalElapsed)

        if shouldRunL1Ocr {
            lastL1ProbeTime = Date()
            ocrInFlight = true
            let capPrimaryPid = pid
            let capPrimaryWid = primaryWindowID
            let capPrimaryApp = appName
            let capCompanion = companionWindow
            Task {
                var ocrSegments: [String] = []
                if axInfo.textSnippet.count < 80,
                   let frontOcr = await runLocalVisionOcrOnWindow(pid: capPrimaryPid, windowID: capPrimaryWid),
                   !frontOcr.isEmpty {
                    ocrSegments.append("前台[\(capPrimaryApp)]OCR: \(String(frontOcr.prefix(380)))")
                }
                if let comp = capCompanion,
                   let compOcr = await runLocalVisionOcrOnWindow(pid: comp.pid, windowID: comp.windowID),
                   !compOcr.isEmpty {
                    let titleTag = comp.title.isEmpty ? comp.appName : "\(comp.appName)《\(String(comp.title.prefix(36)))》"
                    ocrSegments.append("同屏大窗口[\(titleTag)]OCR: \(String(compOcr.prefix(480)))")
                }
                let combinedOcr = ocrSegments.joined(separator: " | ")
                await MainActor.run {
                    self.ocrInFlight = false
                    if !combinedOcr.isEmpty {
                        self.lastOcrSummary = combinedOcr
                    }
                    var enriched: [String] = ["感知层级=\(senseTier)"]
                    if !visibleMeta.isEmpty { enriched.append(visibleMeta) }
                    if !axInfo.textSnippet.isEmpty { enriched.append("前台文本: \(String(axInfo.textSnippet.prefix(320)))") }
                    if !self.lastOcrSummary.isEmpty { enriched.append(self.lastOcrSummary) }
                    if !otherAppsMeta.isEmpty { enriched.append(otherAppsMeta) }
                    self.emitIfSubstantive(
                        appName: appName,
                        bundleId: bundleId,
                        title: title,
                        text: enriched.joined(separator: " | "),
                        idleSecs: idleSecs
                    )
                }
            }
            return
        }

        emitIfSubstantive(
            appName: appName,
            bundleId: bundleId,
            title: title,
            text: baseSnippet,
            idleSecs: idleSecs
        )
    }

    private func emitIfSubstantive(appName: String, bundleId: String, title: String, text: String, idleSecs: UInt64) {
        let sig = "\(bundleId)|\(title)|\(text.prefix(400))"
        let now = Date()
        // Push immediately on window/OCR change, OR reliably every >= 8s (monotonic wall-clock)
        // so host Mac inactivity (`idleSecs`) always reaches `pet-endocrine` for autonomous idle sleep!
        if sig != lastDigestSignature || now.timeIntervalSince(lastDigestSentTime) >= 8.0 {
            let diff = String(text.prefix(1400))
            lastDigestSignature = sig
            lastDigestSentTime = now
            client?.sendDesktopDigest(
                app: appName,
                bundleId: bundleId,
                title: title,
                ocrDiff: diff,
                idleSecs: idleSecs,
                privacyRedacted: false
            )
        }
    }

    /// Collects visible on-screen normal windows (layer == 0, size >= 240x160) in visual front-to-back z-order,
    /// filtering out DaFeiYu herself and any PrivacyFirewall-blocked apps!
    private func collectVisibleNonSensitiveWindows(axTrusted: Bool) -> [VisibleWindowInfo] {
        guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] else {
            return []
        }
        var pidToBundle: [pid_t: String] = [:]
        var pidToLocalized: [pid_t: String] = [:]
        for app in NSWorkspace.shared.runningApplications {
            pidToBundle[app.processIdentifier] = app.bundleIdentifier ?? ""
            if let n = app.localizedName {
                pidToLocalized[app.processIdentifier] = n
            }
        }

        var perAppBest: [pid_t: VisibleWindowInfo] = [:]
        var zOrderPids: [pid_t] = []

        for info in list {
            let layer = (info[kCGWindowLayer as String] as? Int) ?? -1
            guard layer == 0 else { continue }
            guard let bounds = info[kCGWindowBounds as String] as? [String: Any],
                  let wNum = bounds["Width"] as? Double,
                  let hNum = bounds["Height"] as? Double,
                  wNum >= 240, hNum >= 160 else { continue }
            guard let ownerPid = info[kCGWindowOwnerPID as String] as? pid_t, ownerPid > 0 else { continue }
            let rawOwner = (info[kCGWindowOwnerName as String] as? String) ?? ""
            let appName = pidToLocalized[ownerPid] ?? rawOwner
            let bid = pidToBundle[ownerPid] ?? ""
            if appName.isEmpty
                || bid == Bundle.main.bundleIdentifier
                || appName == "大肥鱼"
                || appName == "CyberPetShell"
                || appName == "Window Server"
                || appName == "universalAccessAuthWarn" {
                continue
            }

            var winTitle = ((info[kCGWindowName as String] as? String) ?? "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            if winTitle.isEmpty && axTrusted {
                winTitle = readWindowTitleViaAX(pid: ownerPid)
            }
            if PrivacyFirewall.shouldRedact(bundleId: bid, windowTitle: winTitle.isEmpty ? appName : winTitle) {
                continue
            }
            let wid = (info[kCGWindowNumber as String] as? CGWindowID) ?? 0
            let candidate = VisibleWindowInfo(
                windowID: wid,
                pid: ownerPid,
                appName: appName,
                bundleId: bid,
                title: winTitle,
                width: Int(wNum),
                height: Int(hNum)
            )
            if let existing = perAppBest[ownerPid] {
                if candidate.area > existing.area {
                    perAppBest[ownerPid] = candidate
                }
            } else {
                perAppBest[ownerPid] = candidate
                zOrderPids.append(ownerPid)
            }
        }

        return zOrderPids.compactMap { perAppBest[$0] }
    }

    private func readWindowTitleViaAX(pid: pid_t) -> String {
        guard pid > 0, AXIsProcessTrusted() else { return "" }
        let appElem = AXUIElementCreateApplication(pid)
        var winObj: CFTypeRef?
        if AXUIElementCopyAttributeValue(appElem, kAXMainWindowAttribute as CFString, &winObj) != .success
            || winObj == nil {
            AXUIElementCopyAttributeValue(appElem, kAXFocusedWindowAttribute as CFString, &winObj)
        }
        guard let w = winObj else { return "" }
        var titleObj: CFTypeRef?
        AXUIElementCopyAttributeValue(w as! AXUIElement, kAXTitleAttribute as CFString, &titleObj)
        return ((titleObj as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// Collects non-sensitive background GUI apps running on the user's macOS desktop.
    private func collectVisibleNonSensitiveApps(excludingNames: Set<String> = []) -> [String] {
        var names: [String] = []
        for app in NSWorkspace.shared.runningApplications {
            guard app.activationPolicy == .regular else { continue }
            guard let name = app.localizedName, !name.isEmpty else { continue }
            if excludingNames.contains(name) { continue }
            let bid = app.bundleIdentifier ?? ""
            if bid == Bundle.main.bundleIdentifier || name == "大肥鱼" || name == "CyberPetShell" {
                continue
            }
            if PrivacyFirewall.shouldRedact(bundleId: bid, windowTitle: name) {
                continue
            }
            if !names.contains(name) {
                names.append(name)
            }
        }
        return names
    }

    /// Fallback window title probe via CoreGraphics window list when Accessibility is off but Screen Recording is on.
    private func readFrontWindowTitleViaCG(pid: pid_t) -> String {
        guard pid > 0,
              let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] else {
            return ""
        }
        for info in list {
            guard let ownerPid = info[kCGWindowOwnerPID as String] as? pid_t, ownerPid == pid else { continue }
            if let name = info[kCGWindowName as String] as? String, !name.trimmingCharacters(in: .whitespaces).isEmpty {
                return name
            }
        }
        return ""
    }

    // MARK: - L1: Accessibility Tree Reader

    private func readAccessibilityTree(pid: pid_t) -> (title: String, textSnippet: String) {
        guard pid > 0, AXIsProcessTrusted() else { return ("", "") }
        let appElem = AXUIElementCreateApplication(pid)
        var focusedWinObj: CFTypeRef?
        guard AXUIElementCopyAttributeValue(appElem, kAXFocusedWindowAttribute as CFString, &focusedWinObj) == .success,
              let winObj = focusedWinObj else {
            return ("", "")
        }
        let win = winObj as! AXUIElement
        var titleObj: CFTypeRef?
        AXUIElementCopyAttributeValue(win, kAXTitleAttribute as CFString, &titleObj)
        let title = (titleObj as? String) ?? ""

        // Shallow breadth-first extraction of readable AXValue/AXTitle text (max 45 nodes, 650 chars
        // so IDE file names & Terminal compiler errors reach L3 behavioral trajectory cleanly!)
        var snippets: [String] = []
        var queue: [AXUIElement] = [win]
        var visited = 0
        while !queue.isEmpty && visited < 45 && snippets.joined(separator: " ").count < 650 {
            let cur = queue.removeFirst()
            visited += 1
            var valObj: CFTypeRef?
            if AXUIElementCopyAttributeValue(cur, kAXValueAttribute as CFString, &valObj) == .success,
               let s = valObj as? String, !s.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                snippets.append(String(s.prefix(160)))
            }
            var childrenObj: CFTypeRef?
            if AXUIElementCopyAttributeValue(cur, kAXChildrenAttribute as CFString, &childrenObj) == .success,
               let children = childrenObj as? [AXUIElement] {
                queue.append(contentsOf: children.prefix(10))
            }
        }
        return (title, snippets.joined(separator: " | "))
    }

    // MARK: - L1: Local Apple Neural Engine Vision OCR (zh-Hans + en-US, off main thread!)

    private func runLocalVisionOcrOnWindow(pid: pid_t, windowID: CGWindowID?) async -> String? {
        guard let cgImage = await captureWindowImage(pid: pid, windowID: windowID) else { return nil }
        let key = "\(pid)-\(windowID ?? 0)"
        let (tw, th) = (Self.thumbW, Self.thumbH)
        let thumb = await Task.detached(priority: .utility) {
            Self.grayscaleThumbnail(cgImage, width: tw, height: th)
        }.value
        if let cached = ocrCache[key],
           Date().timeIntervalSince(cached.at) < Self.ocrReuseMaxAge,
           Self.looksUnchanged(cached.thumb, thumb) {
            return cached.text
        }
        let text: String? = await Task.detached(priority: .utility) {
            await withCheckedContinuation { continuation in
                let request = VNRecognizeTextRequest { req, _ in
                    let observations = req.results as? [VNRecognizedTextObservation] ?? []
                    let lines = observations.compactMap { $0.topCandidates(1).first?.string }
                        .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
                        .filter { $0.count >= 2 }
                    continuation.resume(returning: lines.prefix(28).joined(separator: " | "))
                }
                request.recognitionLevel = .accurate
                request.recognitionLanguages = ["zh-Hans", "en-US"]
                request.usesLanguageCorrection = true
                let handler = VNImageRequestHandler(cgImage: cgImage, options: [:])
                do {
                    try handler.perform([request])
                } catch {
                    continuation.resume(returning: nil)
                }
            }
        }.value
        if let text {
            if ocrCache.count > 24 { ocrCache.removeAll() }
            ocrCache[key] = CachedOcr(thumb: thumb, text: text, at: Date())
        }
        return text
    }

    nonisolated private static func grayscaleThumbnail(_ image: CGImage, width: Int, height: Int) -> [UInt8] {
        var pixels = [UInt8](repeating: 0, count: width * height)
        pixels.withUnsafeMutableBytes { buf in
            if let base = buf.baseAddress,
               let ctx = CGContext(
                   data: base, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width,
                   space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue
               ) {
                ctx.interpolationQuality = .medium
                ctx.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            }
        }
        return pixels
    }

    /// True when fewer than ~0.3% of fingerprint pixels moved noticeably, i.e. the
    /// window shows the same text (a blinking caret or clock tick stays under it).
    nonisolated private static func looksUnchanged(_ prev: [UInt8], _ next: [UInt8]) -> Bool {
        guard prev.count == next.count, !next.isEmpty else { return false }
        var moved = 0
        for i in 0..<next.count where abs(Int(next[i]) - Int(prev[i])) > 16 { moved += 1 }
        return Double(moved) / Double(next.count) < 0.003
    }

    // MARK: - L2: On-Demand ScreenCaptureKit Targeted Window Snapshot

    private func handleL2SnapshotRequest(requestId: String, targetApp: String?, reason: String) async {
        guard let client = client else { return }
        let visible = collectVisibleNonSensitiveWindows(axTrusted: AXIsProcessTrusted())
        let chosen: VisibleWindowInfo?
        if let q = targetApp?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(), !q.isEmpty {
            chosen = visible.first(where: {
                $0.appName.lowercased().contains(q)
                    || $0.title.lowercased().contains(q)
                    || (q.contains("ppt") && $0.appName.lowercased().contains("powerpoint"))
            }) ?? visible.first
        } else {
            chosen = visible.first
        }

        let pid: pid_t
        let bundleId: String
        let winTitle: String
        let wid: CGWindowID?
        if let c = chosen {
            pid = c.pid
            bundleId = c.bundleId
            winTitle = c.title
            wid = c.windowID
        } else {
            let frontApp = NSWorkspace.shared.frontmostApplication
            pid = frontApp?.processIdentifier ?? 0
            bundleId = frontApp?.bundleIdentifier ?? ""
            winTitle = readAccessibilityTree(pid: pid).title
            wid = nil
        }

        if PrivacyFirewall.shouldRedact(bundleId: bundleId, windowTitle: winTitle) {
            client.sendWindowSnapshotReply(requestId: requestId, imageBase64: nil, redacted: true, error: "[隐私遮蔽]")
            return
        }

        guard let cgImage = await captureWindowImage(pid: pid, windowID: wid) else {
            client.sendWindowSnapshotReply(
                requestId: requestId,
                imageBase64: nil,
                redacted: false,
                error: "ScreenCaptureKit permission unavailable or window not found"
            )
            return
        }

        let rep = NSBitmapImageRep(cgImage: cgImage)
        guard let png = rep.representation(using: .png, properties: [:]) else {
            client.sendWindowSnapshotReply(requestId: requestId, imageBase64: nil, redacted: false, error: "PNG encode failed")
            return
        }
        client.sendWindowSnapshotReply(
            requestId: requestId,
            imageBase64: png.base64EncodedString(),
            redacted: false,
            error: nil
        )
    }

    private func captureWindowImage(pid: pid_t, windowID: CGWindowID?) async -> CGImage? {
        guard CGPreflightScreenCaptureAccess() else { return nil }
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
            let targetWindow: SCWindow?
            if let wid = windowID, wid != 0,
               let exact = content.windows.first(where: { $0.windowID == wid && $0.frame.width > 120 && $0.frame.height > 80 }) {
                targetWindow = exact
            } else {
                targetWindow = content.windows
                    .filter { $0.owningApplication?.processID == pid && $0.frame.width > 120 && $0.frame.height > 80 }
                    .max(by: { ($0.frame.width * $0.frame.height) < ($1.frame.width * $1.frame.height) })
            }
            guard let win = targetWindow else { return nil }
            let filter = SCContentFilter(desktopIndependentWindow: win)
            let config = SCStreamConfiguration()
            // Keep the window's aspect ratio and cap the long side at 1280 px:
            // enough for Vision to read UI text, fewer pixels to recognize.
            let scale = min(1.0, 1280.0 / max(1.0, max(win.frame.width, win.frame.height)))
            config.width = max(1, Int(win.frame.width * scale))
            config.height = max(1, Int(win.frame.height * scale))
            return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
        } catch {
            return nil
        }
    }
}
