import AppKit
import Combine
import CoreGraphics
import Foundation
import ScreenCaptureKit
import Speech
import Vision

/// On-Demand Video & Lyrics Co-Presence Engine ("一起看视频 / 歌词听写"):
/// - STRICTLY dormant (0% CPU, 0 screenshots, 0 whisper invocations) whenever `mediaCompanion.mode == "off"`
///   or `PrivacyFirewall.isUpstreamPaused()`!
/// - In `"video"` mode:
///   1) Captures the active video player or browser window every ~4s via macOS `ScreenCaptureKit` (respecting `PrivacyFirewall`),
///   2) Computes a fast local 32x18 grayscale pixel diff (`sceneChangeScore`) and writes a rolling PNG (max 3 files)
///      to `~/.pet/live/watch-frames/` ONLY on meaningful scene changes (or every 16s),
///   3) Periodically exports a 10s 16kHz WAV from `SystemAudioListener` and runs local zero-token `mlx_whisper`
///      to extract spoken dialogue/subtitles!
/// - In `"music"` mode:
///   - ZERO screenshots! Optionally runs local `mlx_whisper` every ~18s while vocal mid-band energy is active to catch chorus lyrics.
/// - Immediately stops & physically wipes `~/.pet/live/watch-frames/` the moment mode returns to `"off"` or privacy pauses.
@MainActor
final class WatchTogetherManager {
    private weak var client: StemUdsClient?
    private weak var audioListener: SystemAudioListener?
    private let framesDir: URL
    private var cancellables = Set<AnyCancellable>()
    private var frameTimer: Timer?
    private var whisperTimer: Timer?
    private var activeMode: String = "off"
    private var targetAppHint: String?
    private var frameInFlight = false
    private var whisperInFlight = false
    private var prevThumb: [UInt8]?
    private var lastFrameEmitTime: TimeInterval = 0
    private var rollingFiles: [URL] = []
    private var lastEnergySample: Double = 0.0
    private var lastSubtitleText: String = ""
    private var lastCapturedTitle: String?
    /// Small thumbnails of every captured frame over the last few minutes, for the storyboard grids.
    private var storyboardThumbs: [(t: TimeInterval, img: CGImage)] = []

    init(client: StemUdsClient, audioListener: SystemAudioListener, petHome: URL) {
        self.client = client
        self.audioListener = audioListener
        self.framesDir = petHome.appendingPathComponent("live/watch-frames", isDirectory: true)
        wipeFramesOnDisk()

        Publishers.CombineLatest(client.$mediaCompanion, client.$situationState)
            .receive(on: RunLoop.main)
            .sink { [weak self] media, situation in
                self?.reconcileState(media: media, privacyPaused: situation.isPrivacyPaused)
            }
            .store(in: &cancellables)
    }

    func stop() {
        frameTimer?.invalidate()
        frameTimer = nil
        whisperTimer?.invalidate()
        whisperTimer = nil
        activeMode = "off"
        prevThumb = nil
        wipeFramesOnDisk()
    }

    private func reconcileState(media: MediaCompanionState, privacyPaused: Bool) {
        let nextMode = (privacyPaused || PrivacyFirewall.isUpstreamPaused()) ? "off" : media.mode
        targetAppHint = media.targetApp

        if nextMode == activeMode {
            return
        }
        activeMode = nextMode
        frameTimer?.invalidate()
        frameTimer = nil
        whisperTimer?.invalidate()
        whisperTimer = nil
        prevThumb = nil

        if nextMode == "off" {
            wipeFramesOnDisk()
            return
        }

        if nextMode == "video" {
            try? FileManager.default.createDirectory(at: framesDir, withIntermediateDirectories: true)
            // Capture an initial keyframe immediately so first reply already sees the video!
            Task { [weak self] in
                await self?.captureVideoKeyframeTick(forceEmit: true)
            }
            frameTimer = Timer.scheduledTimer(withTimeInterval: 4.0, repeats: true) { [weak self] _ in
                Task { @MainActor [weak self] in
                    await self?.captureVideoKeyframeTick(forceEmit: false)
                }
            }
            Self.requestSpeechAuthorizationIfNeeded()
            // Back-to-back 10s clips (the PCM ring holds 12s) so speech is transcribed continuously.
            whisperTimer = Timer.scheduledTimer(withTimeInterval: 10.0, repeats: true) { [weak self] _ in
                Task { @MainActor [weak self] in
                    await self?.runLocalWhisperTick(isMusicLyrics: false)
                }
            }
        } else if nextMode == "music" {
            wipeFramesOnDisk()
            Self.requestSpeechAuthorizationIfNeeded()
            whisperTimer = Timer.scheduledTimer(withTimeInterval: 18.0, repeats: true) { [weak self] _ in
                Task { @MainActor [weak self] in
                    await self?.runLocalWhisperTick(isMusicLyrics: true)
                }
            }
        }
    }

    private func wipeFramesOnDisk() {
        storyboardThumbs.removeAll()
        lastCapturedTitle = nil
        for u in rollingFiles {
            try? FileManager.default.removeItem(at: u)
        }
        rollingFiles.removeAll()
        if let items = try? FileManager.default.contentsOfDirectory(at: framesDir, includingPropertiesForKeys: nil) {
            for u in items where u.pathExtension.lowercased() == "png" || u.pathExtension.lowercased() == "jpg" {
                try? FileManager.default.removeItem(at: u)
            }
        }
    }

    private func captureVideoKeyframeTick(forceEmit: Bool) async {
        guard activeMode == "video", !frameInFlight, !PrivacyFirewall.isUpstreamPaused() else { return }
        guard CGPreflightScreenCaptureAccess() else { return }
        frameInFlight = true
        defer { frameInFlight = false }

        let targetHint = targetAppHint
        let audioHint = audioListener?.currentSourceApp
        guard let captured = await Self.captureBestVideoWindow(targetHint: targetHint, audioSourceHint: audioHint) else {
            return
        }
        let now = Date().timeIntervalSinceReferenceDate
        // Host switched to a different video: start the storyboard and scene diff over,
        // and emit the first frame of the new video right away.
        var switchedVideo = false
        if let prev = lastCapturedTitle, prev != captured.title {
            storyboardThumbs.removeAll()
            prevThumb = nil
            lastSubtitleText = ""
            switchedVideo = true
        }
        lastCapturedTitle = captured.title
        let beat = audioListener?.sampleLiveBeat(now: now) ?? LiveAudioBeatSample()
        let audioSpike = max(0.0, beat.energy - lastEnergySample) * 2.2
        lastEnergySample = lastEnergySample * 0.65 + beat.energy * 0.35

        // Burned-in subtitles carry what the video is actually ABOUT (most Bilibili/YouTube videos have them).
        // OCR only the bottom band so danmaku and on-screen clutter don't drown the narration.
        let frameImage = captured.image
        let subtitle = await Task.detached(priority: .utility) {
            Self.ocrSubtitleBand(of: frameImage)
        }.value
        if let sub = subtitle, sub != lastSubtitleText, activeMode == "video" {
            lastSubtitleText = sub
            client?.sendVideoFrameDigest(
                sourceApp: captured.appName,
                windowTitle: captured.title,
                framePath: nil,
                transcriptChunk: "字幕：\(sub)",
                sceneChangeScore: 0.0,
                audioSpike: 0.0,
                isMusicLyrics: false
            )
        }

        if let small = Self.fitThumbnail(captured.image, width: Self.tileW, height: Self.tileH) {
            storyboardThumbs.append((now, small))
            storyboardThumbs.removeAll { now - $0.t > Self.storyboardSpan }
        }

        let thumb = Self.grayscaleThumbnail(from: captured.image, width: 32, height: 18)
        let sceneChange = Self.computeFrameDiff(prev: prevThumb, next: thumb)
        let shouldEmit = forceEmit || switchedVideo || prevThumb == nil || sceneChange >= 0.14 || (now - lastFrameEmitTime >= 16.0)
        guard shouldEmit else { return }

        prevThumb = thumb
        lastFrameEmitTime = now

        guard let pngData = Self.encodeCompactPng(image: captured.image) else { return }
        let fileUrl = framesDir.appendingPathComponent("watch_\(Int(Date().timeIntervalSince1970 * 1000)).png")
        do {
            try FileManager.default.createDirectory(at: framesDir, withIntermediateDirectories: true)
            try pngData.write(to: fileUrl, options: .atomic)
            writeStoryboards(now: now)
            rollingFiles.append(fileUrl)
            while rollingFiles.count > 3 {
                let oldest = rollingFiles.removeFirst()
                try? FileManager.default.removeItem(at: oldest)
            }
            client?.sendVideoFrameDigest(
                sourceApp: captured.appName,
                windowTitle: captured.title,
                framePath: fileUrl.path,
                transcriptChunk: "",
                sceneChangeScore: sceneChange,
                audioSpike: min(1.0, audioSpike),
                isMusicLyrics: false
            )
        } catch {
            // Silently ignore transient write errors
        }
    }

    private func runLocalWhisperTick(isMusicLyrics: Bool) async {
        guard (activeMode == "video" || activeMode == "music"),
              !whisperInFlight,
              !PrivacyFirewall.isUpstreamPaused(),
              let audio = audioListener else { return }

        let now = Date().timeIntervalSinceReferenceDate
        let beat = audio.sampleLiveBeat(now: now)
        guard beat.isPlaying && beat.energy >= 0.03 else { return }
        if isMusicLyrics && beat.mid < 0.16 {
            return
        }
        let whisperBin = Self.findLocalMlxWhisper()
        let speechReady = Self.appleSpeechReady()
        guard whisperBin != nil || speechReady else { return }
        guard let wavData = audio.exportRecentWavData(seconds: 10.0) else { return }

        whisperInFlight = true
        let srcApp = audio.currentSourceApp.isEmpty ? (targetAppHint ?? "系统音频") : audio.currentSourceApp
        let winTitle = audio.currentTrackTitle.isEmpty ? (client?.mediaCompanion.title ?? "") : audio.currentTrackTitle
        let spike = min(1.0, max(0.0, beat.energy - lastEnergySample) * 2.0)

        Task.detached(priority: .utility) { [weak self] in
            // Prefer Apple's on-device recognizer (no install needed, good Mandarin);
            // fall back to a locally installed mlx_whisper.
            let apple: String? = speechReady ? await Self.transcribeWithAppleSpeech(wavData: wavData) : nil
            let text: String?
            if let a = apple, !a.isEmpty {
                text = a
            } else if let bin = whisperBin {
                text = Self.transcribeWavWithMlxWhisper(binaryPath: bin, wavData: wavData)
            } else {
                text = nil
            }
            await MainActor.run { [weak self] in
                guard let self = self else { return }
                self.whisperInFlight = false
                guard self.activeMode != "off", !PrivacyFirewall.isUpstreamPaused() else { return }
                guard let clean = text, !clean.isEmpty else { return }
                self.client?.sendVideoFrameDigest(
                    sourceApp: srcApp,
                    windowTitle: winTitle,
                    framePath: nil,
                    transcriptChunk: clean,
                    sceneChangeScore: 0.0,
                    audioSpike: spike,
                    isMusicLyrics: isMusicLyrics
                )
            }
        }
    }

    // MARK: - Targeted ScreenCaptureKit Video Window Capture

    private struct CapturedWindow {
        let appName: String
        let title: String
        let image: CGImage
    }

    nonisolated private static func captureBestVideoWindow(targetHint: String?, audioSourceHint: String?) async -> CapturedWindow? {
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
            let myPid = ProcessInfo.processInfo.processIdentifier
            let hintLower = (targetHint ?? "").lowercased()
            let audioHintLower = (audioSourceHint ?? "").lowercased()
            let zOrder = frontToBackWindowOrder()

            let candidates = content.windows.filter { win in
                guard let app = win.owningApplication else { return false }
                if app.processID == myPid { return false }
                if win.windowLayer != 0 || win.frame.width < 320 || win.frame.height < 200 { return false }
                let bid = app.bundleIdentifier
                let title = win.title ?? ""
                if PrivacyFirewall.shouldRedact(bundleId: bid, windowTitle: title.isEmpty ? app.applicationName : title) {
                    return false
                }
                return true
            }

            // Rank candidates front-to-back (CGWindowList order). Windows that macOS doesn't list
            // (shouldn't happen for on-screen ones) go to the back.
            let ranked = candidates.sorted { a, b in
                (zOrder[a.windowID] ?? Int.max) < (zOrder[b.windowID] ?? Int.max)
            }
            // How many candidate windows each app owns — lets us tell a dedicated player window
            // apart from the same app's home/recommendation window sitting behind it.
            var windowsPerApp: [pid_t: Int] = [:]
            for w in ranked {
                if let pid = w.owningApplication?.processID { windowsPerApp[pid, default: 0] += 1 }
            }

            var best: (win: SCWindow, score: Double)?
            for (rank, win) in ranked.enumerated() {
                let siblings = windowsPerApp[win.owningApplication?.processID ?? 0] ?? 1
                let s = scoreVideoWindow(
                    win,
                    zRank: rank,
                    siblingCount: siblings,
                    hintLower: hintLower,
                    audioHintLower: audioHintLower
                )
                if best == nil || s > best!.score { best = (win, s) }
            }
            guard let win = best?.win, let app = win.owningApplication else { return nil }

            let filter = SCContentFilter(desktopIndependentWindow: win)
            let config = SCStreamConfiguration()
            let aspect = win.frame.width / max(1.0, win.frame.height)
            let targetW = min(win.frame.width, 960.0)
            let targetH = max(240.0, min(win.frame.height, targetW / max(0.5, aspect)))
            config.width = Int(targetW)
            config.height = Int(targetH)
            let img = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
            return CapturedWindow(
                appName: app.applicationName,
                title: win.title ?? app.applicationName,
                image: img
            )
        } catch {
            return nil
        }
    }

    /// windowID -> index in macOS's front-to-back on-screen window list (0 = frontmost).
    nonisolated private static func frontToBackWindowOrder() -> [CGWindowID: Int] {
        guard let info = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
                as? [[String: Any]] else { return [:] }
        var order: [CGWindowID: Int] = [:]
        for (i, entry) in info.enumerated() {
            if let num = entry[kCGWindowNumber as String] as? NSNumber {
                order[CGWindowID(num.uint32Value)] = i
            }
        }
        return order
    }

    /// Tokens matched against app name, bundle id and window title (lowercased).
    nonisolated private static let videoAppTokens = [
        "iina", "vlc", "quicktime", "mpv", "infuse", "movist", "elmedia", "potplayer",
        "bilibili", "哔哩", "youtube", "netflix", "tencent.video", "qqlive", "腾讯视频",
        "iqiyi", "爱奇艺", "youku", "优酷", "mgtv", "芒果", "douyin", "抖音", "twitch",
        "safari", "chrome", "arc", "firefox", "edge"
    ]

    /// Titles that mean "this is the app's home / recommendation feed", not a playing video.
    nonisolated private static let homeWindowTitles: Set<String> = [
        "", "哔哩哔哩", "bilibili", "哔哩哔哩 (゜-゜)つロ 干杯~-bilibili", "首页", "推荐",
        "youtube", "腾讯视频", "爱奇艺", "优酷", "芒果tv", "抖音"
    ]

    nonisolated private static func scoreVideoWindow(
        _ win: SCWindow,
        zRank: Int,
        siblingCount: Int,
        hintLower: String,
        audioHintLower: String
    ) -> Double {
        let appName = (win.owningApplication?.applicationName ?? "").lowercased()
        let bundleId = (win.owningApplication?.bundleIdentifier ?? "").lowercased()
        let title = (win.title ?? "").lowercased().trimmingCharacters(in: .whitespaces)
        // Size matters a little (bigger player > tiny thumbnail), but must never outweigh stacking order:
        // the Bilibili client's home window is often bigger than the player window in front of it.
        var score = min(3.0, Double(win.frame.width * win.frame.height) / 1_000_000.0)

        // Front-most wins: what the host is actually looking at.
        score += 8.0 / Double(1 + zRank)

        if !hintLower.isEmpty && (appName.contains(hintLower) || bundleId.contains(hintLower)
                                  || title.contains(hintLower) || (!appName.isEmpty && hintLower.contains(appName))) {
            score += 4.0
        }
        if !audioHintLower.isEmpty && (appName.contains(audioHintLower) || bundleId.contains(audioHintLower)
                                       || (!appName.isEmpty && audioHintLower.contains(appName))) {
            score += 4.0
        }
        let haystacks = [appName, bundleId, title]
        if videoAppTokens.contains(where: { tok in haystacks.contains(where: { $0.contains(tok) }) }) {
            score += 5.0
        }
        if title.contains("bilibili") || title.contains("youtube") || title.contains("哔哩") {
            score += 2.0
        }

        // Same app has several windows (e.g. Bilibili client: home feed + separate player window).
        // The home/feed window is the wrong one; the window titled with the video is the right one.
        let looksLikeHome = homeWindowTitles.contains(title) || title == appName
        if siblingCount > 1 {
            score += looksLikeHome ? -6.0 : 3.0
        } else if looksLikeHome {
            score -= 1.0
        }
        return score
    }

    // MARK: - Storyboard grids ("分镜宫格图")

    /// Each grid is 3x3 tiles; two grids => up to 18 frames over the last `storyboardSpan` seconds.
    nonisolated private static let tileW = 426
    nonisolated private static let tileH = 240
    nonisolated private static let gridCols = 3
    nonisolated private static let framesPerGrid = 9
    nonisolated private static let gridCount = 2
    nonisolated private static let storyboardSpan: TimeInterval = 180

    private func writeStoryboards(now: TimeInterval) {
        let names = (1...Self.gridCount).map { framesDir.appendingPathComponent("storyboard_\($0).jpg") }
        let maxFrames = Self.framesPerGrid * Self.gridCount
        let thumbs = storyboardThumbs
        guard thumbs.count >= 4 else {
            names.forEach { try? FileManager.default.removeItem(at: $0) }
            return
        }
        // Evenly spaced picks across the window, always including the oldest and newest.
        var picks: [(t: TimeInterval, img: CGImage)] = []
        if thumbs.count <= maxFrames {
            picks = thumbs
        } else {
            for i in 0..<maxFrames {
                let idx = Int((Double(i) * Double(thumbs.count - 1) / Double(maxFrames - 1)).rounded())
                picks.append(thumbs[idx])
            }
        }
        // Split into chunks of up to 9, oldest grid first; the last grid is always full when possible.
        var grids: [[(t: TimeInterval, img: CGImage)]] = []
        var rest = picks
        while !rest.isEmpty {
            let take = min(Self.framesPerGrid, rest.count)
            grids.insert(Array(rest.suffix(take)), at: 0)
            rest.removeLast(take)
        }
        grids = Array(grids.suffix(Self.gridCount))
        for (i, url) in names.enumerated() {
            if i < grids.count, let data = Self.renderGrid(grids[i], now: now) {
                try? data.write(to: url, options: .atomic)
            } else {
                try? FileManager.default.removeItem(at: url)
            }
        }
    }

    nonisolated private static func fitThumbnail(_ image: CGImage, width: Int, height: Int) -> CGImage? {
        guard let ctx = CGContext(
            data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue
        ) else { return nil }
        ctx.setFillColor(CGColor(gray: 0, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let scale = min(Double(width) / Double(image.width), Double(height) / Double(image.height))
        let w = Double(image.width) * scale, h = Double(image.height) * scale
        ctx.interpolationQuality = .medium
        ctx.draw(image, in: CGRect(x: (Double(width) - w) / 2, y: (Double(height) - h) / 2, width: w, height: h))
        return ctx.makeImage()
    }

    nonisolated private static func renderGrid(_ frames: [(t: TimeInterval, img: CGImage)], now: TimeInterval) -> Data? {
        guard !frames.isEmpty else { return nil }
        let rows = (frames.count + gridCols - 1) / gridCols
        let cols = min(gridCols, frames.count)
        let gap = 4
        let W = cols * tileW + (cols - 1) * gap
        let H = rows * tileH + (rows - 1) * gap
        guard let ctx = CGContext(
            data: nil, width: W, height: H, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue
        ) else { return nil }
        ctx.setFillColor(CGColor(gray: 1, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: W, height: H))
        let ns = NSGraphicsContext(cgContext: ctx, flipped: false)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = ns
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.boldSystemFont(ofSize: 20),
            .foregroundColor: NSColor.white
        ]
        for (i, f) in frames.enumerated() {
            let r = i / gridCols, c = i % gridCols
            // CG origin is bottom-left: row 0 is the top row.
            let x = c * (tileW + gap)
            let y = H - (r + 1) * tileH - r * gap
            ctx.draw(f.img, in: CGRect(x: x, y: y, width: tileW, height: tileH))
            let ago = max(0, Int((now - f.t).rounded()))
            let label = NSAttributedString(string: ago == 0 ? "现在" : "-\(ago)s", attributes: attrs)
            let sz = label.size()
            ctx.setFillColor(CGColor(red: 0, green: 0, blue: 0, alpha: 0.65))
            ctx.fill(CGRect(x: Double(x), y: Double(y + tileH) - sz.height - 8, width: sz.width + 12, height: sz.height + 8))
            label.draw(at: NSPoint(x: Double(x) + 6, y: Double(y + tileH) - sz.height - 4))
        }
        NSGraphicsContext.restoreGraphicsState()
        guard let img = ctx.makeImage() else { return nil }
        return NSBitmapImageRep(cgImage: img).representation(using: .jpeg, properties: [.compressionFactor: 0.82])
    }

    // MARK: - Apple on-device speech recognition

    nonisolated private static func requestSpeechAuthorizationIfNeeded() {
        // Asking without the Info.plist usage string would crash (e.g. when run unbundled via dev.sh).
        guard Bundle.main.object(forInfoDictionaryKey: "NSSpeechRecognitionUsageDescription") != nil else { return }
        if SFSpeechRecognizer.authorizationStatus() == .notDetermined {
            SFSpeechRecognizer.requestAuthorization { _ in }
        }
    }

    /// True when Mandarin recognition can run fully on this Mac (audio never leaves the device).
    nonisolated private static func appleSpeechReady() -> Bool {
        guard SFSpeechRecognizer.authorizationStatus() == .authorized,
              let rec = SFSpeechRecognizer(locale: Locale(identifier: "zh-CN")) else { return false }
        return rec.isAvailable && rec.supportsOnDeviceRecognition
    }

    private final class OnceBox: @unchecked Sendable {
        private let lock = NSLock()
        private var done = false
        func claim() -> Bool {
            lock.lock(); defer { lock.unlock() }
            if done { return false }
            done = true
            return true
        }
    }

    nonisolated private static func transcribeWithAppleSpeech(wavData: Data) async -> String? {
        guard let rec = SFSpeechRecognizer(locale: Locale(identifier: "zh-CN")),
              rec.isAvailable, rec.supportsOnDeviceRecognition else { return nil }
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("mypet-speech-\(UUID().uuidString).wav")
        do { try wavData.write(to: url, options: .atomic) } catch { return nil }
        defer { try? FileManager.default.removeItem(at: url) }

        let req = SFSpeechURLRecognitionRequest(url: url)
        req.requiresOnDeviceRecognition = true
        req.shouldReportPartialResults = false
        req.addsPunctuation = true
        let once = OnceBox()
        let text: String? = await withCheckedContinuation { cont in
            let task = rec.recognitionTask(with: req) { result, error in
                if let r = result, r.isFinal {
                    if once.claim() { cont.resume(returning: r.bestTranscription.formattedString) }
                } else if error != nil {
                    if once.claim() { cont.resume(returning: nil) }
                }
            }
            DispatchQueue.global().asyncAfter(deadline: .now() + 15) {
                if once.claim() {
                    task.cancel()
                    cont.resume(returning: nil)
                }
            }
        }
        let clean = (text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        return clean.count >= 2 ? String(clean.prefix(200)) : nil
    }

    // MARK: - Local Vision OCR of the subtitle band

    /// Reads burned-in subtitles from the bottom ~30% of the frame (above the player control bar).
    /// Returns nil when nothing subtitle-like is found.
    /// Player UI text that shows up in the bottom band when the controls are visible.
    nonisolated private static let playerChromeWords = [
        "发个友善的弹幕", "弹幕见证", "发送", "倍速", "超高清", "全屏", "字幕设置"
    ]

    nonisolated private static func ocrSubtitleBand(of image: CGImage) -> String? {
        let w = image.width, h = image.height
        guard w > 0, h > 0 else { return nil }
        // CGImage origin is top-left: keep rows from 66% to 93% of the height
        // (below the picture's middle, above the player's control bar).
        let band = CGRect(x: 0, y: Int(Double(h) * 0.66), width: w, height: Int(Double(h) * 0.27))
        guard let crop = image.cropping(to: band) else { return nil }

        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.recognitionLanguages = ["zh-Hans", "en-US"]
        request.usesLanguageCorrection = true
        do {
            try VNImageRequestHandler(cgImage: crop, options: [:]).perform([request])
        } catch {
            return nil
        }
        var lines: [(y: CGFloat, text: String)] = []
        for o in request.results ?? [] {
                guard let cand = o.topCandidates(1).first, cand.confidence >= 0.45 else { continue }
                let t = cand.string.trimmingCharacters(in: .whitespacesAndNewlines)
                // Subtitles are wide-ish centered lines; skip tiny HUD fragments like "00:40" or "4K".
                guard t.count >= 3, o.boundingBox.width >= 0.12 else { continue }
                if t.range(of: #"^[\d:/ .]+$"#, options: .regularExpression) != nil { continue }
                if playerChromeWords.contains(where: { t.contains($0) }) { continue }
                lines.append((o.boundingBox.midY, t))
        }
        guard !lines.isEmpty else { return nil }
        // Vision's y grows upward: sort top-to-bottom for natural reading order.
        let text = lines.sorted { $0.y > $1.y }.map(\.text).joined(separator: " ")
        return String(text.prefix(120))
    }

    // MARK: - Fast Local 32x18 Scene-Change Detector

    nonisolated private static func grayscaleThumbnail(from image: CGImage, width: Int, height: Int) -> [UInt8] {
        var pixels = [UInt8](repeating: 0, count: width * height)
        let colorSpace = CGColorSpaceCreateDeviceGray()
        pixels.withUnsafeMutableBytes { buf in
            if let base = buf.baseAddress,
               let ctx = CGContext(
                   data: base,
                   width: width,
                   height: height,
                   bitsPerComponent: 8,
                   bytesPerRow: width,
                   space: colorSpace,
                   bitmapInfo: CGImageAlphaInfo.none.rawValue
               ) {
                ctx.interpolationQuality = .low
                ctx.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            }
        }
        return pixels
    }

    nonisolated private static func computeFrameDiff(prev: [UInt8]?, next: [UInt8]) -> Double {
        guard let prev = prev, prev.count == next.count, !next.isEmpty else { return 1.0 }
        var sumDiff: Int = 0
        for i in 0..<next.count {
            sumDiff += abs(Int(next[i]) - Int(prev[i]))
        }
        return min(1.0, Double(sumDiff) / (Double(next.count) * 255.0) * 2.4)
    }

    nonisolated private static func encodeCompactPng(image: CGImage) -> Data? {
        let rep = NSBitmapImageRep(cgImage: image)
        return rep.representation(using: .png, properties: [:])
    }

    // MARK: - Local Zero-Token Apple Silicon `mlx_whisper` Bridge

    nonisolated private static func findLocalMlxWhisper() -> String? {
        let home = NSHomeDirectory()
        let candidates = [
            "\(home)/.local/bin/mlx_whisper",
            "/opt/homebrew/bin/mlx_whisper",
            "/usr/local/bin/mlx_whisper"
        ]
        for path in candidates where FileManager.default.isExecutableFile(atPath: path) {
            return path
        }
        return nil
    }

    /// Use a model that is already in the HuggingFace cache. Naming an uncached one (the old hard-coded
    /// whisper-tiny) makes mlx_whisper download it first, which blew the timeout every time.
    nonisolated private static func whisperModel() -> String {
        let hub = "\(NSHomeDirectory())/.cache/huggingface/hub"
        let preferred = [
            "mlx-community/whisper-large-v3-turbo",
            "mlx-community/whisper-small-mlx",
            "mlx-community/whisper-base-mlx",
            "mlx-community/whisper-tiny"
        ]
        for repo in preferred {
            let dir = "\(hub)/models--" + repo.replacingOccurrences(of: "/", with: "--")
            if FileManager.default.fileExists(atPath: dir) { return repo }
        }
        return "mlx-community/whisper-large-v3-turbo"
    }

    nonisolated private static func transcribeWavWithMlxWhisper(binaryPath: String, wavData: Data) -> String? {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("mypet-whisper-\(UUID().uuidString)", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        } catch {
            return nil
        }
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let wavUrl = tmpDir.appendingPathComponent("clip.wav")
        do {
            try wavData.write(to: wavUrl, options: .atomic)
        } catch {
            return nil
        }

        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: binaryPath)
        proc.arguments = [
            wavUrl.path,
            "--model", whisperModel(),
            "--output-dir", tmpDir.path,
            "--output-format", "txt",
            "--verbose", "False",
            "--no-speech-threshold", "0.65"
        ]
        var env = ProcessInfo.processInfo.environment
        let extraPath = "\(NSHomeDirectory())/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"
        env["PATH"] = extraPath + ":" + (env["PATH"] ?? "")
        proc.environment = env
        proc.standardOutput = Pipe()
        proc.standardError = Pipe()

        do {
            try proc.run()
        } catch {
            return nil
        }

        let deadline = Date().addingTimeInterval(25.0)
        while proc.isRunning && Date() < deadline {
            Thread.sleep(forTimeInterval: 0.08)
        }
        if proc.isRunning {
            proc.terminate()
            return nil
        }
        guard proc.terminationStatus == 0 else { return nil }

        let txtUrl = tmpDir.appendingPathComponent("clip.txt")
        guard let raw = try? String(contentsOf: txtUrl, encoding: .utf8) else { return nil }
        let cleaned = raw
            .replacingOccurrences(of: "\n", with: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)

        // Filter common Whisper silence hallucinations
        let lower = cleaned.lowercased()
        let hallucinations = [
            "thank you for watching", "thanks for watching", "subscribe", "字幕", "谢谢观看", "感谢收看",
            "请不吝点赞", "amara.org", "you", "bye."
        ]
        if cleaned.count < 3 || hallucinations.contains(where: { lower == $0 || (cleaned.count < 16 && lower.contains($0)) }) {
            return nil
        }
        return String(cleaned.prefix(160))
    }
}
