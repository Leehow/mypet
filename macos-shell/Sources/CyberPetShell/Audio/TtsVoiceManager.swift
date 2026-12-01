import AVFoundation
import CryptoKit
import Foundation

struct JellyVoiceItem: Identifiable, Codable, Equatable {
    let voiceId: String
    let voiceRef: String
    let name: String?
    let status: String
    let providerName: String?
    let modelScope: String?

    var id: String { voiceId }
    var displayName: String {
        let trimmed = (name ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? voiceId : trimmed
    }
}

struct CuteVoicePreset: Identifiable {
    let id: String
    let label: String
    let voiceName: String
    let prompt: String
    let previewText: String
    let speed: Double
    let pitch: Double

    static let all: [CuteVoicePreset] = [
        CuteVoicePreset(
            id: "soft_mochi",
            label: "🍡 软糯团子 (推荐)",
            voiceName: "大肥鱼-软糯萌音",
            prompt: "软糯可爱的元气二次元小萝莉少女音，声线甜美清亮带一点俏皮奶气和尾音上扬的撒娇感，吐字清晰自然，像古灵精怪的小桌宠",
            previewText: "哇塞主人回来啦！大肥鱼等你好久啦，快摸摸我的头，再盛一碗热乎乎的白米饭喵！",
            speed: 1.05,
            pitch: 1.04
        ),
        CuteVoicePreset(
            id: "genki_girl",
            label: "🎀 元气萌妹",
            voiceName: "大肥鱼-元气萌妹",
            prompt: "活泼可爱的二次元萌系少女音，声线清脆甜美带一点元气撒娇感，语速轻快自然，适合桌面小宠物陪伴聊天",
            previewText: "主人早上好呀！大肥鱼今天元气满满，想吃白米饭还是喝冰美式呀？",
            speed: 1.06,
            pitch: 1.03
        ),
        CuteVoicePreset(
            id: "playful_imp",
            label: "⚡ 俏皮傲娇",
            voiceName: "大肥鱼-俏皮傲娇",
            prompt: "古灵精怪的二次元俏皮少女音，清亮灵动带一点小傲娇和吐槽感，语速轻快活泼，像聪明粘人的桌面小精灵",
            previewText: "哼，你终于忙完啦？大肥鱼刚才自己出去逛了一圈，发现好多有趣的东西要讲给你听呢！",
            speed: 1.08,
            pitch: 1.05
        ),
        CuteVoicePreset(
            id: "gentle_heal",
            label: "☁️ 温柔治愈",
            voiceName: "大肥鱼-温柔治愈",
            prompt: "温柔软甜的元气日系少女音，语气温柔轻快带笑意，咬字清晰自然，听起来温暖又治愈人心",
            previewText: "辛苦啦主人，喝口温水歇一会吧，大肥鱼会一直在桌面陪着你的哦。",
            speed: 1.00,
            pitch: 1.02
        ),
    ]
}

enum CuteSfxKind {
    case pop
    case pet
    case feed
    case chime
}

/// Manages JellyToken `qwen-audio-3.1-tts-flash` async voice synthesis, custom cute voice design,
/// local MP3 phrase caching, and subtle cute synthesized pet sound effects (AVAudioPlayer).
@MainActor
final class TtsVoiceManager: NSObject, ObservableObject, AVAudioPlayerDelegate {
    @Published var isSpeaking: Bool = false
    @Published var isSynthesizing: Bool = false
    @Published var isDesigningVoice: Bool = false
    @Published var lastError: String?
    @Published var voiceStatusMessage: String?
    @Published var availableVoices: [JellyVoiceItem] = []

    private var speechPlayer: AVAudioPlayer?
    private var sfxPlayer: AVAudioPlayer?
    private var activeTask: Task<Void, Never>?
    private var playbackContinuation: CheckedContinuation<Void, Never>?
    private var speechGeneration: UInt64 = 0
    private var sfxCache: [CuteSfxKind: Data] = [:]
    private let cacheDir: URL

    init(petHome: String) {
        self.cacheDir = URL(fileURLWithPath: petHome + "/live/tts-cache", isDirectory: true)
        super.init()
        try? FileManager.default.createDirectory(at: cacheDir, withIntermediateDirectories: true)
    }

    // MARK: - Cute Procedural Sound Effects (Zero-latency Bubble / Purr / Sparkle Chimes)

    func playCuteSfx(_ kind: CuteSfxKind, enabled: Bool, volume: Double = 0.85) {
        guard enabled else { return }
        let wavData: Data
        if let cached = sfxCache[kind] {
            wavData = cached
        } else {
            wavData = Self.synthesizeCuteWav(kind)
            sfxCache[kind] = wavData
        }
        do {
            let player = try AVAudioPlayer(data: wavData)
            player.volume = Float(max(0.05, min(1.0, volume * 0.45)))
            player.prepareToPlay()
            player.play()
            self.sfxPlayer = player
        } catch {
            // Non-fatal
        }
    }

    // MARK: - Playback Control

    func stopSpeaking() {
        speechGeneration &+= 1
        activeTask?.cancel()
        activeTask = nil
        speechPlayer?.stop()
        speechPlayer = nil
        if let cont = playbackContinuation {
            playbackContinuation = nil
            cont.resume()
        }
        isSpeaking = false
        isSynthesizing = false
    }

    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        Task { @MainActor in
            if self.speechPlayer === player {
                self.speechPlayer = nil
                if let cont = self.playbackContinuation {
                    self.playbackContinuation = nil
                    cont.resume()
                } else {
                    self.isSpeaking = false
                }
            }
        }
    }

    nonisolated func audioPlayerDecodeErrorDidOccur(_ player: AVAudioPlayer, error: Error?) {
        Task { @MainActor in
            if self.speechPlayer === player {
                self.speechPlayer = nil
                if let cont = self.playbackContinuation {
                    self.playbackContinuation = nil
                    cont.resume()
                } else {
                    self.isSpeaking = false
                }
            }
        }
    }

    // MARK: - JellyToken `qwen-audio-3.1-tts-flash` Pipelined Full-Length Synthesis

    func speak(text: String, config: ConfigManager, snapshot: ModulatorSnapshot? = nil, force: Bool = false) {
        guard force || config.ttsEnabled else { return }
        let chunks = Self.splitIntoSpeechChunks(text)
        guard !chunks.isEmpty else { return }

        let apiKey = config.resolvedTtsApiKey
        guard !apiKey.isEmpty else {
            if force {
                lastError = "请先在「语音播报」设置中填写 JellyToken API Key"
            }
            return
        }

        let baseUrl = config.resolvedTtsBaseUrl
        let modelKey = config.resolvedTtsModelKey
        let voiceRef = config.ttsVoiceRef.trimmingCharacters(in: .whitespacesAndNewlines)
        // Couple TTS speaking rate & pitch subtly to live hormones × heartbeat × sleep prosody
        // (quantized to 0.02 steps so local MP3 cache maintains high hit rate!)
        let speedMult = snapshot?.voice_speed_mult ?? 1.0
        let pitchMult = snapshot?.voice_pitch_mult ?? 1.0
        let rawSpeed = max(0.84, min(1.24, config.ttsSpeed * speedMult))
        let rawPitch = max(0.90, min(1.14, config.ttsPitch * pitchMult))
        let speed = (rawSpeed * 50.0).rounded() / 50.0
        let pitch = (rawPitch * 50.0).rounded() / 50.0
        let volume = config.ttsVolume
        let designPrompt = config.ttsVoiceDesignPrompt
        let voiceName = config.ttsVoiceName
        let cacheDirectory = self.cacheDir

        stopSpeaking()
        let gen = speechGeneration
        lastError = nil
        isSynthesizing = true

        activeTask = Task { [weak self] in
            guard let self = self else { return }
            defer {
                Task { @MainActor in
                    if self.speechGeneration == gen {
                        self.isSynthesizing = false
                        self.isSpeaking = false
                    }
                }
            }

            do {
                // Ensure we have a valid `voice://...` reference (`qwen-audio-3.1-tts-flash` requires a designed/cloned voice!)
                var resolvedVoice = voiceRef
                if resolvedVoice.isEmpty {
                    let voices = try await Self.fetchActiveVoices(baseUrl: baseUrl, apiKey: apiKey)
                    if let matching = voices.first(where: {
                        $0.status == "ACTIVE"
                            && ($0.providerName ?? "dashscope") == "dashscope"
                            && ($0.modelScope == modelKey || $0.modelScope == nil)
                    }) {
                        resolvedVoice = matching.voiceRef
                        await MainActor.run {
                            config.ttsVoiceRef = matching.voiceRef
                            config.ttsVoiceName = matching.displayName
                            config.saveAll(markOnboardingComplete: false)
                            self.availableVoices = voices
                        }
                    } else {
                        let designed = try await Self.createDesignedVoice(
                            baseUrl: baseUrl,
                            apiKey: apiKey,
                            modelScope: modelKey,
                            name: voiceName.isEmpty ? "大肥鱼-软糯萌音" : voiceName,
                            designPrompt: designPrompt,
                            previewText: CuteVoicePreset.all[0].previewText
                        )
                        resolvedVoice = designed.voiceRef
                        await MainActor.run {
                            config.ttsVoiceRef = designed.voiceRef
                            config.ttsVoiceName = designed.name ?? "大肥鱼-软糯萌音"
                            config.saveAll(markOnboardingComplete: false)
                        }
                    }
                }

                try Task.checkCancellation()

                // Helper to fetch or synthesize a single sentence chunk into the local MP3 cache
                let fetchChunkFile: (String) -> Task<URL, Error> = { chunkText in
                    Task.detached(priority: .userInitiated) {
                        let cacheKey = Self.sha256Hex("\(modelKey)|\(resolvedVoice)|\(String(format: "%.2f", speed))|\(String(format: "%.2f", pitch))|\(chunkText)")
                        let cachedFile = cacheDirectory.appendingPathComponent("\(cacheKey).mp3")
                        if let existing = try? Data(contentsOf: cachedFile), !existing.isEmpty {
                            return cachedFile
                        }
                        let audioData = try await Self.synthesizeViaJellyToken(
                            baseUrl: baseUrl,
                            apiKey: apiKey,
                            modelKey: modelKey,
                            voiceRef: resolvedVoice,
                            prompt: chunkText,
                            speed: speed,
                            pitch: pitch
                        )
                        try audioData.write(to: cachedFile, options: .atomic)
                        return cachedFile
                    }
                }

                // Pipelined playback: start Chunk 0 immediately; while Chunk i plays, prefetch Chunk i+1 in parallel!
                var pendingTasks: [Int: Task<URL, Error>] = [:]
                pendingTasks[0] = fetchChunkFile(chunks[0])
                if chunks.count > 1 {
                    pendingTasks[1] = fetchChunkFile(chunks[1])
                }

                defer {
                    for t in pendingTasks.values { t.cancel() }
                }

                for idx in chunks.indices {
                    try Task.checkCancellation()
                    if idx + 1 < chunks.count && pendingTasks[idx + 1] == nil {
                        pendingTasks[idx + 1] = fetchChunkFile(chunks[idx + 1])
                    }

                    guard let currentTask = pendingTasks[idx] else { continue }
                    if idx == 0 {
                        await MainActor.run {
                            if self.speechGeneration == gen {
                                self.isSynthesizing = true
                            }
                        }
                    }
                    let fileUrl = try await currentTask.value
                    pendingTasks.removeValue(forKey: idx)

                    // Kick off prefetch for idx + 2 right before playing idx so transitions stay seamless
                    if idx + 2 < chunks.count && pendingTasks[idx + 2] == nil {
                        pendingTasks[idx + 2] = fetchChunkFile(chunks[idx + 2])
                    }

                    try Task.checkCancellation()
                    let stillCurrent = await MainActor.run { () -> Bool in
                        guard self.speechGeneration == gen else { return false }
                        self.isSynthesizing = false
                        self.pruneCacheIfNeeded(maxFiles: 120)
                        return true
                    }
                    guard stillCurrent else { break }
                    await self.playFileAndWait(fileUrl, volume: volume)
                }
            } catch is CancellationError {
                // Intentionally cancelled by newer utterance or manual stop
            } catch {
                await MainActor.run {
                    if self.speechGeneration == gen {
                        self.lastError = error.localizedDescription
                    }
                }
            }
        }
    }

    func fetchVoices(config: ConfigManager) async {
        let apiKey = config.resolvedTtsApiKey
        guard !apiKey.isEmpty else {
            voiceStatusMessage = "请先填写 JellyToken API Key"
            return
        }
        voiceStatusMessage = "正在查询账号音色列表…"
        lastError = nil
        do {
            let items = try await Self.fetchActiveVoices(baseUrl: config.resolvedTtsBaseUrl, apiKey: apiKey)
            self.availableVoices = items
            if items.isEmpty {
                voiceStatusMessage = "账号下还没有自定义音色，点击「一键生成可爱音色」即可创建！"
            } else {
                voiceStatusMessage = "找到 \(items.count) 个可用音色，点击即可选中"
                if config.ttsVoiceRef.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                   let first = items.first(where: { ($0.providerName ?? "dashscope") == "dashscope" }) {
                    config.ttsVoiceRef = first.voiceRef
                    config.ttsVoiceName = first.displayName
                }
            }
        } catch {
            lastError = error.localizedDescription
            voiceStatusMessage = "查询失败：\(error.localizedDescription)"
        }
    }

    func designAndPreviewCuteVoice(config: ConfigManager, previewText: String) async {
        let apiKey = config.resolvedTtsApiKey
        guard !apiKey.isEmpty else {
            voiceStatusMessage = "请先填写 JellyToken API Key"
            return
        }
        let prompt = config.ttsVoiceDesignPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !prompt.isEmpty else {
            voiceStatusMessage = "请先填写音色描述"
            return
        }
        // DashScope voice design requires previewText between 15 and 200 characters
        let safePreview = previewText.count >= 15
            ? String(previewText.prefix(180))
            : "哇塞主人回来啦！大肥鱼等你好久啦，今天也一起开开心心工作喵！"

        isDesigningVoice = true
        lastError = nil
        voiceStatusMessage = "正在为大肥鱼定制萌系音色（约 10 秒）…"
        defer { isDesigningVoice = false }

        do {
            let created = try await Self.createDesignedVoice(
                baseUrl: config.resolvedTtsBaseUrl,
                apiKey: apiKey,
                modelScope: config.resolvedTtsModelKey,
                name: config.ttsVoiceName.isEmpty ? "大肥鱼-软糯萌音" : config.ttsVoiceName,
                designPrompt: prompt,
                previewText: safePreview
            )
            config.ttsVoiceRef = created.voiceRef
            if let n = created.name, !n.isEmpty {
                config.ttsVoiceName = n
            }
            config.saveAll(markOnboardingComplete: false)
            voiceStatusMessage = "✅ 音色已创建并生效：\(created.voiceRef)"

            // Immediately play the returned preview audio so the user hears it!
            if let urlStr = created.previewAudioUrl, let url = URL(string: urlStr) {
                let (data, _) = try await URLSession.shared.data(from: url)
                self.playAudioData(data, volume: config.ttsVolume)
            }
            if let list = try? await Self.fetchActiveVoices(baseUrl: config.resolvedTtsBaseUrl, apiKey: apiKey) {
                self.availableVoices = list
            }
        } catch {
            lastError = error.localizedDescription
            voiceStatusMessage = "创建失败：\(error.localizedDescription)"
        }
    }

    private func playFileAndWait(_ url: URL, volume: Double) async {
        await withCheckedContinuation { (cont: CheckedContinuation<Void, Never>) in
            do {
                let player = try AVAudioPlayer(contentsOf: url)
                player.delegate = self
                player.volume = Float(max(0.05, min(1.0, volume)))
                player.prepareToPlay()
                self.speechPlayer = player
                self.playbackContinuation = cont
                self.isSpeaking = true
                if !player.play() {
                    self.speechPlayer = nil
                    self.playbackContinuation = nil
                    self.isSpeaking = false
                    cont.resume()
                }
            } catch {
                self.lastError = "音频播放失败：\(error.localizedDescription)"
                self.isSpeaking = false
                cont.resume()
            }
        }
    }

    private func playAudioData(_ data: Data, volume: Double) {
        do {
            let player = try AVAudioPlayer(data: data)
            player.delegate = self
            player.volume = Float(max(0.05, min(1.0, volume)))
            player.prepareToPlay()
            self.speechPlayer = player
            self.isSpeaking = player.play()
        } catch {
            self.lastError = "音频播放失败：\(error.localizedDescription)"
            self.isSpeaking = false
        }
    }

    private func pruneCacheIfNeeded(maxFiles: Int) {
        let fm = FileManager.default
        guard let urls = try? fm.contentsOfDirectory(
            at: cacheDir,
            includingPropertiesForKeys: [.contentModificationDateKey],
            options: [.skipsHiddenFiles]
        ), urls.count > maxFiles else { return }

        let sorted = urls.sorted { a, b in
            let da = (try? a.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            let db = (try? b.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast
            return da < db
        }
        for old in sorted.prefix(urls.count - maxFiles) {
            try? fm.removeItem(at: old)
        }
    }

    // MARK: - JellyToken HTTP Helpers

    private struct DesignedVoiceResponse: Decodable {
        let voiceId: String
        let voiceRef: String
        let name: String?
        let status: String
        let previewAudioUrl: String?
    }

    private struct VoiceListResponse: Decodable {
        let items: [JellyVoiceItem]
    }

    private struct SubmitTaskResponse: Decodable {
        let taskId: String?
        let status: String?
        let error: String?
        let errorCode: String?
    }

    private struct PollTaskResponse: Decodable {
        let taskId: String?
        let status: String?
        let resultUrl: String?
        let resultUrlPublic: String?
        let error: String?
        let errorCode: String?
    }

    nonisolated private static func fetchActiveVoices(baseUrl: String, apiKey: String) async throws -> [JellyVoiceItem] {
        guard let url = URL(string: "\(baseUrl)/api/ai/voices?status=ACTIVE&pageSize=50") else {
            throw NSError(domain: "JellyTTS", code: -1, userInfo: [NSLocalizedDescriptionKey: "无效的 Base URL"])
        }
        var req = URLRequest(url: url)
        req.httpMethod = "GET"
        req.timeoutInterval = 15
        req.setValue("Bearer \(apiKey)", forHTTPHeaderField: "Authorization")

        let (data, resp) = try await URLSession.shared.data(for: req)
        try validateHttp(resp, data: data)
        let decoded = try JSONDecoder().decode(VoiceListResponse.self, from: data)
        return decoded.items
    }

    nonisolated private static func createDesignedVoice(
        baseUrl: String,
        apiKey: String,
        modelScope: String,
        name: String,
        designPrompt: String,
        previewText: String
    ) async throws -> DesignedVoiceResponse {
        guard let url = URL(string: "\(baseUrl)/api/ai/voices") else {
            throw NSError(domain: "JellyTTS", code: -1, userInfo: [NSLocalizedDescriptionKey: "无效的 Base URL"])
        }
        let body: [String: Any] = [
            "createMode": "design",
            "providerName": "dashscope",
            "modelScope": modelScope,
            "designPrompt": designPrompt,
            "previewText": previewText,
            "name": name,
        ]
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.timeoutInterval = 45
        req.setValue("Bearer \(apiKey)", forHTTPHeaderField: "Authorization")
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try JSONSerialization.data(withJSONObject: body)

        let (data, resp) = try await URLSession.shared.data(for: req)
        try validateHttp(resp, data: data)
        let created = try JSONDecoder().decode(DesignedVoiceResponse.self, from: data)

        // If status is still CREATING, poll briefly until ACTIVE
        if created.status == "CREATING" {
            guard let pollUrl = URL(string: "\(baseUrl)/api/ai/voices/\(created.voiceId)") else {
                return created
            }
            for _ in 0..<15 {
                try await Task.sleep(nanoseconds: 1_500_000_000)
                var pollReq = URLRequest(url: pollUrl)
                pollReq.setValue("Bearer \(apiKey)", forHTTPHeaderField: "Authorization")
                let (pData, pResp) = try await URLSession.shared.data(for: pollReq)
                if let http = pResp as? HTTPURLResponse, (200..<300).contains(http.statusCode),
                   let latest = try? JSONDecoder().decode(DesignedVoiceResponse.self, from: pData) {
                    if latest.status == "ACTIVE" {
                        return latest
                    }
                    if latest.status == "FAILED" {
                        throw NSError(domain: "JellyTTS", code: -3, userInfo: [NSLocalizedDescriptionKey: "音色建模失败，请调整描述后重试"])
                    }
                }
            }
        }
        return created
    }

    nonisolated private static func synthesizeViaJellyToken(
        baseUrl: String,
        apiKey: String,
        modelKey: String,
        voiceRef: String,
        prompt: String,
        speed: Double,
        pitch: Double
    ) async throws -> Data {
        guard let submitUrl = URL(string: "\(baseUrl)/api/ai/tasks") else {
            throw NSError(domain: "JellyTTS", code: -1, userInfo: [NSLocalizedDescriptionKey: "无效的 Base URL"])
        }
        let cbId = "dfy-\(Int(Date().timeIntervalSince1970 * 1000))-\(UUID().uuidString.prefix(6))"
        let payload: [String: Any] = [
            "modelKey": modelKey,
            "callbackId": cbId,
            "audioParams": [
                "prompt": prompt,
                "voice": voiceRef,
                "format": "mp3",
                "speed": Double(String(format: "%.2f", max(0.5, min(2.0, speed)))) ?? 1.05,
                "pitch": Double(String(format: "%.2f", max(0.5, min(2.0, pitch)))) ?? 1.04,
            ] as [String: Any],
        ]
        var req = URLRequest(url: submitUrl)
        req.httpMethod = "POST"
        req.timeoutInterval = 15
        req.setValue("Bearer \(apiKey)", forHTTPHeaderField: "Authorization")
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try JSONSerialization.data(withJSONObject: payload)

        let (subData, subResp) = try await URLSession.shared.data(for: req)
        try validateHttp(subResp, data: subData)
        let submitted = try JSONDecoder().decode(SubmitTaskResponse.self, from: subData)
        guard let taskId = submitted.taskId, !taskId.isEmpty else {
            throw NSError(
                domain: "JellyTTS",
                code: -2,
                userInfo: [NSLocalizedDescriptionKey: submitted.error ?? "提交语音合成任务失败"]
            )
        }

        guard let pollUrl = URL(string: "\(baseUrl)/api/ai/tasks/\(taskId)") else {
            throw NSError(domain: "JellyTTS", code: -2, userInfo: [NSLocalizedDescriptionKey: "无效的任务 ID"])
        }

        for attempt in 0..<60 {
            try Task.checkCancellation()
            let delayMs: UInt64 = attempt < 12 ? 320 : 500
            try await Task.sleep(nanoseconds: delayMs * 1_000_000)

            var pollReq = URLRequest(url: pollUrl)
            pollReq.httpMethod = "GET"
            pollReq.timeoutInterval = 12
            pollReq.setValue("Bearer \(apiKey)", forHTTPHeaderField: "Authorization")

            let (pData, pResp) = try await URLSession.shared.data(for: pollReq)
            try validateHttp(pResp, data: pData)
            let polled = try JSONDecoder().decode(PollTaskResponse.self, from: pData)
            switch polled.status {
            case "completed":
                let dlStr = polled.resultUrlPublic ?? polled.resultUrl ?? ""
                guard let audioUrl = URL(string: dlStr) else {
                    throw NSError(domain: "JellyTTS", code: -4, userInfo: [NSLocalizedDescriptionKey: "任务已完成但未返回音频地址"])
                }
                let (audioBytes, dlResp) = try await URLSession.shared.data(from: audioUrl)
                try validateHttp(dlResp, data: audioBytes)
                return audioBytes
            case "failed", "cancelled", "not_found":
                throw NSError(
                    domain: "JellyTTS",
                    code: -5,
                    userInfo: [NSLocalizedDescriptionKey: polled.error ?? "语音合成失败 (\(polled.status ?? "unknown"))"]
                )
            default:
                continue
            }
        }

        throw NSError(domain: "JellyTTS", code: -6, userInfo: [NSLocalizedDescriptionKey: "语音合成轮询超时"])
    }

    nonisolated private static func validateHttp(_ resp: URLResponse, data: Data) throws {
        guard let http = resp as? HTTPURLResponse else { return }
        guard (200..<300).contains(http.statusCode) else {
            if let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
               let msg = obj["error"] as? String ?? obj["message"] as? String {
                throw NSError(domain: "JellyTTS", code: http.statusCode, userInfo: [NSLocalizedDescriptionKey: "HTTP \(http.statusCode): \(msg)"])
            }
            let snippet = String(data: data.prefix(180), encoding: .utf8) ?? ""
            throw NSError(domain: "JellyTTS", code: http.statusCode, userInfo: [NSLocalizedDescriptionKey: "HTTP \(http.statusCode): \(snippet)"])
        }
    }

    // MARK: - OpenAI-Compatible Connectivity Probe (for Settings UI)

    nonisolated static func testOpenAiCompatConnection(
        baseUrl: String,
        apiKey: String,
        model: String
    ) async -> (Bool, String) {
        let trimmedBase = baseUrl.trimmingCharacters(in: .whitespacesAndNewlines).trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        let effectiveBase = trimmedBase.isEmpty ? "https://api.openai.com/v1" : trimmedBase
        let endpoint = effectiveBase.hasSuffix("/chat/completions")
            ? effectiveBase
            : "\(effectiveBase)/chat/completions"
        guard let url = URL(string: endpoint) else {
            return (false, "Base URL 格式无效")
        }

        let effectiveModel = model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? "gpt-4o-mini"
            : model.trimmingCharacters(in: .whitespacesAndNewlines)

        let body: [String: Any] = [
            "model": effectiveModel,
            "messages": [
                ["role": "user", "content": "回复OK两字即可"]
            ],
            "max_tokens": 16,
            "stream": false,
        ]
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.timeoutInterval = 18
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let cleanKey = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
        if !cleanKey.isEmpty {
            req.setValue("Bearer \(cleanKey)", forHTTPHeaderField: "Authorization")
        }
        req.httpBody = try? JSONSerialization.data(withJSONObject: body)

        let started = Date()
        do {
            let (data, resp) = try await URLSession.shared.data(for: req)
            let ms = Int(Date().timeIntervalSince(started) * 1000)
            guard let http = resp as? HTTPURLResponse else {
                return (false, "未收到有效 HTTP 响应")
            }
            guard (200..<300).contains(http.statusCode) else {
                let raw = String(data: data.prefix(180), encoding: .utf8) ?? ""
                return (false, "HTTP \(http.statusCode): \(raw)")
            }
            return (true, "连接成功 (\(ms)ms · \(effectiveModel))")
        } catch {
            return (false, "请求失败：\(error.localizedDescription)")
        }
    }

    // MARK: - Text Sanitizer & Sentence Chunker for Full Pipelined Speech

    nonisolated static func sanitizeForSpeech(_ raw: String) -> String {
        var s = raw
        // Strip fenced code blocks completely so DaFeiYu doesn't read raw code aloud
        s = s.replacingOccurrences(of: "```[\\s\\S]*?```", with: "。", options: .regularExpression)
        // Strip inline markdown links [label](url) -> label
        s = s.replacingOccurrences(of: "\\[([^\\]]+)\\]\\([^\\)]+\\)", with: "$1", options: .regularExpression)
        // Strip bare URLs
        s = s.replacingOccurrences(of: "https?://\\S+", with: "", options: .regularExpression)
        // Strip markdown formatting tokens
        s = s.replacingOccurrences(of: "[*_`#>|]", with: "", options: .regularExpression)
        // Strip standalone decorative symbols/emojis that TTS may spell weirdly
        s = s.replacingOccurrences(of: "[✨🎉🐟💬🧠⚙🍚☕🍫🩹🍪🌐💤☀️🎯🔍✋⌨️👗🎭📦🖼️💭⚡●○✓×•]", with: "", options: .regularExpression)
        // Collapse blank lines into paragraph pauses
        s = s.replacingOccurrences(of: "\\n+", with: "\n", options: .regularExpression)
        s = s.replacingOccurrences(of: "[ \\t]{2,}", with: " ", options: .regularExpression)
        s = s.replacingOccurrences(of: "。{2,}", with: "。", options: .regularExpression)
        return s.trimmingCharacters(in: CharacterSet.whitespacesAndNewlines)
    }

    /// Splits full text into natural sentence chunks (~90–160 chars each, no premature truncation!)
    /// so Chunk 0 starts speaking in ~1.5s while subsequent chunks synthesize in parallel and play seamlessly.
    nonisolated static func splitIntoSpeechChunks(_ raw: String, maxTotalChars: Int = 2400) -> [String] {
        let cleaned = sanitizeForSpeech(raw)
        guard !cleaned.isEmpty else { return [] }
        let bounded = cleaned.count > maxTotalChars ? String(cleaned.prefix(maxTotalChars)) : cleaned

        // 1. Split into atomic sentences preserving terminal punctuation
        let terminators: Set<Character> = ["。", "！", "？", "!", "?", "；", ";", "\n"]
        var sentences: [String] = []
        var cur = ""
        for ch in bounded {
            if ch == "\n" {
                let t = cur.trimmingCharacters(in: .whitespacesAndNewlines)
                if !t.isEmpty { sentences.append(t) }
                cur = ""
            } else {
                cur.append(ch)
                if terminators.contains(ch) {
                    let t = cur.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !t.isEmpty { sentences.append(t) }
                    cur = ""
                }
            }
        }
        let tail = cur.trimmingCharacters(in: .whitespacesAndNewlines)
        if !tail.isEmpty { sentences.append(tail) }

        // 2. Pack sentences into natural chunks:
        // First chunk aims for ~90 chars for ultra-fast time-to-first-audio; later chunks ~150 chars for fluid prosody.
        var chunks: [String] = []
        var buf = ""
        for sent in sentences {
            let targetLimit = chunks.isEmpty ? 95 : 155
            if !buf.isEmpty && buf.count + sent.count > targetLimit {
                chunks.append(buf)
                buf = sent
            } else {
                buf += sent
            }
            // Handle an unusually long run-on sentence without terminal punctuation by splitting at commas
            while buf.count > 220 {
                let prefix = String(buf.prefix(170))
                if let comma = prefix.lastIndex(where: { "，,、：:".contains($0) }),
                   prefix.distance(from: prefix.startIndex, to: comma) > 40 {
                    chunks.append(String(prefix[...comma]))
                    buf = String(buf[buf.index(after: comma)...]).trimmingCharacters(in: .whitespaces)
                } else {
                    chunks.append(prefix)
                    buf = String(buf.dropFirst(170)).trimmingCharacters(in: .whitespaces)
                }
            }
        }
        if !buf.isEmpty {
            // Merge a tiny dangling tail (< 18 chars) into previous chunk if it stays reasonable
            if let last = chunks.last, buf.count < 18, last.count + buf.count <= 200 {
                chunks[chunks.count - 1] = last + buf
            } else {
                chunks.append(buf)
            }
        }
        return chunks
    }

    nonisolated private static func sha256Hex(_ input: String) -> String {
        let digest = SHA256.hash(data: Data(input.utf8))
        return digest.map { String(format: "%02x", $0) }.joined()
    }

    // MARK: - Pure-Swift Cute WAV Synthesizer (Soft Bubble-Pop & Sparkle Chime)

    nonisolated private static func synthesizeCuteWav(_ kind: CuteSfxKind) -> Data {
        let sampleRate: Double = 24_000
        let duration: Double
        switch kind {
        case .pop: duration = 0.13
        case .pet: duration = 0.24
        case .feed: duration = 0.28
        case .chime: duration = 0.22
        }
        let count = Int(sampleRate * duration)
        var samples = [Int16](repeating: 0, count: count)

        for i in 0..<count {
            let t = Double(i) / sampleRate
            let u = t / duration
            var val = 0.0
            switch kind {
            case .pop:
                // Cute rising water-bubble pop (520Hz -> 1080Hz)
                let env = sin(.pi * min(1.0, u / 0.18)) * exp(-u * 5.2)
                let freq = 520.0 + 560.0 * pow(u, 0.7)
                val = sin(2.0 * .pi * freq * t) * env * 0.55
            case .pet:
                // Happy two-note ascending marimba giggle (C6 -> E6)
                let note1 = exp(-t * 18.0) * sin(2.0 * .pi * 1046.5 * t)
                let t2 = max(0.0, t - 0.085)
                let note2 = (t >= 0.085 ? exp(-t2 * 14.0) * sin(2.0 * .pi * 1318.5 * t2) : 0.0)
                val = (note1 * 0.45 + note2 * 0.55)
            case .feed:
                // Cheerful 3-note cute arpeggio (C6 -> E6 -> G6)
                let n1 = exp(-t * 20.0) * sin(2.0 * .pi * 1046.5 * t)
                let t2 = max(0.0, t - 0.075)
                let n2 = (t >= 0.075 ? exp(-t2 * 18.0) * sin(2.0 * .pi * 1318.5 * t2) : 0.0)
                let t3 = max(0.0, t - 0.15)
                let n3 = (t >= 0.15 ? exp(-t3 * 13.0) * sin(2.0 * .pi * 1568.0 * t3) : 0.0)
                val = (n1 * 0.35 + n2 * 0.40 + n3 * 0.48)
            case .chime:
                // Soft pastel bell chime (G5 + D6 harmonic)
                let env = min(1.0, t / 0.012) * exp(-t * 14.0)
                val = (sin(2.0 * .pi * 784.0 * t) * 0.45 + sin(2.0 * .pi * 1174.7 * t) * 0.25) * env
            }
            let clamped = max(-0.95, min(0.95, val))
            samples[i] = Int16(clamped * Double(Int16.max))
        }

        // Standard 16-bit mono PCM WAV header (44 bytes)
        var data = Data(capacity: 44 + count * 2)
        let byteRate = UInt32(sampleRate) * 2
        let dataSize = UInt32(count * 2)
        let chunkSize = 36 + dataSize

        func appendLE<T: FixedWidthInteger>(_ v: T) {
            var le = v.littleEndian
            withUnsafeBytes(of: &le) { data.append(contentsOf: $0) }
        }
        data.append(contentsOf: "RIFF".utf8)
        appendLE(chunkSize)
        data.append(contentsOf: "WAVE".utf8)
        data.append(contentsOf: "fmt ".utf8)
        appendLE(UInt32(16))
        appendLE(UInt16(1)) // PCM
        appendLE(UInt16(1)) // mono
        appendLE(UInt32(sampleRate))
        appendLE(byteRate)
        appendLE(UInt16(2)) // block align
        appendLE(UInt16(16)) // bits per sample
        data.append(contentsOf: "data".utf8)
        appendLE(dataSize)
        samples.withUnsafeBytes { data.append(contentsOf: $0) }
        return data
    }
}
