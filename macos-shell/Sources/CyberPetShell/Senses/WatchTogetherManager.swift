import AppKit
import Combine
import CoreGraphics
import Foundation
import ScreenCaptureKit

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
            whisperTimer = Timer.scheduledTimer(withTimeInterval: 12.0, repeats: true) { [weak self] _ in
                Task { @MainActor [weak self] in
                    await self?.runLocalWhisperTick(isMusicLyrics: false)
                }
            }
        } else if nextMode == "music" {
            wipeFramesOnDisk()
            whisperTimer = Timer.scheduledTimer(withTimeInterval: 18.0, repeats: true) { [weak self] _ in
                Task { @MainActor [weak self] in
                    await self?.runLocalWhisperTick(isMusicLyrics: true)
                }
            }
        }
    }

    private func wipeFramesOnDisk() {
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
        guard let captured = await Self.captureBestVideoWindow(targetHint: targetHint) else {
            return
        }
        let now = Date().timeIntervalSinceReferenceDate
        let beat = audioListener?.sampleLiveBeat(now: now) ?? LiveAudioBeatSample()
        let audioSpike = max(0.0, beat.energy - lastEnergySample) * 2.2
        lastEnergySample = lastEnergySample * 0.65 + beat.energy * 0.35

        let thumb = Self.grayscaleThumbnail(from: captured.image, width: 32, height: 18)
        let sceneChange = Self.computeFrameDiff(prev: prevThumb, next: thumb)
        let shouldEmit = forceEmit || prevThumb == nil || sceneChange >= 0.14 || (now - lastFrameEmitTime >= 16.0)
        guard shouldEmit else { return }

        prevThumb = thumb
        lastFrameEmitTime = now

        guard let pngData = Self.encodeCompactPng(image: captured.image) else { return }
        let fileUrl = framesDir.appendingPathComponent("watch_\(Int(Date().timeIntervalSince1970 * 1000)).png")
        do {
            try FileManager.default.createDirectory(at: framesDir, withIntermediateDirectories: true)
            try pngData.write(to: fileUrl, options: .atomic)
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
        guard beat.isPlaying && beat.energy >= 0.08 else { return }
        if isMusicLyrics && beat.mid < 0.16 {
            return
        }
        guard let whisperBin = Self.findLocalMlxWhisper() else { return }
        guard let wavData = audio.exportRecentWavData(seconds: 10.0) else { return }

        whisperInFlight = true
        let srcApp = audio.currentSourceApp.isEmpty ? (targetAppHint ?? "系统音频") : audio.currentSourceApp
        let winTitle = audio.currentTrackTitle.isEmpty ? (client?.mediaCompanion.title ?? "") : audio.currentTrackTitle
        let spike = min(1.0, max(0.0, beat.energy - lastEnergySample) * 2.0)

        Task.detached(priority: .utility) { [weak self] in
            let text = Self.transcribeWavWithMlxWhisper(binaryPath: whisperBin, wavData: wavData)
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

    nonisolated private static func captureBestVideoWindow(targetHint: String?) async -> CapturedWindow? {
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
            let myPid = ProcessInfo.processInfo.processIdentifier
            let videoApps = ["iina", "vlc", "quicktime", "mpv", "infuse", "safari", "chrome", "arc", "firefox", "edge", "bilibili", "youtube"]
            let hintLower = (targetHint ?? "").lowercased()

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

            let chosen = candidates.max { a, b in
                scoreVideoWindow(a, hintLower: hintLower, videoApps: videoApps)
                    < scoreVideoWindow(b, hintLower: hintLower, videoApps: videoApps)
            }
            guard let win = chosen, let app = win.owningApplication else { return nil }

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

    nonisolated private static func scoreVideoWindow(_ win: SCWindow, hintLower: String, videoApps: [String]) -> Double {
        let appName = (win.owningApplication?.applicationName ?? "").lowercased()
        let title = (win.title ?? "").lowercased()
        var score = Double(win.frame.width * win.frame.height) / 1_000_000.0
        if !hintLower.isEmpty && (appName.contains(hintLower) || title.contains(hintLower) || hintLower.contains(appName)) {
            score += 10.0
        }
        if videoApps.contains(where: { appName.contains($0) || title.contains($0) }) {
            score += 5.0
        }
        if title.contains("bilibili") || title.contains("youtube") || title.contains("哔哩") {
            score += 6.0
        }
        return score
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
            "--model", "mlx-community/whisper-tiny",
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

        let deadline = Date().addingTimeInterval(10.0)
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
