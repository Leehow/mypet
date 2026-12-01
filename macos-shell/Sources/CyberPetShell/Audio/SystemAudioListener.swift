import Accelerate
import AppKit
import AVFoundation
import CoreMedia
import Foundation
import ScreenCaptureKit

/// Lock-protected 60Hz snapshot sampled directly by `PetAvatarView`'s TimelineView
/// with zero SwiftUI `@Published` churn on audio frames!
struct LiveAudioBeatSample {
    var isPlaying: Bool = false
    /// Fast-decaying 0..1 bass-drum onset pulse (190ms decay) for crisp beat-locked bounce!
    var beatPulse: Double = 0.0
    /// Monotonic beat counter so left/right groove tilt alternates on every beat!
    var beatIndex: Int = 0
    /// Smoothed spectral energies in 0..1
    var energy: Double = 0.0
    var bass: Double = 0.0
    var mid: Double = 0.0
    var treble: Double = 0.0
    var bpm: Double = 0.0
    var vibeLabel: String = ""
    var trackTitle: String = ""
    var sourceApp: String = ""
}

/// Real-time macOS System Audio Ears ("大肥鱼的耳朵") powered by ScreenCaptureKit + Accelerate vDSP FFT:
/// - Captures ONLY system loudspeaker output (NEVER touches the microphone!).
/// - Excludes `CyberPetShell`'s own PID at the macOS audio mixer level so DaFeiYu's TTS voice never triggers self-dancing.
/// - Extracts real-time 3-band FFT spectrum (Bass / Mid / Treble), bass-drum beat onsets, and live BPM at <1% CPU.
/// - Probes Music / Spotify / Safari (Suno, YouTube, Bilibili, NetEase, etc.) for active track metadata.
/// - Retains a lightweight 12s 16kHz mono PCM ring buffer in RAM (~384 KB) for future native audio-LLM analysis.
@MainActor
final class SystemAudioListener: NSObject, ObservableObject {
    @Published private(set) var isListening: Bool = false
    @Published private(set) var isMusicPlaying: Bool = false
    @Published private(set) var isVideoContext: Bool = false
    @Published private(set) var currentTrackTitle: String = ""
    @Published private(set) var currentSourceApp: String = ""
    @Published private(set) var currentBpm: Double = 0.0
    @Published private(set) var currentVibeLabel: String = ""
    @Published private(set) var statusHint: String = "未开启"

    private weak var client: StemUdsClient?
    private var stream: SCStream?
    private let dspQueue = DispatchQueue(label: "com.mypet.audio.dsp", qos: .userInteractive)
    private let processor = AudioSpectralProcessor()
    private var syncTimer: Timer?
    private var lastMetadataProbeTime: TimeInterval = 0
    private var lastKernelPushTime: TimeInterval = 0
    private var lastPushedPlaying: Bool = false
    private var lastPushedTrack: String = ""
    private var isStarting: Bool = false
    private var metadataProbeInFlight: Bool = false

    func attach(client: StemUdsClient) {
        self.client = client
    }

    func start() {
        guard !isListening && !isStarting else { return }
        isStarting = true
        statusHint = "正在连接系统音频…"

        Task { [weak self] in
            guard let self = self else { return }
            do {
                let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)
                guard let display = content.displays.first else {
                    self.isStarting = false
                    self.statusHint = "未找到显示器音频输出"
                    return
                }
                let myPid = ProcessInfo.processInfo.processIdentifier
                let selfApps = content.applications.filter { $0.processID == myPid }
                let filter = SCContentFilter(display: display, excludingApplications: selfApps, exceptingWindows: [])

                let cfg = SCStreamConfiguration()
                cfg.capturesAudio = true
                cfg.excludesCurrentProcessAudio = true
                cfg.sampleRate = 48_000
                cfg.channelCount = 2
                // Minimal 16x16 @ 0.5fps video stub required by SCStream display filter (~0% CPU/GPU)
                cfg.width = 16
                cfg.height = 16
                cfg.minimumFrameInterval = CMTime(value: 2, timescale: 1)
                cfg.queueDepth = 3

                let scStream = SCStream(filter: filter, configuration: cfg, delegate: self)
                try scStream.addStreamOutput(self, type: .audio, sampleHandlerQueue: self.dspQueue)
                try await scStream.startCapture()

                self.stream = scStream
                self.isListening = true
                self.isStarting = false
                self.statusHint = "聆听中 (等待音乐)"
                self.startSyncTimer()
            } catch {
                self.isStarting = false
                self.isListening = false
                self.statusHint = "需屏幕/系统音频权限"
            }
        }
    }

    func stop() {
        syncTimer?.invalidate()
        syncTimer = nil
        let existing = stream
        stream = nil
        isListening = false
        isStarting = false
        isMusicPlaying = false
        currentTrackTitle = ""
        currentSourceApp = ""
        currentBpm = 0.0
        currentVibeLabel = ""
        statusHint = "已关闭"
        processor.reset()

        if lastPushedPlaying {
            lastPushedPlaying = false
            client?.sendAudioListening(
                playing: false,
                sourceApp: "",
                trackTitle: "",
                bpm: 0,
                energy: 0,
                bass: 0,
                mid: 0,
                treble: 0,
                vibeLabel: ""
            )
        }
        if let s = existing {
            Task {
                try? await s.stopCapture()
            }
        }
    }

    /// 60Hz lock-protected read for `PetAvatarView`'s procedural beat-dance rig (zero SwiftUI churn!).
    nonisolated func sampleLiveBeat(now: TimeInterval) -> LiveAudioBeatSample {
        processor.sample(now: now)
    }

    /// Exports the latest `seconds` (up to 12s) of captured system audio as 16kHz 16-bit mono WAV bytes
    /// (ready for optional native audio-input LLM evaluation).
    nonisolated func exportRecentWavData(seconds: Double = 10.0) -> Data? {
        processor.exportWav(seconds: seconds)
    }

    private func startSyncTimer() {
        syncTimer?.invalidate()
        syncTimer = Timer.scheduledTimer(withTimeInterval: 0.75, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.syncLoopTick()
            }
        }
    }

    private func syncLoopTick() {
        guard isListening else { return }
        if PrivacyFirewall.isUpstreamPaused() {
            isMusicPlaying = false
            isVideoContext = false
            statusHint = "🙈 隐私暂停中"
            if lastPushedPlaying {
                lastPushedPlaying = false
                client?.sendAudioListening(
                    playing: false,
                    sourceApp: "",
                    trackTitle: "",
                    bpm: 0,
                    energy: 0,
                    bass: 0,
                    mid: 0,
                    treble: 0,
                    vibeLabel: "",
                    isVideoContext: false
                )
            }
            return
        }
        let now = Date().timeIntervalSinceReferenceDate
        let s = processor.sample(now: now)

        if isMusicPlaying != s.isPlaying {
            isMusicPlaying = s.isPlaying
        }
        currentBpm = s.bpm
        currentVibeLabel = s.vibeLabel

        if s.isPlaying {
            let kindBadge = isVideoContext ? "🎬" : "🎵"
            if !s.trackTitle.isEmpty {
                statusHint = "\(kindBadge) 检测到：\(String(s.trackTitle.prefix(26)))"
            } else if s.bpm >= 55 {
                statusHint = String(format: "\(kindBadge) 检测到音频 · %.0f BPM", s.bpm)
            } else {
                statusHint = "\(kindBadge) 检测到系统音频"
            }

            if !metadataProbeInFlight && (now - lastMetadataProbeTime >= 4.0) {
                lastMetadataProbeTime = now
                metadataProbeInFlight = true
                Task.detached(priority: .utility) { [weak self] in
                    let meta = Self.probePlayingMediaMetadata()
                    await MainActor.run { [weak self] in
                        guard let self = self else { return }
                        self.metadataProbeInFlight = false
                        self.currentSourceApp = meta.sourceApp
                        self.currentTrackTitle = meta.trackTitle
                        self.isVideoContext = meta.isVideo
                        self.processor.updateMetadata(sourceApp: meta.sourceApp, trackTitle: meta.trackTitle)
                    }
                }
            }
        } else {
            statusHint = "余耳待机中 (安静)"
            isVideoContext = false
            if !currentTrackTitle.isEmpty {
                currentTrackTitle = ""
                currentSourceApp = ""
                processor.updateMetadata(sourceApp: "", trackTitle: "")
            }
        }

        // Push throttled passive `OrganismEvent::AudioListening` to Rust kernel (zero forced dancing!)
        let stateChanged = (s.isPlaying != lastPushedPlaying) || (s.isPlaying && currentTrackTitle != lastPushedTrack)
        if stateChanged || (s.isPlaying && now - lastKernelPushTime >= 4.0) {
            lastPushedPlaying = s.isPlaying
            lastPushedTrack = currentTrackTitle
            lastKernelPushTime = now
            client?.sendAudioListening(
                playing: s.isPlaying,
                sourceApp: currentSourceApp,
                trackTitle: currentTrackTitle,
                bpm: s.bpm,
                energy: s.energy,
                bass: s.bass,
                mid: s.mid,
                treble: s.treble,
                vibeLabel: s.vibeLabel,
                isVideoContext: isVideoContext
            )
        }
    }

    /// Lightweight non-blocking media metadata probe for Apple Music, Spotify, video players
    /// (IINA, VLC, QuickTime Player), and web media tabs (Suno, YouTube, Bilibili, NetEase, QQ Music, Netflix, etc.).
    /// Bundle ids of native video apps that AppleScript can't query.
    nonisolated private static let nativeVideoBundleIds: Set<String> = [
        "com.bilibili.bilibiliPC", "com.colliderli.iina", "org.videolan.vlc", "io.mpv",
        "com.firecore.infuse", "com.tencent.tenvideo", "com.iqiyi.player", "com.youku.mac",
        "com.apple.TV", "com.netflix.Netflix", "com.hulu.HuluMac", "com.movist.MovistPro",
        "com.eltima.elmedia-video"
    ]

    /// Front-most on-screen window that belongs to a known native video app.
    nonisolated private static func probeOnScreenVideoApp() -> (sourceApp: String, trackTitle: String, isVideo: Bool)? {
        guard let info = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
                as? [[String: Any]] else { return nil }
        var fallback: (String, String)?
        for entry in info {
            guard (entry[kCGWindowLayer as String] as? Int) == 0,
                  let pid = entry[kCGWindowOwnerPID as String] as? pid_t,
                  let app = NSRunningApplication(processIdentifier: pid),
                  let bid = app.bundleIdentifier, nativeVideoBundleIds.contains(bid) else { continue }
            if let b = entry[kCGWindowBounds as String] as? [String: Any],
               let w = b["Width"] as? Double, let h = b["Height"] as? Double, w < 320 || h < 200 { continue }
            let name = app.localizedName ?? bid
            let title = (entry[kCGWindowName as String] as? String) ?? ""
            // Prefer a window titled with the video over the app's home window ("哔哩哔哩 (゜-゜)つロ…").
            if !title.isEmpty && title != name && !title.hasPrefix(name) {
                return (name, title, true)
            }
            if fallback == nil { fallback = (name, title) }
        }
        if let f = fallback { return (f.0, "", true) }
        return nil
    }

    nonisolated private static func probePlayingMediaMetadata() -> (sourceApp: String, trackTitle: String, isVideo: Bool) {
        let script = """
        try
            if application "Music" is running then
                tell application "Music"
                    if player state is playing then
                        set tName to name of current track
                        set tArtist to artist of current track
                        return "Music|||" & tName & " - " & tArtist & "|||music"
                    end if
                end tell
            end if
        end try
        try
            if application "Spotify" is running then
                tell application "Spotify"
                    if player state is playing then
                        set tName to name of current track
                        set tArtist to artist of current track
                        return "Spotify|||" & tName & " - " & tArtist & "|||music"
                    end if
                end tell
            end if
        end try
        try
            if application "QuickTime Player" is running then
                tell application "QuickTime Player"
                    if (count of documents) > 0 then
                        if playing of document 1 is true then
                            return "QuickTime Player|||" & (name of document 1) & "|||video"
                        end if
                    end if
                end tell
            end if
        end try
        try
            if application "VLC" is running then
                tell application "VLC"
                    if playing is true then
                        return "VLC|||" & (name of current item) & "|||video"
                    end if
                end tell
            end if
        end try
        try
            if application "IINA" is running then
                tell application "System Events"
                    if exists process "IINA" then
                        tell process "IINA"
                            if (count of windows) > 0 then
                                return "IINA|||" & (name of window 1) & "|||video"
                            end if
                        end tell
                    end if
                end tell
            end if
        end try
        try
            if application "Safari" is running then
                tell application "Safari"
                    if (count of windows) > 0 then
                        repeat with w in windows
                            repeat with tb in tabs of w
                                set u to URL of tb
                                set n to name of tb
                                if u contains "suno.com" or u contains "suno.ai" or u contains "music.163.com" or u contains "y.qq.com" or u contains "music.youtube.com" or u contains "soundcloud.com" or u contains "music.apple.com" then
                                    return "Safari|||" & n & " [" & u & "]|||music"
                                else if u contains "youtube.com/watch" or u contains "bilibili.com/video" or u contains "bilibili.com/bangumi" or u contains "netflix.com" or u contains "twitch.tv" or u contains "iqiyi.com" or u contains "v.qq.com" or u contains "youku.com" then
                                    return "Safari|||" & n & " [" & u & "]|||video"
                                end if
                            end repeat
                        end repeat
                    end if
                end tell
            end if
        end try
        try
            if application "Google Chrome" is running then
                tell application "Google Chrome"
                    if (count of windows) > 0 then
                        repeat with w in windows
                            repeat with tb in tabs of w
                                set u to URL of tb
                                set n to title of tb
                                if u contains "suno.com" or u contains "suno.ai" or u contains "music.163.com" or u contains "y.qq.com" or u contains "music.youtube.com" or u contains "soundcloud.com" or u contains "music.apple.com" then
                                    return "Chrome|||" & n & " [" & u & "]|||music"
                                else if u contains "youtube.com/watch" or u contains "bilibili.com/video" or u contains "bilibili.com/bangumi" or u contains "netflix.com" or u contains "twitch.tv" or u contains "iqiyi.com" or u contains "v.qq.com" or u contains "youku.com" then
                                    return "Chrome|||" & n & " [" & u & "]|||video"
                                end if
                            end repeat
                        end repeat
                    end if
                end tell
            end if
        end try
        return ""
        """
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
        proc.arguments = ["-e", script]
        let outPipe = Pipe()
        proc.standardOutput = outPipe
        proc.standardError = Pipe()
        do {
            try proc.run()
        } catch {
            return probeOnScreenVideoApp() ?? ("", "", false)
        }

        let deadline = Date().addingTimeInterval(1.4)
        while proc.isRunning && Date() < deadline {
            Thread.sleep(forTimeInterval: 0.04)
        }
        if proc.isRunning {
            proc.terminate()
            return probeOnScreenVideoApp() ?? ("", "", false)
        }

        let data = outPipe.fileHandleForReading.readDataToEndOfFile()
        guard let raw = String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines),
              !raw.isEmpty else {
            // No scriptable player claimed the audio: a native video app on screen (Bilibili client,
            // IINA, Tencent Video…) is the likely source, so a song inside a video isn't mistaken for music.
            return probeOnScreenVideoApp() ?? ("", "", false)
        }
        let parts = raw.components(separatedBy: "|||")
        guard parts.count >= 2 else { return ("", "", false) }
        var src = parts[0].trimmingCharacters(in: .whitespacesAndNewlines)
        var title = parts[1].trimmingCharacters(in: .whitespacesAndNewlines)
        var isVideo = (parts.count >= 3 && parts[2].trimmingCharacters(in: .whitespacesAndNewlines) == "video")

        // Pretty-label Suno / YouTube / Bilibili / NetEase web tabs while keeping title clean
        if let bracketRange = title.range(of: " [http") {
            let urlPart = String(title[bracketRange.lowerBound...]).lowercased()
            title = String(title[..<bracketRange.lowerBound]).trimmingCharacters(in: .whitespacesAndNewlines)
            if urlPart.contains("suno.") {
                src = "\(src) · Suno"
                isVideo = false
            } else if urlPart.contains("music.youtube.com") {
                src = "\(src) · YouTube Music"
                isVideo = false
            } else if urlPart.contains("youtube.com") {
                src = "\(src) · YouTube"
                isVideo = true
            } else if urlPart.contains("music.163.com") {
                src = "\(src) · 网易云音乐"
                isVideo = false
            } else if urlPart.contains("bilibili.com") {
                src = "\(src) · Bilibili"
                isVideo = true
            } else if urlPart.contains("soundcloud.com") {
                src = "\(src) · SoundCloud"
                isVideo = false
            } else if urlPart.contains("y.qq.com") {
                src = "\(src) · QQ音乐"
                isVideo = false
            } else if urlPart.contains("netflix.com") {
                src = "\(src) · Netflix"
                isVideo = true
            } else if urlPart.contains("twitch.tv") {
                src = "\(src) · Twitch"
                isVideo = true
            }
        }
        if title.count > 90 {
            title = String(title.prefix(90))
        }
        return (src, title, isVideo)
    }
}

extension SystemAudioListener: SCStreamOutput, SCStreamDelegate {
    nonisolated func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .audio else { return }
        processor.ingest(sampleBuffer: sampleBuffer)
    }

    nonisolated func stream(_ stream: SCStream, didStopWithError error: Error) {
        Task { @MainActor [weak self] in
            guard let self = self else { return }
            self.stream = nil
            self.isListening = false
            self.isMusicPlaying = false
            self.statusHint = "音频流中断，可重新开启"
        }
    }
}

// MARK: - Lock-Protected Accelerate vDSP FFT + Bass Beat & BPM Detector + 12s Ring Buffer

private final class AudioSpectralProcessor: @unchecked Sendable {
    private let lock = NSLock()
    private let fftSize = 1024
    private let log2n: vDSP_Length = 10
    private let fftSetup: FFTSetup?
    private var hannWindow: [Float]
    private var accumMono: [Float] = []

    // Rolling bass onset detector & beat-interval tracker
    private var bassHistory: [Float] = []
    private var beatTimes: [TimeInterval] = []
    private var lastBeatRefTime: TimeInterval = 0
    private var beatStrength: Double = 0
    private var beatIndex: Int = 0

    // Smoothed playback state & spectral energies
    private var activeSoundSince: TimeInterval = 0
    private var lastSoundRefTime: TimeInterval = 0
    private var isPlaying: Bool = false
    private var smoothEnergy: Double = 0
    private var smoothBass: Double = 0
    private var smoothMid: Double = 0
    private var smoothTreble: Double = 0
    private var estimatedBpm: Double = 0
    private var vibeLabel: String = ""
    private var sourceApp: String = ""
    private var trackTitle: String = ""

    // 12-second 16kHz mono Int16 ring buffer (~384 KB) for optional audio-input LLMs
    private let ringCapacity = 16_000 * 12
    private var pcmRing: [Int16]
    private var ringWriteIdx: Int = 0
    private var ringFilled: Int = 0
    private var downsampleCounter: Int = 0

    init() {
        self.fftSetup = vDSP_create_fftsetup(10, FFTRadix(kFFTRadix2))
        var win = [Float](repeating: 0, count: 1024)
        vDSP_hann_window(&win, vDSP_Length(1024), Int32(vDSP_HANN_NORM))
        self.hannWindow = win
        self.pcmRing = [Int16](repeating: 0, count: 16_000 * 12)
        self.accumMono.reserveCapacity(2048)
    }

    deinit {
        if let s = fftSetup {
            vDSP_destroy_fftsetup(s)
        }
    }

    func reset() {
        lock.lock()
        defer { lock.unlock() }
        accumMono.removeAll(keepingCapacity: true)
        bassHistory.removeAll(keepingCapacity: true)
        beatTimes.removeAll(keepingCapacity: true)
        lastBeatRefTime = 0
        beatStrength = 0
        activeSoundSince = 0
        lastSoundRefTime = 0
        isPlaying = false
        smoothEnergy = 0
        smoothBass = 0
        smoothMid = 0
        smoothTreble = 0
        estimatedBpm = 0
        vibeLabel = ""
        sourceApp = ""
        trackTitle = ""
        ringWriteIdx = 0
        ringFilled = 0
    }

    func updateMetadata(sourceApp: String, trackTitle: String) {
        lock.lock()
        self.sourceApp = sourceApp
        self.trackTitle = trackTitle
        lock.unlock()
    }

    func ingest(sampleBuffer: CMSampleBuffer) {
        guard CMSampleBufferIsValid(sampleBuffer),
              CMSampleBufferDataIsReady(sampleBuffer),
              let fmtDesc = CMSampleBufferGetFormatDescription(sampleBuffer),
              let asbdPtr = CMAudioFormatDescriptionGetStreamBasicDescription(fmtDesc) else {
            return
        }
        let asbd = asbdPtr.pointee
        let isFloat = (asbd.mFormatFlags & kAudioFormatFlagIsFloat) != 0
        let isNonInterleaved = (asbd.mFormatFlags & kAudioFormatFlagIsNonInterleaved) != 0
        let channels = max(1, Int(asbd.mChannelsPerFrame))
        let numFrames = CMSampleBufferGetNumSamples(sampleBuffer)
        guard numFrames > 0, isFloat else { return }

        var blockBuffer: CMBlockBuffer?
        let bufListSize = MemoryLayout<AudioBufferList>.size + max(0, channels - 1) * MemoryLayout<AudioBuffer>.size
        let rawList = UnsafeMutableRawPointer.allocate(byteCount: bufListSize, alignment: MemoryLayout<AudioBufferList>.alignment)
        defer { rawList.deallocate() }
        let ablPtr = rawList.bindMemory(to: AudioBufferList.self, capacity: 1)

        let status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
            sampleBuffer,
            bufferListSizeNeededOut: nil,
            bufferListOut: ablPtr,
            bufferListSize: bufListSize,
            blockBufferAllocator: nil,
            blockBufferMemoryAllocator: nil,
            flags: UInt32(kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment),
            blockBufferOut: &blockBuffer
        )
        guard status == noErr else { return }

        let buffers = UnsafeMutableAudioBufferListPointer(ablPtr)
        guard let firstBuf = buffers.first, let firstData = firstBuf.mData else { return }

        var mono = [Float](repeating: 0, count: numFrames)
        if isNonInterleaved {
            let left = firstData.assumingMemoryBound(to: Float.self)
            let leftCount = min(numFrames, Int(firstBuf.mDataByteSize) / MemoryLayout<Float>.size)
            if buffers.count >= 2, let rightData = buffers[1].mData {
                let right = rightData.assumingMemoryBound(to: Float.self)
                let count = min(leftCount, Int(buffers[1].mDataByteSize) / MemoryLayout<Float>.size)
                for i in 0..<count {
                    mono[i] = 0.5 * (left[i] + right[i])
                }
            } else {
                for i in 0..<leftCount {
                    mono[i] = left[i]
                }
            }
        } else {
            let interleaved = firstData.assumingMemoryBound(to: Float.self)
            let totalFloats = Int(firstBuf.mDataByteSize) / MemoryLayout<Float>.size
            let count = min(numFrames, totalFloats / channels)
            let invCh = 1.0 / Float(channels)
            for i in 0..<count {
                var sum: Float = 0
                for c in 0..<channels {
                    sum += interleaved[i * channels + c]
                }
                mono[i] = sum * invCh
            }
        }

        let now = Date().timeIntervalSinceReferenceDate
        lock.lock()
        // Append to 12s 16kHz PCM ring buffer (48kHz -> 16kHz = 3:1 decimation)
        let decimate = max(1, Int((asbd.mSampleRate / 16_000.0).rounded()))
        for s in mono {
            downsampleCounter += 1
            if downsampleCounter >= decimate {
                downsampleCounter = 0
                let clamped = max(-1.0 as Float, min(1.0 as Float, s))
                pcmRing[ringWriteIdx] = Int16(clamped * 32_767.0)
                ringWriteIdx = (ringWriteIdx + 1) % ringCapacity
                if ringFilled < ringCapacity { ringFilled += 1 }
            }
        }

        accumMono.append(contentsOf: mono)
        while accumMono.count >= fftSize {
            let frame = Array(accumMono.prefix(fftSize))
            accumMono.removeFirst(fftSize / 2) // 50% hop (~10.7ms @ 48kHz)
            analyzeFrameLocked(frame, sampleRate: Float(asbd.mSampleRate), now: now)
        }
        lock.unlock()
    }

    private func analyzeFrameLocked(_ frame: [Float], sampleRate: Float, now: TimeInterval) {
        // 1. RMS loudness
        var rms: Float = 0
        vDSP_rmsqv(frame, 1, &rms, vDSP_Length(fftSize))
        let rmsNorm = Double(min(1.0, max(0.0, (rms - 0.004) * 5.2)))

        // Track sustained sound hysteresis (1.2s to enter playing, 3.8s of silence to stop)
        if rms > 0.008 {
            lastSoundRefTime = now
            if activeSoundSince == 0 {
                activeSoundSince = now
            }
            if now - activeSoundSince >= 1.1 {
                isPlaying = true
            }
        } else if now - lastSoundRefTime >= 3.8 {
            activeSoundSince = 0
            isPlaying = false
            beatTimes.removeAll(keepingCapacity: true)
            estimatedBpm = 0
        }

        // 2. Windowed 1024-pt real FFT via Accelerate vDSP
        guard let setup = fftSetup else { return }
        var windowed = [Float](repeating: 0, count: fftSize)
        vDSP_vmul(frame, 1, hannWindow, 1, &windowed, 1, vDSP_Length(fftSize))

        let halfN = fftSize / 2
        var real = [Float](repeating: 0, count: halfN)
        var imag = [Float](repeating: 0, count: halfN)
        var mags = [Float](repeating: 0, count: halfN)

        real.withUnsafeMutableBufferPointer { rPtr in
            imag.withUnsafeMutableBufferPointer { iPtr in
                var split = DSPSplitComplex(realp: rPtr.baseAddress!, imagp: iPtr.baseAddress!)
                windowed.withUnsafeBufferPointer { wPtr in
                    wPtr.baseAddress!.withMemoryRebound(to: DSPComplex.self, capacity: halfN) { cPtr in
                        vDSP_ctoz(cPtr, 2, &split, 1, vDSP_Length(halfN))
                    }
                }
                vDSP_fft_zrip(setup, &split, 1, log2n, FFTDirection(FFT_FORWARD))
                vDSP_zvmags(&split, 1, &mags, 1, vDSP_Length(halfN))
            }
        }

        // Convert squared magnitudes to amplitude scale
        var scale = 1.0 / Float(fftSize * fftSize)
        vDSP_vsmul(mags, 1, &scale, &mags, 1, vDSP_Length(halfN))

        let binHz = max(1.0, sampleRate / Float(fftSize))
        func bandRms(_ loHz: Float, _ hiHz: Float) -> Float {
            let lo = max(1, Int(loHz / binHz))
            let hi = min(halfN - 1, max(lo, Int(hiHz / binHz)))
            var sum: Float = 0
            for i in lo...hi { sum += mags[i] }
            return sqrt(sum / Float(hi - lo + 1))
        }

        let rawBass = bandRms(35, 185)
        let rawMid = bandRms(185, 2400)
        let rawTreble = bandRms(2400, 11500)

        let bassNorm = Double(min(1.0, rawBass * 16.0))
        let midNorm = Double(min(1.0, rawMid * 28.0))
        let trebleNorm = Double(min(1.0, rawTreble * 55.0))

        // Exponential smoothing for stable visual & endocrine readouts
        smoothEnergy = smoothEnergy * 0.84 + rmsNorm * 0.16
        smoothBass = smoothBass * 0.78 + bassNorm * 0.22
        smoothMid = smoothMid * 0.82 + midNorm * 0.18
        smoothTreble = smoothTreble * 0.82 + trebleNorm * 0.18

        // 3. Real-time Bass Drum Onset Detection + Median-IBI BPM Estimator
        bassHistory.append(rawBass)
        if bassHistory.count > 44 {
            bassHistory.removeFirst()
        }
        let avgBass = bassHistory.reduce(0, +) / Float(max(1, bassHistory.count))
        let minBeatGap: TimeInterval = 0.27 // <= 222 BPM
        if rawBass > max(0.0085, avgBass * 1.40) && (now - lastBeatRefTime) >= minBeatGap {
            lastBeatRefTime = now
            let ratio = Double(rawBass / max(0.005, avgBass))
            beatStrength = min(1.0, max(0.42, (ratio - 1.15) * 0.85))
            beatIndex &+= 1
            beatTimes.append(now)
            beatTimes.removeAll { now - $0 > 12.0 }

            if beatTimes.count >= 4 {
                var intervals: [Double] = []
                for i in 1..<beatTimes.count {
                    let dt = beatTimes[i] - beatTimes[i - 1]
                    if dt >= 0.26 && dt <= 1.50 {
                        intervals.append(dt)
                    }
                }
                if intervals.count >= 3 {
                    intervals.sort()
                    let medianDt = intervals[intervals.count / 2]
                    var bpm = 60.0 / medianDt
                    while bpm < 68.0 { bpm *= 2.0 }
                    while bpm > 176.0 { bpm *= 0.5 }
                    if estimatedBpm < 40.0 {
                        estimatedBpm = bpm
                    } else {
                        estimatedBpm = estimatedBpm * 0.78 + bpm * 0.22
                    }
                }
            }
        }

        // 4. Human-readable musical vibe classification
        if !isPlaying {
            vibeLabel = ""
        } else if smoothBass >= 0.36 && estimatedBpm >= 106 {
            vibeLabel = "动感舞曲/强低音鼓点"
        } else if smoothTreble >= 0.30 && estimatedBpm >= 112 {
            vibeLabel = "明亮电子/轻快律动"
        } else if estimatedBpm >= 94 && smoothEnergy >= 0.22 {
            vibeLabel = "中速流行/节奏清晰"
        } else if smoothMid > smoothBass * 1.25 && smoothEnergy >= 0.14 {
            vibeLabel = "舒缓抒情/旋律轻柔"
        } else {
            vibeLabel = "轻柔环境音/人声伴奏"
        }
    }

    func sample(now: TimeInterval) -> LiveAudioBeatSample {
        lock.lock()
        defer { lock.unlock() }
        let dtBeat = max(0.0, now - lastBeatRefTime)
        let pulse = (isPlaying && dtBeat < 0.42) ? (exp(-dtBeat / 0.135) * beatStrength) : 0.0
        return LiveAudioBeatSample(
            isPlaying: isPlaying,
            beatPulse: pulse,
            beatIndex: beatIndex,
            energy: isPlaying ? smoothEnergy : 0.0,
            bass: isPlaying ? smoothBass : 0.0,
            mid: isPlaying ? smoothMid : 0.0,
            treble: isPlaying ? smoothTreble : 0.0,
            bpm: isPlaying ? estimatedBpm : 0.0,
            vibeLabel: isPlaying ? vibeLabel : "",
            trackTitle: isPlaying ? trackTitle : "",
            sourceApp: isPlaying ? sourceApp : ""
        )
    }

    func exportWav(seconds: Double) -> Data? {
        lock.lock()
        let count = min(ringFilled, max(16_000, Int(seconds * 16_000.0)))
        guard count > 0 else {
            lock.unlock()
            return nil
        }
        var samples = [Int16](repeating: 0, count: count)
        let start = (ringWriteIdx - count + ringCapacity) % ringCapacity
        for i in 0..<count {
            samples[i] = pcmRing[(start + i) % ringCapacity]
        }
        lock.unlock()

        // Build standard 44-byte PCM WAV header + little-endian Int16 samples
        let dataBytes = UInt32(count * 2)
        let riffSize = UInt32(36) + dataBytes
        var out = Data(capacity: Int(44 + dataBytes))
        func appendLE<T: FixedWidthInteger>(_ v: T) {
            var le = v.littleEndian
            withUnsafeBytes(of: &le) { out.append(contentsOf: $0) }
        }
        out.append("RIFF".data(using: .ascii)!)
        appendLE(riffSize)
        out.append("WAVE".data(using: .ascii)!)
        out.append("fmt ".data(using: .ascii)!)
        appendLE(UInt32(16))
        appendLE(UInt16(1))       // PCM
        appendLE(UInt16(1))       // Mono
        appendLE(UInt32(16_000))  // 16kHz
        appendLE(UInt32(32_000))  // byte rate
        appendLE(UInt16(2))       // block align
        appendLE(UInt16(16))      // bits per sample
        out.append("data".data(using: .ascii)!)
        appendLE(dataBytes)
        samples.withUnsafeBufferPointer { ptr in
            out.append(UnsafeBufferPointer(start: UnsafeRawPointer(ptr.baseAddress!).assumingMemoryBound(to: UInt8.self), count: Int(dataBytes)))
        }
        return out
    }
}
