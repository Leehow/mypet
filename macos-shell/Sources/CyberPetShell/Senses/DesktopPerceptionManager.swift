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
        let frontApp = NSWorkspace.shared.frontmostApplication
        let appName = frontApp?.localizedName ?? "Desktop"
        let bundleId = frontApp?.bundleIdentifier ?? ""
        let pid = frontApp?.processIdentifier ?? 0
        let anyInput = CGEventType(rawValue: ~0) ?? .mouseMoved
        let idleSecs = UInt64(max(0, CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: anyInput)))

        let axTrusted = AXIsProcessTrusted()
        let screenGranted = CGPreflightScreenCaptureAccess()
        let axInfo = readAccessibilityTree(pid: pid)
        let cgTitle = axInfo.title.isEmpty ? readFrontWindowTitleViaCG(pid: pid) : axInfo.title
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

        let visibleApps = collectVisibleNonSensitiveApps()
        let senseTier = (axTrusted && screenGranted)
            ? "L1(辅助功能+OCR)"
            : (axTrusted ? "L1(辅助功能)" : (screenGranted ? "L1(屏幕录制OCR)" : "L0(应用级)"))
        let appsMeta = visibleApps.isEmpty ? "" : "打开中: \(visibleApps.prefix(10).joined(separator: ", "))"
        let baseSnippet = axInfo.textSnippet.isEmpty
            ? "感知层级=\(senseTier) | \(appsMeta)"
            : "感知层级=\(senseTier) | \(axInfo.textSnippet) | \(appsMeta)"

        // L1 fallback: if AX tree is empty (canvas/video/custom renderer), run throttled local ANE Vision OCR
        let shouldRunL1Ocr = forceL1
            && axInfo.textSnippet.count < 16
            && Date().timeIntervalSince(lastL1ProbeTime) > 8.0
            && screenGranted

        if shouldRunL1Ocr {
            lastL1ProbeTime = Date()
            Task {
                if let ocrText = await runLocalVisionOcrOnFrontWindow(pid: pid), !ocrText.isEmpty {
                    await MainActor.run {
                        self.emitIfSubstantive(
                            appName: appName,
                            bundleId: bundleId,
                            title: title,
                            text: "感知层级=\(senseTier) | OCR: \(ocrText) | \(appsMeta)",
                            idleSecs: idleSecs
                        )
                    }
                    return
                }
                await MainActor.run {
                    self.emitIfSubstantive(
                        appName: appName,
                        bundleId: bundleId,
                        title: title,
                        text: baseSnippet,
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
        let sig = "\(bundleId)|\(title)|\(text.prefix(160))"
        // Push immediately when window/text changes, or every ~10s for idle telemetry
        if sig != lastDigestSignature || idleSecs % 10 == 0 {
            let diff = String(text.prefix(340))
            lastDigestSignature = sig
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

    /// Collects visible non-sensitive GUI apps running on the user's macOS desktop (works at L0 without AX permission!).
    private func collectVisibleNonSensitiveApps() -> [String] {
        var names: [String] = []
        for app in NSWorkspace.shared.runningApplications {
            guard app.activationPolicy == .regular else { continue }
            guard let name = app.localizedName, !name.isEmpty else { continue }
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

        // Shallow breadth-first extraction of readable AXValue/AXTitle text (max 30 nodes)
        var snippets: [String] = []
        var queue: [AXUIElement] = [win]
        var visited = 0
        while !queue.isEmpty && visited < 30 && snippets.joined(separator: " ").count < 400 {
            let cur = queue.removeFirst()
            visited += 1
            var valObj: CFTypeRef?
            if AXUIElementCopyAttributeValue(cur, kAXValueAttribute as CFString, &valObj) == .success,
               let s = valObj as? String, !s.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                snippets.append(String(s.prefix(120)))
            }
            var childrenObj: CFTypeRef?
            if AXUIElementCopyAttributeValue(cur, kAXChildrenAttribute as CFString, &childrenObj) == .success,
               let children = childrenObj as? [AXUIElement] {
                queue.append(contentsOf: children.prefix(8))
            }
        }
        return (title, snippets.joined(separator: " | "))
    }

    // MARK: - L1: Local Apple Neural Engine Vision OCR

    private func runLocalVisionOcrOnFrontWindow(pid: pid_t) async -> String? {
        guard let cgImage = await captureWindowImage(pid: pid) else { return nil }
        return await withCheckedContinuation { continuation in
            let request = VNRecognizeTextRequest { req, _ in
                let observations = req.results as? [VNRecognizedTextObservation] ?? []
                let lines = observations.compactMap { $0.topCandidates(1).first?.string }
                continuation.resume(returning: lines.prefix(20).joined(separator: " "))
            }
            request.recognitionLevel = .fast
            request.usesLanguageCorrection = false
            let handler = VNImageRequestHandler(cgImage: cgImage, options: [:])
            do {
                try handler.perform([request])
            } catch {
                continuation.resume(returning: nil)
            }
        }
    }

    // MARK: - L2: On-Demand ScreenCaptureKit Targeted Window Snapshot

    private func handleL2SnapshotRequest(requestId: String, targetApp: String?, reason: String) async {
        guard let client = client else { return }
        let frontApp = NSWorkspace.shared.frontmostApplication
        let bundleId = frontApp?.bundleIdentifier ?? ""
        let pid = frontApp?.processIdentifier ?? 0
        let axTitle = readAccessibilityTree(pid: pid).title

        if PrivacyFirewall.shouldRedact(bundleId: bundleId, windowTitle: axTitle) {
            client.sendWindowSnapshotReply(requestId: requestId, imageBase64: nil, redacted: true, error: "[隐私遮蔽]")
            return
        }

        guard let cgImage = await captureWindowImage(pid: pid) else {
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

    private func captureWindowImage(pid: pid_t) async -> CGImage? {
        guard CGPreflightScreenCaptureAccess() else { return nil }
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
            guard let targetWindow = content.windows.first(where: { $0.owningApplication?.processID == pid && $0.frame.width > 120 && $0.frame.height > 80 }) else {
                return nil
            }
            let filter = SCContentFilter(desktopIndependentWindow: targetWindow)
            let config = SCStreamConfiguration()
            config.width = Int(min(targetWindow.frame.width, 1280))
            config.height = Int(min(targetWindow.frame.height, 800))
            return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
        } catch {
            return nil
        }
    }
}
