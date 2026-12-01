import AppKit
import Combine
import CoreGraphics
import Foundation
import ScreenCaptureKit

/// "没事瞄一眼屏幕": periodic, low-cost screenshots of the host's whole display so DaFeiYu's situation
/// cognition is grounded in what is actually on screen, not only in window titles.
///
/// Cost & privacy rules:
/// - Every `screenGlanceInterval` seconds (Settings; 0 = off). Nothing at all while privacy-paused,
///   without Screen Recording permission, while the host is away (idle >= 2 min), or while watch-together
///   is running (it has its own eyes).
/// - Skips the tick entirely when the focused window is sensitive (password managers, banking/checkout,
///   private browsing, secure text fields, user-blocked apps) — see `PrivacyFirewall`.
/// - DaFeiYu's own windows and every sensitive app's windows are cut out of the capture.
/// - Change detection on a 64x36 grayscale thumbnail: an unchanged screen is not saved or sent
///   (except a heartbeat every 10 min). Only 4 rolling JPEGs live in `~/.pet/live/screen-glance/`,
///   wiped on privacy pause and on quit. The kernel decides when to actually look at one (every few minutes).
@MainActor
final class ScreenGlanceManager {
    private weak var client: StemUdsClient?
    private let config: ConfigManager
    private let dir: URL
    private var timer: Timer?
    private var interval: Double = 0
    private var inFlight = false
    private var prevThumb: [UInt8]?
    private var lastEmit: TimeInterval = 0
    private var rolling: [URL] = []
    private var seq = 0
    private var cancellables = Set<AnyCancellable>()

    private static let heartbeatSecs: TimeInterval = 600
    private static let minChange: Double = 0.03
    private static let keepFiles = 4

    init(client: StemUdsClient, config: ConfigManager, petHome: URL) {
        self.client = client
        self.config = config
        self.dir = petHome.appendingPathComponent("live/screen-glance", isDirectory: true)
        wipe()

        config.$screenGlanceInterval
            .removeDuplicates()
            .receive(on: RunLoop.main)
            .sink { [weak self] secs in self?.reschedule(secs) }
            .store(in: &cancellables)
        client.$situationState
            .map(\.isPrivacyPaused)
            .removeDuplicates()
            .receive(on: RunLoop.main)
            .sink { [weak self] paused in
                if paused { self?.wipe() }
            }
            .store(in: &cancellables)
    }

    func stop() {
        timer?.invalidate()
        timer = nil
        wipe()
    }

    private func reschedule(_ secs: Double) {
        interval = secs
        timer?.invalidate()
        timer = nil
        guard secs > 0 else {
            wipe()
            return
        }
        timer = Timer.scheduledTimer(withTimeInterval: max(15, secs), repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in await self?.tick() }
        }
        // First look shortly after launch / after turning it on.
        DispatchQueue.main.asyncAfter(deadline: .now() + 8) { [weak self] in
            Task { @MainActor [weak self] in await self?.tick() }
        }
    }

    private func wipe() {
        prevThumb = nil
        rolling.removeAll()
        if let items = try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil) {
            for u in items where u.pathExtension.lowercased() == "jpg" {
                try? FileManager.default.removeItem(at: u)
            }
        }
    }

    private func tick() async {
        guard interval > 0, !inFlight, let client = client, client.connected else { return }
        guard !PrivacyFirewall.isUpstreamPaused(), !client.situationState.isPrivacyPaused else { return }
        guard client.mediaCompanion.mode != "video" else { return }
        guard CGPreflightScreenCaptureAccess() else { return }
        let anyInput = CGEventType(rawValue: ~0) ?? .mouseMoved
        let idleSecs = UInt64(max(0, CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: anyInput)))
        guard idleSecs < 120 else { return }

        let focus = Self.focusedWindow()
        // A sensitive window in focus (or a password field) -> don't look at all this time.
        if PrivacyFirewall.shouldRedact(bundleId: focus.bundleId, windowTitle: focus.title.isEmpty ? focus.app : focus.title) {
            return
        }

        inFlight = true
        defer { inFlight = false }
        guard let image = await Self.captureDisplay(around: focus.pid) else { return }

        let thumb = Self.grayscaleThumbnail(image)
        let change = Self.diff(prevThumb, thumb)
        let now = Date().timeIntervalSinceReferenceDate
        if change < Self.minChange && now - lastEmit < Self.heartbeatSecs {
            return
        }
        prevThumb = thumb

        guard let jpeg = Self.encodeJpeg(image) else { return }
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        seq += 1
        let url = dir.appendingPathComponent("glance_\(Int(Date().timeIntervalSince1970))_\(seq).jpg")
        do {
            try jpeg.write(to: url, options: .atomic)
        } catch {
            return
        }
        rolling.append(url)
        while rolling.count > Self.keepFiles {
            try? FileManager.default.removeItem(at: rolling.removeFirst())
        }
        lastEmit = now
        client.sendScreenGlance(
            framePath: url.path,
            sourceApp: focus.app,
            windowTitle: focus.title,
            changeScore: change,
            idleSecs: idleSecs
        )
    }

    // MARK: - Focus

    private struct Focus {
        var pid: pid_t = 0
        var app: String = ""
        var bundleId: String = ""
        var title: String = ""
    }

    /// Front-most app's top window; when DaFeiYu herself is in front, the topmost window behind her.
    private static func focusedWindow() -> Focus {
        let selfPid = ProcessInfo.processInfo.processIdentifier
        let front = NSWorkspace.shared.frontmostApplication
        let frontPid = (front?.processIdentifier == selfPid) ? nil : front?.processIdentifier
        guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] else {
            return Focus()
        }
        for info in list {
            guard (info[kCGWindowLayer as String] as? Int) == 0,
                  let pid = info[kCGWindowOwnerPID as String] as? pid_t, pid != selfPid else { continue }
            if let fp = frontPid, pid != fp { continue }
            if let b = info[kCGWindowBounds as String] as? [String: Any],
               let w = b["Width"] as? Double, let h = b["Height"] as? Double, w < 200 || h < 120 { continue }
            let app = NSRunningApplication(processIdentifier: pid)
            return Focus(
                pid: pid,
                app: app?.localizedName ?? (info[kCGWindowOwnerName as String] as? String ?? ""),
                bundleId: app?.bundleIdentifier ?? "",
                title: ((info[kCGWindowName as String] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            )
        }
        if let f = front, f.processIdentifier != selfPid {
            return Focus(pid: f.processIdentifier, app: f.localizedName ?? "", bundleId: f.bundleIdentifier ?? "")
        }
        return Focus()
    }

    // MARK: - Capture

    /// The display holding the focused window, with DaFeiYu's own windows and any sensitive window cut out.
    nonisolated private static func captureDisplay(around pid: pid_t) async -> CGImage? {
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
            let selfPid = ProcessInfo.processInfo.processIdentifier
            let anchor = content.windows
                .filter { $0.owningApplication?.processID == pid && $0.frame.width > 200 && $0.frame.height > 120 }
                .max(by: { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height })
            let display = anchor.flatMap { w in
                content.displays.first(where: { $0.frame.contains(CGPoint(x: w.frame.midX, y: w.frame.midY)) })
            } ?? content.displays.first(where: { $0.displayID == CGMainDisplayID() }) ?? content.displays.first
            guard let display else { return nil }

            let excluded = content.windows.filter { w in
                guard let owner = w.owningApplication else { return false }
                if owner.processID == selfPid { return true }
                return PrivacyFirewall.isSensitive(
                    bundleId: owner.bundleIdentifier,
                    appName: owner.applicationName,
                    windowTitle: w.title ?? ""
                )
            }
            let filter = SCContentFilter(display: display, excludingWindows: excluded)
            let cfg = SCStreamConfiguration()
            let scale = min(1.0, 1440.0 / Double(max(1, display.width)))
            cfg.width = max(320, Int(Double(display.width) * scale))
            cfg.height = max(180, Int(Double(display.height) * scale))
            cfg.showsCursor = false
            return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: cfg)
        } catch {
            return nil
        }
    }

    nonisolated private static func encodeJpeg(_ image: CGImage) -> Data? {
        NSBitmapImageRep(cgImage: image).representation(using: .jpeg, properties: [.compressionFactor: 0.6])
    }

    // MARK: - Change detection

    nonisolated private static func grayscaleThumbnail(_ image: CGImage, width: Int = 64, height: Int = 36) -> [UInt8] {
        var pixels = [UInt8](repeating: 0, count: width * height)
        pixels.withUnsafeMutableBytes { buf in
            if let base = buf.baseAddress,
               let ctx = CGContext(
                   data: base, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width,
                   space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue
               ) {
                ctx.interpolationQuality = .low
                ctx.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            }
        }
        return pixels
    }

    nonisolated private static func diff(_ prev: [UInt8]?, _ next: [UInt8]) -> Double {
        guard let prev, prev.count == next.count, !next.isEmpty else { return 1.0 }
        var sum = 0
        for i in 0..<next.count { sum += abs(Int(next[i]) - Int(prev[i])) }
        return min(1.0, Double(sum) / (Double(next.count) * 255.0) * 2.4)
    }
}
