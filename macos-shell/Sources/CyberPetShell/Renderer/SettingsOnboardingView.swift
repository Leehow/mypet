import AppKit
import CoreImage
import CoreImage.CIFilterBuiltins
import SwiftUI

@MainActor
final class SettingsLocalState: ObservableObject {
    @Published var selectedTab: Int = 0
    @Published var showApiKey: Bool = false
    @Published var savedToast: String?
    @Published var selectedExprCategory: String = "all"
    @Published var customMoodId: String = "joy_wave"
    @Published var customMoodPrompt: String = ""
    @Published var isGeneratingSprites: Bool = false
    @Published var genLog: String = ""
    @Published var isTestingOpenAi: Bool = false
    @Published var openaiTestResult: String?
    @Published var openaiTestOk: Bool = false
    @Published var ttsPreviewText: String = "哇塞主人回来啦！大肥鱼今天元气满满，快摸摸我的头喵~"
    @Published var showMoreProviders: Bool = false
    @Published var showJevAdvanced: Bool = false
    @Published var showGrokSpriteGenerator: Bool = false
}

/// First-Launch Onboarding & Right-Click Settings Window:
/// Lets the user configure Grok CLI, OpenCode Go, OpenAI-compatible gateways, JellyToken cute TTS,
/// preview all 100 DaFeiYu emotion animations, and tune companionship/permissions.
struct SettingsOnboardingView: View {
    @ObservedObject var config: ConfigManager
    @ObservedObject var client: StemUdsClient
    @ObservedObject var spriteBank: SpriteBank
    @ObservedObject var tts: TtsVoiceManager
    @ObservedObject var local: SettingsLocalState
    let isOnboarding: Bool
    var onDismiss: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            // Header Banner with Live Animated DaFeiYu
            HStack(spacing: 14) {
                if let nsImg = spriteBank.sprite(for: .active_happy)?.image {
                    Image(nsImage: nsImg)
                        .resizable()
                        .interpolation(.high)
                        .aspectRatio(contentMode: .fit)
                        .frame(width: 72, height: 72)
                } else {
                    Image(systemName: "fish.circle.fill")
                        .font(.system(size: 48))
                        .foregroundStyle(.blue)
                }
                VStack(alignment: .leading, spacing: 4) {
                    Text(isOnboarding ? "欢迎领养「大肥鱼」桌面数字生命体！" : "大肥鱼 · 系统设置与账号中心")
                        .font(.system(size: 17, weight: .bold, design: .rounded))
                    Text(isOnboarding
                         ? "首次启动只需配置任意 OpenAI 兼容模型（OpenAI / DeepSeek / 通义千问 / OpenRouter / 本地 Ollama 等）即可完整运行；Grok CLI、OpenCode Go 与可选 Jev 加速均可在下方「更多选项」展开。"
                         : "修改后立即热重载到 Rust 内核，无需重启大肥鱼。")
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer()
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 14)
            .background(Color.blue.opacity(0.08))

            // Section Switcher
            Picker("", selection: $local.selectedTab) {
                Text("模型与账号").tag(0)
                Text("语音与音效").tag(1)
                Text("形象与表情").tag(2)
                Text("陪伴与权限").tag(3)
                Text("远程控制").tag(4)
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, 18)
            .padding(.vertical, 10)

            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if local.selectedTab == 0 {
                        modelAccountsTab
                    } else if local.selectedTab == 1 {
                        ttsVoiceTab
                    } else if local.selectedTab == 2 {
                        spritesWorkshopTab
                    } else if local.selectedTab == 3 {
                        physiologyAndBrowserTab
                    } else {
                        remoteControlTab
                    }
                }
                .padding(18)
            }

            Divider()

            // Footer Actions
            HStack {
                if let toast = local.savedToast {
                    Label(toast, systemImage: "checkmark.circle.fill")
                        .font(.caption)
                        .foregroundStyle(.green)
                } else {
                    Text("配置文件：~/.pet/live/config.toml")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if !isOnboarding {
                    Button("关闭") { onDismiss() }
                        .keyboardShortcut(.cancelAction)
                }
                Button(isOnboarding ? "保存并唤醒大肥鱼 ✨" : "保存并热重载") {
                    saveAndApply()
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 12)
        }
        .frame(width: 640, height: 610)
        .onAppear {
            config.refreshCredentialStatus()
            client.queryRemoteStatus()
        }
    }

    // MARK: - Tab 0: OpenAI-Compatible-First Model & Search/Decision Setup

    private var modelAccountsTab: some View {
        VStack(alignment: .leading, spacing: 14) {
            // 1. Active Default Provider
            VStack(alignment: .leading, spacing: 6) {
                Text("默认大脑引擎").font(.headline)
                Picker("默认思考引擎", selection: $config.llmProvider) {
                    Text("自动模式（优先已配置的 OpenAI 兼容，兼容更多引擎）").tag("auto")
                    Text("OpenAI 兼容接口（推荐 · openai-compat）").tag("openai-compat")
                    Text("本地离线仿生模式").tag("offline")
                    Text("Grok 4.7 (grok-cli · 进阶)").tag("grok-cli")
                    Text("DeepSeek V4.1 Flash (opencode-go · 进阶)").tag("opencode-go")
                }
                .labelsHidden()
            }
            .padding(12)
            .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 10))

            // 2. Primary Card (Always Expanded): OpenAI-Compatible Gateway
            openaiCompatCard

            // 3. Collapsible Card (Folded by Default): More Providers (Grok CLI & OpenCode Go)
            moreProvidersCard

            // 4. Decoupled Web Search & System-1 Decision/Screening Card (with Nested Jev Advanced)
            searchAndDecisionCard
        }
    }

    private var openaiCompatCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Label("OpenAI 兼容模型 (`openai-compat`)", systemImage: "network")
                    .font(.system(size: 13.5, weight: .bold))
                Spacer()
                statusBadge(
                    ok: config.openaiCompatReady,
                    okText: config.openaiEnvPresent && config.openaiApiKey.isEmpty ? "已从环境变量读取" : "已配置",
                    badText: "未填写 Key"
                )
            }
            Text("支持任意标准 `/v1/chat/completions` 接口（OpenAI、DeepSeek、通义千问、OpenRouter、JellyToken、本地 Ollama/vLLM 等）。")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)

            // Quick provider preset pills (horizontal scroll so pills never overflow 640px window)
            HStack(spacing: 6) {
                Text("快捷预设:").font(.caption2).foregroundStyle(.secondary)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        presetPill("OpenAI") {
                            config.openaiBaseUrl = "https://api.openai.com/v1"
                            config.openaiModel = "gpt-4o-mini"
                            config.openaiReasoning = ""
                        }
                        presetPill("DeepSeek") {
                            config.openaiBaseUrl = "https://api.deepseek.com/v1"
                            config.openaiModel = "deepseek-chat"
                            config.openaiReasoning = ""
                        }
                        presetPill("通义千问") {
                            config.openaiBaseUrl = "https://dashscope.aliyuncs.com/compatible-mode/v1"
                            config.openaiModel = "qwen-plus"
                            config.openaiReasoning = ""
                        }
                        presetPill("OpenRouter") {
                            config.openaiBaseUrl = "https://openrouter.ai/api/v1"
                            config.openaiModel = "openai/gpt-4o-mini"
                            config.openaiReasoning = ""
                        }
                        presetPill("JellyToken") {
                            config.openaiBaseUrl = "https://aiservice.jellytoken.com/v1"
                            config.openaiModel = "qwen-plus"
                            config.openaiReasoning = ""
                            if config.openaiApiKey.isEmpty && !config.ttsApiKey.isEmpty {
                                config.openaiApiKey = config.ttsApiKey
                            }
                        }
                        presetPill("Ollama 本地") {
                            config.openaiBaseUrl = "http://127.0.0.1:11434/v1"
                            config.openaiModel = "qwen2.5:7b"
                            config.openaiReasoning = ""
                        }
                    }
                    .padding(.vertical, 1)
                }
            }

            VStack(alignment: .leading, spacing: 3) {
                Text("Base URL").font(.caption2).foregroundStyle(.secondary)
                TextField("https://api.openai.com/v1", text: $config.openaiBaseUrl)
                    .textFieldStyle(.roundedBorder)
            }

            HStack(spacing: 6) {
                if local.showApiKey {
                    TextField("粘贴 API Key (本地 Ollama 可留空)...", text: $config.openaiApiKey)
                        .textFieldStyle(.roundedBorder)
                } else {
                    SecureField("粘贴 API Key (本地 Ollama 可留空)...", text: $config.openaiApiKey)
                        .textFieldStyle(.roundedBorder)
                }
                Button(local.showApiKey ? "隐藏" : "显示") {
                    local.showApiKey.toggle()
                }
                .buttonStyle(.bordered)
                Button(local.isTestingOpenAi ? "测试中…" : "测试连通") {
                    runOpenAiCompatTest()
                }
                .buttonStyle(.bordered)
                .disabled(local.isTestingOpenAi)
            }

            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    Text("模型 ID").font(.caption2).foregroundStyle(.secondary)
                    TextField("gpt-4o-mini / qwen-plus / deepseek-chat", text: $config.openaiModel)
                        .textFieldStyle(.roundedBorder)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text("reasoning_effort").font(.caption2).foregroundStyle(.secondary)
                    Picker("", selection: $config.openaiReasoning) {
                        Text("默认不传 (最兼容)").tag("")
                        Text("none").tag("none")
                        Text("low").tag("low")
                        Text("medium").tag("medium")
                        Text("high").tag("high")
                    }
                    .labelsHidden()
                    .frame(width: 145)
                }
            }

            if let testMsg = local.openaiTestResult {
                Text(local.openaiTestOk ? "✅ \(testMsg)" : "⚠️ \(testMsg)")
                    .font(.caption2)
                    .foregroundStyle(local.openaiTestOk ? .green : .orange)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(12)
        .background(Color.green.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.green.opacity(0.22), lineWidth: 1))
    }

    private var moreProvidersCard: some View {
        let opencodeReady = !config.opencodeApiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || config.opencodeEnvPresent
        return DisclosureGroup(isExpanded: $local.showMoreProviders) {
            VStack(alignment: .leading, spacing: 12) {
                grokProviderCard
                opencodeProviderCard
            }
            .padding(.top, 10)
        } label: {
            HStack(spacing: 6) {
                Label("更多模型选项（Grok CLI · OpenCode Go）", systemImage: "ellipsis.circle")
                    .font(.system(size: 13, weight: .bold))
                Spacer()
                compactProviderPill(name: "Grok", ready: config.grokLoggedIn)
                compactProviderPill(name: "OpenCode", ready: opencodeReady)
            }
        }
        .padding(12)
        .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.primary.opacity(0.10), lineWidth: 1))
    }

    private var grokProviderCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Label("Grok 4.7 (`grok-cli`)", systemImage: "sparkles")
                    .font(.system(size: 13.5, weight: .bold))
                Spacer()
                statusBadge(
                    ok: config.grokLoggedIn,
                    okText: "已登录 (~/.grok/auth.json)",
                    badText: config.grokCliFound ? "未登录" : "未检测到 grok CLI"
                )
            }
            Text("复用本机 `grok login` 登录态，直连 `cli-chat-proxy.grok.com`，同时可用于生成大肥鱼新情绪动画图。")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)

            HStack(spacing: 10) {
                Button("打开终端运行 grok login") {
                    config.launchGrokLoginInTerminal()
                }
                .buttonStyle(.bordered)

                Button("刷新登录状态") {
                    config.refreshCredentialStatus()
                }
                .buttonStyle(.bordered)
            }

            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    Text("模型 ID").font(.caption2).foregroundStyle(.secondary)
                    TextField("grok-4.7-build-fast", text: $config.grokModel)
                        .textFieldStyle(.roundedBorder)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text("思考强度").font(.caption2).foregroundStyle(.secondary)
                    Picker("", selection: $config.grokReasoning) {
                        Text("low (最快)").tag("low")
                        Text("medium").tag("medium")
                        Text("high").tag("high")
                    }
                    .labelsHidden()
                    .frame(width: 120)
                }
            }
        }
        .padding(12)
        .background(Color.blue.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.blue.opacity(0.18), lineWidth: 1))
    }

    private var opencodeProviderCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Label("OpenCode Go · DeepSeek V4.1 Flash", systemImage: "bolt.fill")
                    .font(.system(size: 13.5, weight: .bold))
                Spacer()
                let ready = !config.opencodeApiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || config.opencodeEnvPresent
                statusBadge(
                    ok: ready,
                    okText: config.opencodeEnvPresent && config.opencodeApiKey.isEmpty ? "已从环境变量读取" : "Key 已配置",
                    badText: "未填写 Key"
                )
            }
            Text("直连 `https://opencode.ai/inference/go/v1`，默认 `deepseek-v4.1-flash`（不思考极速首字 ~3s），最适合日常拌嘴与快速总结。")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)

            HStack(spacing: 6) {
                if local.showApiKey {
                    TextField("粘贴 OPENCODE_GO_API_KEY...", text: $config.opencodeApiKey)
                        .textFieldStyle(.roundedBorder)
                } else {
                    SecureField("粘贴 OPENCODE_GO_API_KEY...", text: $config.opencodeApiKey)
                        .textFieldStyle(.roundedBorder)
                }
                Button(local.showApiKey ? "隐藏" : "显示") {
                    local.showApiKey.toggle()
                }
                .buttonStyle(.bordered)
            }

            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    Text("模型 ID").font(.caption2).foregroundStyle(.secondary)
                    TextField("deepseek-v4.1-flash", text: $config.opencodeModel)
                        .textFieldStyle(.roundedBorder)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text("思考模式").font(.caption2).foregroundStyle(.secondary)
                    Picker("", selection: $config.opencodeReasoning) {
                        Text("none (极速不思考)").tag("none")
                        Text("low").tag("low")
                    }
                    .labelsHidden()
                    .frame(width: 140)
                }
            }
        }
        .padding(12)
        .background(Color.cyan.opacity(0.07), in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.cyan.opacity(0.22), lineWidth: 1))
    }

    private var searchAndDecisionCard: some View {
        let jevReady = !config.jevApiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || config.jevEnvPresent
        return VStack(alignment: .leading, spacing: 10) {
            Label("联网搜索与 System-1 筛选（已解耦，无需 Grok/Jev）", systemImage: "globe")
                .font(.system(size: 13.5, weight: .bold))
            Text("没有 Grok 会自动用内置无头浏览器检索 + Skills 路由；没有 Jev 会自动用你配置的大模型做结构化筛选（略慢 1~2 秒，零额外账号）。")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)

            VStack(alignment: .leading, spacing: 4) {
                Text("联网搜索方式").font(.caption2).foregroundStyle(.secondary)
                Picker("联网搜索方式", selection: $config.webSearchMode) {
                    Text("自动（当前用 Grok 时走原生搜索，其余走内置无头浏览器）").tag("auto")
                    Text("始终用内置无头浏览器 + Skills（不依赖 Grok）").tag("headless")
                    Text("优先 Grok 原生搜索（无 Grok 自动退回无头浏览器）").tag("grok")
                    Text("关闭自动联网搜索").tag("off")
                }
                .labelsHidden()
            }

            VStack(alignment: .leading, spacing: 4) {
                Text("决策与筛选引擎").font(.caption2).foregroundStyle(.secondary)
                Picker("决策与筛选引擎", selection: $config.decisionBackend) {
                    Text("自动（有 Jev 用 Jev ~0.3s，否则用当前大模型替代）").tag("auto")
                    Text("用当前大模型替代（无需 Jev，稍慢）").tag("llm")
                    Text("仅用 TypeSafe Jev（未配则退回本地规则）").tag("jev")
                    Text("仅本地规则（0ms，零额外调用）").tag("heuristic")
                }
                .labelsHidden()
            }

            Divider()

            DisclosureGroup(isExpanded: $local.showJevAdvanced) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("约 0.3 秒超快并行反射分类与搜索结果筛选（负责秒切情绪、搜索结果提纯、防附和检测与自主闲逛决策，约 $0.042/MTok）；未填写时自动用你当前配置的大模型替代。")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)

                    HStack(spacing: 6) {
                        if local.showApiKey {
                            TextField("粘贴 JEV_API_KEY (可选)...", text: $config.jevApiKey)
                                .textFieldStyle(.roundedBorder)
                        } else {
                            SecureField("粘贴 JEV_API_KEY (可选)...", text: $config.jevApiKey)
                                .textFieldStyle(.roundedBorder)
                        }
                        Button(local.showApiKey ? "隐藏" : "显示") {
                            local.showApiKey.toggle()
                        }
                        .buttonStyle(.bordered)
                        TextField("jev-1.13.0", text: $config.jevModel)
                            .textFieldStyle(.roundedBorder)
                            .frame(width: 110)
                    }
                }
                .padding(.top, 8)
            } label: {
                HStack(spacing: 6) {
                    Label("可选极速加速：TypeSafe Jev Key (`jev-1.13.0`, ~0.3s)", systemImage: "brain.head.profile")
                        .font(.system(size: 12.5, weight: .semibold))
                    Spacer()
                    statusBadge(
                        ok: jevReady,
                        okText: "已配置 ~0.3s",
                        badText: "可选，未填用大模型替代"
                    )
                }
            }
        }
        .padding(12)
        .background(Color.purple.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.purple.opacity(0.20), lineWidth: 1))
    }

    // MARK: - Tab 1: JellyToken Cute TTS (`qwen-audio-3.1-tts-flash`) & Sound Effects

    private var ttsVoiceTab: some View {
        VStack(alignment: .leading, spacing: 14) {
            // Master Switch & Playback Modes
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Label("大肥鱼语音播报与可爱音效", systemImage: "waveform.circle.fill")
                        .font(.headline)
                    Spacer()
                    statusBadge(
                        ok: config.ttsEnabled && config.ttsReady,
                        okText: config.ttsVoiceRef.isEmpty ? "已开启 (将自动生成萌音)" : "萌音就绪",
                        badText: config.ttsEnabled ? "需填 Key" : "已静音"
                    )
                }

                Toggle("开启 JellyToken 语音合成朗读 (`qwen-audio-3.1-tts-flash`)", isOn: $config.ttsEnabled)
                HStack(spacing: 16) {
                    Toggle("聊天回复自动朗读", isOn: $config.ttsSpeakReplies)
                        .disabled(!config.ttsEnabled)
                    Toggle("主动搭话 / 投喂也发声", isOn: $config.ttsSpeakProactive)
                        .disabled(!config.ttsEnabled)
                }
                .font(.caption)
                HStack(spacing: 8) {
                    Text("🍿 一起看视频时的吐槽频率").font(.caption)
                    Picker("", selection: $config.watchCommentaryInterval) {
                        Text("话痨 · 约 20 秒").tag(20.0)
                        Text("频繁 · 约 40 秒").tag(40.0)
                        Text("适中 · 约 1.5 分钟").tag(90.0)
                        Text("偶尔 · 约 3 分钟").tag(180.0)
                        Text("安静陪看 · 不主动吐槽").tag(0.0)
                    }
                    .labelsHidden()
                    .frame(maxWidth: 200)
                    .onChange(of: config.watchCommentaryInterval) { _, _ in
                        config.saveShellPrefsOnly()
                    }
                }
                Text("陪看吐槽会和「主动搭话」一样用语音念出来。").font(.caption2).foregroundStyle(.secondary)

                Divider()

                Toggle("互动可爱提示音效（摸头 / 投喂 / 冒泡轻柔泡泡音）", isOn: $config.ttsCuteSfxEnabled)
                HStack(spacing: 8) {
                    Text("试听互动音效:").font(.caption2).foregroundStyle(.secondary)
                    presetPill("🫧 冒泡音") { tts.playCuteSfx(.pop, enabled: true, volume: config.ttsVolume) }
                    presetPill("🤚 摸头音") { tts.playCuteSfx(.pet, enabled: true, volume: config.ttsVolume) }
                    presetPill("🍚 投喂音") { tts.playCuteSfx(.feed, enabled: true, volume: config.ttsVolume) }
                    presetPill("🔔 叮咚音") { tts.playCuteSfx(.chime, enabled: true, volume: config.ttsVolume) }
                }
            }
            .padding(12)
            .background(Color.pink.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.pink.opacity(0.20), lineWidth: 1))

            // JellyToken API & Model Configuration
            VStack(alignment: .leading, spacing: 8) {
                Label("JellyToken 音频接口配置", systemImage: "key.fill")
                    .font(.system(size: 13.5, weight: .bold))
                Text("通过 JellyToken 异步音频接口（`POST /api/ai/tasks` + 轮询，约 1.6~2.8 秒出声）合成，并自动本地缓存常用萌句实现 0ms 秒播。")
                    .font(.caption)
                    .foregroundStyle(.secondary)

                HStack(spacing: 6) {
                    if local.showApiKey {
                        TextField("粘贴 JellyToken API Key (uas_...)...", text: $config.ttsApiKey)
                            .textFieldStyle(.roundedBorder)
                    } else {
                        SecureField("粘贴 JellyToken API Key (uas_...)...", text: $config.ttsApiKey)
                            .textFieldStyle(.roundedBorder)
                    }
                    Button(local.showApiKey ? "隐藏" : "显示") {
                        local.showApiKey.toggle()
                    }
                    .buttonStyle(.bordered)
                }

                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("Base URL").font(.caption2).foregroundStyle(.secondary)
                        TextField("https://aiservice.jellytoken.com", text: $config.ttsBaseUrl)
                            .textFieldStyle(.roundedBorder)
                    }
                    VStack(alignment: .leading, spacing: 3) {
                        Text("TTS 模型").font(.caption2).foregroundStyle(.secondary)
                        Picker("", selection: $config.ttsModelKey) {
                            Text("qwen-audio-3.1-tts-flash (推荐)").tag("qwen-audio-3.1-tts-flash")
                            Text("qwen-audio-3.1-tts-plus").tag("qwen-audio-3.1-tts-plus")
                            Text("cosyvoice-v3.5-flash").tag("cosyvoice-v3.5-flash")
                        }
                        .labelsHidden()
                        .frame(width: 210)
                    }
                }
            }
            .padding(12)
            .background(Color.blue.opacity(0.05), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.blue.opacity(0.18), lineWidth: 1))

            // Cute Voice Design & Selector (Required by qwen-audio-3.1-tts-flash!)
            VStack(alignment: .leading, spacing: 9) {
                HStack {
                    Label("大肥鱼专属可爱音色 (`voice://...`)", systemImage: "sparkles")
                        .font(.system(size: 13.5, weight: .bold))
                    Spacer()
                    Button("📋 查询已有音色") {
                        Task { await tts.fetchVoices(config: config) }
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }

                Text("注：`qwen-audio-3.1-tts-flash` 需使用通过「文字描述生成音色」创建的专属 `voice://` 引用（百炼无解锁费，一次生成永久复用）。")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)

                // Active Voice Ref input
                HStack(spacing: 10) {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("当前音色引用 (voiceRef)").font(.caption2).foregroundStyle(.secondary)
                        TextField("voice://v_...（留空点下方按钮一键生成）", text: $config.ttsVoiceRef)
                            .textFieldStyle(.roundedBorder)
                    }
                    VStack(alignment: .leading, spacing: 3) {
                        Text("音色名称").font(.caption2).foregroundStyle(.secondary)
                        TextField("大肥鱼-软糯萌音", text: $config.ttsVoiceName)
                            .textFieldStyle(.roundedBorder)
                            .frame(width: 150)
                    }
                }

                // Existing active voices picker chips (if queried)
                if !tts.availableVoices.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(tts.availableVoices) { v in
                                let selected = config.ttsVoiceRef == v.voiceRef
                                Button {
                                    config.ttsVoiceRef = v.voiceRef
                                    config.ttsVoiceName = v.displayName
                                } label: {
                                    HStack(spacing: 4) {
                                        if selected {
                                            Image(systemName: "checkmark.circle.fill")
                                                .font(.system(size: 10))
                                        }
                                        Text("\(v.displayName)")
                                            .font(.system(size: 11, weight: selected ? .bold : .medium))
                                    }
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 4)
                                    .background(selected ? Color.pink.opacity(0.85) : Color.primary.opacity(0.07), in: Capsule())
                                    .foregroundStyle(selected ? .white : .primary)
                                }
                                .buttonStyle(.plain)
                                .help("\(v.voiceRef) · \(v.modelScope ?? "dashscope")")
                            }
                        }
                        .padding(.vertical, 2)
                    }
                }

                // 4 Cute Voice Style Presets
                HStack(spacing: 6) {
                    Text("萌音风格:").font(.caption2).foregroundStyle(.secondary)
                    ForEach(CuteVoicePreset.all) { preset in
                        presetPill(preset.label) {
                            config.ttsVoiceName = preset.voiceName
                            config.ttsVoiceDesignPrompt = preset.prompt
                            config.ttsSpeed = preset.speed
                            config.ttsPitch = preset.pitch
                            local.ttsPreviewText = preset.previewText
                        }
                    }
                }

                VStack(alignment: .leading, spacing: 3) {
                    Text("音色设计描述 (designPrompt)").font(.caption2).foregroundStyle(.secondary)
                    TextField("描述大肥鱼的声音特征…", text: $config.ttsVoiceDesignPrompt)
                        .textFieldStyle(.roundedBorder)
                }

                // Speed / Pitch / Volume Sliders
                HStack(spacing: 14) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("语速 \(String(format: "%.2fx", config.ttsSpeed))").font(.caption2).foregroundStyle(.secondary)
                        Slider(value: $config.ttsSpeed, in: 0.8...1.35, step: 0.01)
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        Text("音调 \(String(format: "%.2fx", config.ttsPitch))").font(.caption2).foregroundStyle(.secondary)
                        Slider(value: $config.ttsPitch, in: 0.85...1.25, step: 0.01)
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        Text("音量 \(Int(config.ttsVolume * 100))%").font(.caption2).foregroundStyle(.secondary)
                        Slider(value: $config.ttsVolume, in: 0.1...1.0, step: 0.05)
                    }
                }

                // Test & Design Action Row
                VStack(alignment: .leading, spacing: 6) {
                    TextField("输入试听台词…", text: $local.ttsPreviewText)
                        .textFieldStyle(.roundedBorder)

                    HStack(spacing: 10) {
                        Button(tts.isDesigningVoice ? "正在生成萌音…" : "✨ 一键生成可爱音色并试听") {
                            Task {
                                await tts.designAndPreviewCuteVoice(config: config, previewText: local.ttsPreviewText)
                            }
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(tts.isDesigningVoice || !config.ttsReady)

                        Button(tts.isSpeaking || tts.isSynthesizing ? "⏹ 停止" : "🔊 试听当前音色说话") {
                            if tts.isSpeaking || tts.isSynthesizing {
                                tts.stopSpeaking()
                            } else {
                                tts.speak(text: local.ttsPreviewText, config: config, force: true)
                            }
                        }
                        .buttonStyle(.bordered)
                        .disabled(!config.ttsReady)

                        if tts.isDesigningVoice || tts.isSynthesizing {
                            ProgressView().controlSize(.small)
                        }
                    }
                }

                if let msg = tts.voiceStatusMessage {
                    Text(msg)
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if let err = tts.lastError {
                    Text("⚠️ \(err)")
                        .font(.caption2)
                        .foregroundStyle(.orange)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(12)
            .background(Color.purple.opacity(0.05), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.purple.opacity(0.18), lineWidth: 1))
        }
    }

    // MARK: - Tab 2: Multi-Skin Switcher + 100-Expression Gallery & Grok Generator

    private var spritesWorkshopTab: some View {
        VStack(alignment: .leading, spacing: 14) {
            // 10-Character Visual Skin Selector (5x2 AI娘 Showcase Grid — 1,000 total expressions!)
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Label("切换桌宠外观形象（全部 10 位 AI娘 · 每位 100 组表情，点击秒切）", systemImage: "sparkles.rectangle.stack")
                        .font(.system(size: 12.5, weight: .bold))
                    Spacer()
                }
                LazyVGrid(
                    columns: Array(repeating: GridItem(.flexible(), spacing: 7), count: 5),
                    spacing: 7
                ) {
                    ForEach(PetSkin.allCases) { skin in
                        let isSelected = spriteBank.activeSkin == skin
                        Button {
                            config.activeSkin = skin.rawValue
                            config.saveShellPrefsOnly()
                            spriteBank.setSkin(skin)
                            local.savedToast = "已切换为 \(skin.icon) \(skin.shortName)"
                        } label: {
                            VStack(spacing: 3) {
                                if let img = spriteBank.previewPortrait(for: skin) {
                                    Image(nsImage: img)
                                        .resizable()
                                        .interpolation(.high)
                                        .aspectRatio(contentMode: .fit)
                                        .frame(width: 56, height: 56)
                                } else {
                                    RoundedRectangle(cornerRadius: 8)
                                        .fill(Color.secondary.opacity(0.15))
                                        .frame(width: 56, height: 56)
                                        .overlay(Text(skin.icon).font(.system(size: 22)))
                                }
                                Text("\(skin.icon)\(skin.compactLabel)")
                                    .font(.system(size: 10, weight: .bold, design: .rounded))
                                    .lineLimit(1)
                                Text(skin.subtitle)
                                    .font(.system(size: 8.5))
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                            }
                            .padding(.vertical, 6)
                            .padding(.horizontal, 4)
                            .frame(maxWidth: .infinity)
                            .background(
                                isSelected ? Color.blue.opacity(0.16) : Color.primary.opacity(0.04),
                                in: RoundedRectangle(cornerRadius: 10)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 10)
                                    .stroke(isSelected ? Color.blue.opacity(0.80) : Color.primary.opacity(0.08), lineWidth: isSelected ? 1.6 : 0.8)
                            )
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            .padding(10)
            .background(Color.blue.opacity(0.05), in: RoundedRectangle(cornerRadius: 12))

            HStack {
                Text("宠物昵称").font(.subheadline).bold()
                TextField("大肥鱼", text: $config.petName)
                    .textFieldStyle(.roundedBorder)
                    .frame(width: 150)
                Spacer()
                Text("桌面尺寸：\(Int(config.petSize)) px").font(.caption)
                Slider(value: $config.petSize, in: 140...280, step: 10)
                    .frame(width: 150)
            }

            HStack {
                Text("已装载的大肥鱼 \(spriteBank.catalog.count) 组表情（点击任意卡片在桌面预览 8 秒）")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Spacer()
                Button("🎲 随机预览") {
                    spriteBank.triggerRandomExpression(durationSecs: 8.0)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }

            // 10-Category Filter Bar
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    categoryFilterPill(id: "all", label: "全部 (\(spriteBank.catalog.count))")
                    ForEach(spriteBank.categories) { cat in
                        let cnt = spriteBank.expressions(in: cat.id).count
                        categoryFilterPill(id: cat.id, label: "\(cat.icon) \(cat.name) (\(cnt))")
                    }
                }
                .padding(.vertical, 2)
            }

            // Lazy 100-Expression Thumbnail Gallery
            let visibleExprs = spriteBank.expressions(in: local.selectedExprCategory)
            ScrollView {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 94), spacing: 8)], spacing: 8) {
                    ForEach(visibleExprs) { expr in
                        let isActive = spriteBank.currentDisplayedExpressionId == expr.id
                        Button {
                            local.customMoodId = expr.id
                            spriteBank.triggerTemporaryExpression(expr.id, durationSecs: 8.0)
                        } label: {
                            VStack(spacing: 3) {
                                if let img = spriteBank.thumbnailImage(forId: expr.id) {
                                    Image(nsImage: img)
                                        .resizable()
                                        .interpolation(.high)
                                        .aspectRatio(contentMode: .fit)
                                        .frame(width: 64, height: 64)
                                } else {
                                    RoundedRectangle(cornerRadius: 8)
                                        .fill(Color.secondary.opacity(0.15))
                                        .frame(width: 64, height: 64)
                                }
                                Text(expr.display_name)
                                    .font(.system(size: 10.5, weight: .semibold, design: .rounded))
                                    .lineLimit(1)
                                Text(expr.id)
                                    .font(.system(size: 8.5, design: .monospaced))
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                            }
                            .padding(6)
                            .frame(maxWidth: .infinity)
                            .background(
                                isActive ? Color.blue.opacity(0.14) : Color.primary.opacity(0.04),
                                in: RoundedRectangle(cornerRadius: 10)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 10)
                                    .stroke(isActive ? Color.blue.opacity(0.55) : Color.clear, lineWidth: 1.2)
                            )
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.vertical, 2)
            }
            .frame(height: 250)

            // Grok CLI Sprite Re-generator (Collapsed by default so non-Grok users aren't confused)
            DisclosureGroup(isExpanded: $local.showGrokSpriteGenerator) {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Picker("目标表情槽位", selection: $local.customMoodId) {
                            ForEach(spriteBank.catalog) { expr in
                                Text("\(expr.display_name) (\(expr.id))").tag(expr.id)
                            }
                        }
                        .frame(width: 240)
                        Button("重载本地素材") {
                            spriteBank.reloadSprites()
                            local.savedToast = "已重新加载 100 组精灵图素材"
                        }
                        .buttonStyle(.bordered)
                    }
                    TextField("输入想让大肥鱼表演的新动作描述（如：戴着墨镜敲代码炫耀）", text: $local.customMoodPrompt)
                        .textFieldStyle(.roundedBorder)
                    HStack {
                        Button(local.isGeneratingSprites ? "Grok 正在绘制 4 帧精灵图..." : "调用 grok CLI 生成并抠图替换") {
                            runGrokSpriteGeneration()
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(local.isGeneratingSprites || local.customMoodPrompt.trimmingCharacters(in: .whitespaces).isEmpty)

                        if local.isGeneratingSprites {
                            ProgressView().controlSize(.small)
                        }
                    }
                    if !local.genLog.isEmpty {
                        Text(local.genLog)
                            .font(.system(size: 10, design: .monospaced))
                            .foregroundStyle(.secondary)
                            .lineLimit(3)
                    }
                }
                .padding(.top, 8)
            } label: {
                Label("进阶：用 Grok Build CLI 重绘/微调表情槽位（可选，需本机已登录 grok）", systemImage: "wand.and.stars")
                    .font(.system(size: 12.5, weight: .bold))
            }
            .padding(12)
            .background(Color.purple.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.purple.opacity(0.18), lineWidth: 1))
        }
    }

    // MARK: - Tab 2: Companionship, Proactive Chat & Autonomy

    private var physiologyAndBrowserTab: some View {
        VStack(alignment: .leading, spacing: 14) {
            // Launch at Login Card (Default ON)
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Label("开机自动启动", systemImage: "power.circle.fill")
                        .font(.headline)
                    Spacer()
                    statusBadge(
                        ok: config.launchAtLogin && config.launchAtLoginActive,
                        okText: "已开启",
                        badText: config.launchAtLogin ? "待生效" : "已关闭"
                    )
                    Button("系统登录项") {
                        config.openLoginItemsSettings()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.mini)
                }
                Toggle("登录 macOS 时自动打开大肥鱼（默认开启）", isOn: $config.launchAtLogin)
                    .onChange(of: config.launchAtLogin) { _, next in
                        config.setLaunchAtLogin(next)
                    }
                Text(config.launchAtLoginHint)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(12)
            .background(Color.orange.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.orange.opacity(0.20), lineWidth: 1))

            VStack(alignment: .leading, spacing: 10) {
                Label("陪伴与主动搭话", systemImage: "bubble.left.and.bubble.right.fill")
                    .font(.headline)
                Toggle("无聊或想你时，允许大肥鱼主动冒泡找你聊两句", isOn: $config.proactiveChatEnabled)
                Text("她会看你是不是正在疯狂敲字，等你歇口气的间隙凑过来分享小趣事或随口吐槽，不会抢走窗口焦点。")
                    .font(.caption)
                    .foregroundStyle(.secondary)

                Divider()

                HStack {
                    Text(config.bubbleAutoHideSecs <= 0
                         ? "气泡自动消失：常驻（手动关闭）"
                         : "气泡自动消失：\(Int(config.bubbleAutoHideSecs)) 秒")
                        .font(.subheadline)
                    Spacer()
                    Button("5秒") { config.bubbleAutoHideSecs = 5 }
                        .buttonStyle(.bordered).controlSize(.mini)
                    Button("10秒") { config.bubbleAutoHideSecs = 10 }
                        .buttonStyle(.bordered).controlSize(.mini)
                    Button("20秒") { config.bubbleAutoHideSecs = 20 }
                        .buttonStyle(.bordered).controlSize(.mini)
                    Button("常驻") { config.bubbleAutoHideSecs = 0 }
                        .buttonStyle(.bordered).controlSize(.mini)
                }
                Slider(value: $config.bubbleAutoHideSecs, in: 0...60, step: 1)
                Text("你发消息的回复气泡弹出后默认停留，等你开始在输入框打字或点击别处后再倒计时隐藏；她自己冒泡的动态/搭话会按此时间自动隐藏（悬停暂停，点气泡永久固定）。")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(12)
            .background(Color.blue.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.blue.opacity(0.18), lineWidth: 1))

            // macOS Desktop Perception & CUA Permissions Card
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Label("桌面感知与 CUA 操控权限", systemImage: "eye.circle.fill")
                        .font(.headline)
                    Spacer()
                    Button("刷新状态") {
                        config.refreshCredentialStatus()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
                HStack {
                    Text("辅助功能 (AXUIElement 窗口文本与按钮点击)")
                        .font(.caption)
                    Spacer()
                    statusBadge(ok: config.accessibilityGranted, okText: "已授权", badText: "未授权 (仅应用级感知)")
                    Button("去开启") { config.openAccessibilitySettings() }
                        .buttonStyle(.bordered).controlSize(.mini)
                }
                HStack {
                    Text("屏幕录制 (本地 Vision OCR 与按需窗口截图)")
                        .font(.caption)
                    Spacer()
                    statusBadge(ok: config.screenRecordingGranted, okText: "已授权", badText: "未授权")
                    Button("去开启") { config.openScreenRecordingSettings() }
                        .buttonStyle(.bordered).controlSize(.mini)
                }
                Text("未授权时她也能感知当前前台及打开的软件名，并在 CUA 遇阻或操作繁琐时自动改去 Seatbelt 沙盒写脚本跑完看结果；授权后可解锁实时窗口内容阅读与精准 UI 点击（密码/网银自动隐私遮蔽）。")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)

                Divider()

                HStack(spacing: 8) {
                    Text("👀 平时瞄一眼屏幕").font(.caption)
                    Picker("", selection: $config.screenGlanceInterval) {
                        Text("勤快 · 每 30 秒").tag(30.0)
                        Text("适中 · 每 1 分钟").tag(60.0)
                        Text("偶尔 · 每 2 分钟").tag(120.0)
                        Text("很少 · 每 5 分钟").tag(300.0)
                        Text("不看").tag(0.0)
                    }
                    .labelsHidden()
                    .frame(maxWidth: 180)
                    .onChange(of: config.screenGlanceInterval) { _, _ in
                        config.saveShellPrefsOnly()
                    }
                }
                HStack(spacing: 8) {
                    Text("🙈 不许看的应用").font(.caption)
                    TextField("例如：微信, 备忘录, com.tencent.xinWeChat（逗号分隔）", text: $config.privacyBlockedApps)
                        .textFieldStyle(.roundedBorder)
                        .font(.caption)
                        .onSubmit {
                            config.applyPrivacyBlockedApps()
                            config.saveShellPrefsOnly()
                        }
                        .onChange(of: config.privacyBlockedApps) { _, _ in
                            config.applyPrivacyBlockedApps()
                            config.saveShellPrefsOnly()
                        }
                }
                Text("截图只在画面变化时存在本机（最多 4 张，暂停隐私或退出就删），她大约每 5 分钟才真正看一眼来更新「你在干嘛」的认知；密码/网银/无痕页面、她自己的窗口和上面列出的应用会被挖掉，菜单栏「闭眼捂耳」时完全不看。")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(12)
            .background(Color.green.opacity(0.05), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.green.opacity(0.18), lineWidth: 1))

            VStack(alignment: .leading, spacing: 10) {
                Label("独立世界与自进化", systemImage: "safari.fill")
                    .font(.headline)
                Toggle("空闲时允许大肥鱼自己用无头浏览器探索外面世界（保持独立视野）", isOn: $config.idleSurfEnabled)
                HStack {
                    Text("自进化验收策略：")
                    Picker("", selection: $config.evolutionMode) {
                        Text("保守模式（改代码前弹出签字单审批）").tag("conservative")
                        Text("完全自主（测试 100% 绿灯后自动热切脑）").tag("autonomous")
                    }
                    .labelsHidden()
                }
            }
            .padding(12)
            .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 10))

            // Hidden biological clock & conversational schedule note
            VStack(alignment: .leading, spacing: 6) {
                Label("内在生物钟与排班已自然隐藏", systemImage: "clock.badge.checkmark")
                    .font(.subheadline).bold()
                Text("不用手动调作息或激素滑块啦！平时直接跟大肥鱼说「我改朝十晚七上班了」「今晚要加班两小时」或「今天放假休息」，她听懂后会自己记住并默默调整内在作息与陪伴节奏。")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(12)
            .background(Color.purple.opacity(0.05), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.purple.opacity(0.15), lineWidth: 1))
        }
    }

    private func presetPill(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 10.5, weight: .medium, design: .rounded))
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(Color.primary.opacity(0.07), in: Capsule())
        }
        .buttonStyle(.plain)
    }

    private func runOpenAiCompatTest() {
        local.isTestingOpenAi = true
        local.openaiTestResult = nil
        let base = config.openaiBaseUrl
        let key = config.openaiApiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? (ProcessInfo.processInfo.environment["PET_LLM_API_KEY"]
                ?? ProcessInfo.processInfo.environment["OPENAI_API_KEY"]
                ?? ProcessInfo.processInfo.environment["YUNWU_API_KEY"]
                ?? "")
            : config.openaiApiKey
        let model = config.openaiModel
        Task {
            let (ok, msg) = await TtsVoiceManager.testOpenAiCompatConnection(baseUrl: base, apiKey: key, model: model)
            await MainActor.run {
                local.isTestingOpenAi = false
                local.openaiTestOk = ok
                local.openaiTestResult = msg
            }
        }
    }

    // MARK: - Tab 4: DeepWood Remote Control

    private var remoteControlTab: some View {
        let rs = client.remoteStatus
        return VStack(alignment: .leading, spacing: 14) {
            GroupBox {
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("📱 DeepWood 远程控制 (remote.deepwood.cn)")
                                .font(.system(size: 13.5, weight: .bold))
                            Text("应用主动拨出 WSS 中继，无需公网 IP 或开端口；手机扫码即可随时与本机大肥鱼对话、查看状态、审批签字单，并让她通过桌面感知 (CUA) 或终端协助查看本机应用与任务。")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        Spacer()
                        remoteStatusBadge(rs)
                    }

                    HStack(spacing: 10) {
                        Toggle(isOn: Binding(
                            get: { rs.enabled },
                            set: { nextOn in
                                client.setRemoteControl(enabled: nextOn, relayOrigin: config.remoteRelayOrigin)
                            }
                        )) {
                            Text(rs.enabled ? "远程控制已开启（关闭后立即作废旧链接）" : "开启 DeepWood 远程控制")
                                .font(.system(size: 12.5, weight: .medium))
                        }
                        .toggleStyle(.switch)
                    }

                    if let err = rs.error, !err.isEmpty {
                        Text("⚠️ \(err)")
                            .font(.caption)
                            .foregroundStyle(.orange)
                    }

                    if rs.enabled, let pairUrl = rs.pairUrl, !pairUrl.isEmpty {
                        Divider()
                        HStack(alignment: .top, spacing: 14) {
                            if let qrImg = generateQrImage(from: pairUrl) {
                                Image(nsImage: qrImg)
                                    .interpolation(.none)
                                    .resizable()
                                    .frame(width: 124, height: 124)
                                    .padding(6)
                                    .background(Color.white, in: RoundedRectangle(cornerRadius: 10))
                            }
                            VStack(alignment: .leading, spacing: 8) {
                                Text("手机配对链接（切勿公开分享，含会话密钥）")
                                    .font(.caption.bold())
                                Text(pairUrl)
                                    .font(.system(size: 11, design: .monospaced))
                                    .textSelection(.enabled)
                                    .lineLimit(3)
                                    .padding(7)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 8))

                                HStack(spacing: 8) {
                                    Button("📋 复制链接") {
                                        NSPasteboard.general.clearContents()
                                        NSPasteboard.general.setString(pairUrl, forType: .string)
                                        local.savedToast = "已复制 DeepWood 配对链接！"
                                    }
                                    .buttonStyle(.borderedProminent)
                                    .controlSize(.small)

                                    Button("🌐 浏览器打开") {
                                        if let url = URL(string: pairUrl) {
                                            NSWorkspace.shared.open(url)
                                        }
                                    }
                                    .controlSize(.small)

                                    Button("🔄 更换新链接") {
                                        client.rotateRemoteRoom()
                                        local.savedToast = "已重置房间并生成新链接，旧链接已作废"
                                    }
                                    .controlSize(.small)
                                }
                            }
                        }
                    }

                    Divider()

                    HStack(spacing: 10) {
                        Text("中继地址")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .frame(width: 68, alignment: .leading)
                        TextField("https://remote.deepwood.cn", text: $config.remoteRelayOrigin)
                            .textFieldStyle(.roundedBorder)
                            .font(.system(size: 12, design: .monospaced))
                    }
                }
                .padding(6)
            }

            VStack(alignment: .leading, spacing: 6) {
                Label("通过桌面感知 (CUA) 与终端通用协作", systemImage: "macwindow.and.cursorarrow")
                    .font(.subheadline).bold()
                Text("大肥鱼无需绑定任何外部 Agent 插件或安装全局 Hooks。无论在电脑还是手机远程对话中，直接告诉她想查看什么软件、窗口或命令行进程，她都会按需调用本机桌面感知 (CUA) 或终端为你查看与协助（高危命令会自动弹签字单确认）。")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.blue.opacity(0.05), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.blue.opacity(0.15), lineWidth: 1))
        }
    }

    private func remoteStatusBadge(_ rs: RemoteStatusState) -> some View {
        let (ok, label): (Bool, String) = {
            switch rs.status {
            case "paired": return (true, "手机已在线")
            case "ready": return (true, "待扫码配对")
            case "connecting": return (false, "连接中…")
            case "error": return (false, "连接异常")
            default: return (false, "已关闭")
            }
        }()
        return statusBadge(ok: ok, okText: label, badText: label)
    }

    private func generateQrImage(from text: String) -> NSImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.setValue(Data(text.utf8), forKey: "inputMessage")
        filter.setValue("M", forKey: "inputCorrectionLevel")
        guard let output = filter.outputImage else { return nil }
        let scaled = output.transformed(by: CGAffineTransform(scaleX: 8, y: 8))
        let ctx = CIContext()
        guard let cgImg = ctx.createCGImage(scaled, from: scaled.extent) else { return nil }
        return NSImage(cgImage: cgImg, size: NSSize(width: 124, height: 124))
    }

    private func categoryFilterPill(id: String, label: String) -> some View {
        let selected = local.selectedExprCategory == id
        return Button {
            local.selectedExprCategory = id
        } label: {
            Text(label)
                .font(.system(size: 11, weight: selected ? .bold : .medium, design: .rounded))
                .padding(.horizontal, 9)
                .padding(.vertical, 4)
                .background(
                    selected ? Color.blue.opacity(0.85) : Color.primary.opacity(0.06),
                    in: Capsule()
                )
                .foregroundStyle(selected ? .white : .primary)
        }
        .buttonStyle(.plain)
    }

    private func statusBadge(ok: Bool, okText: String, badText: String) -> some View {
        Text(ok ? "● \(okText)" : "○ \(badText)")
            .font(.caption2).bold()
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background((ok ? Color.green : Color.orange).opacity(0.18), in: Capsule())
            .foregroundStyle(ok ? .green : .orange)
    }

    private func compactProviderPill(name: String, ready: Bool) -> some View {
        Text(ready ? "● \(name)" : "○ \(name)")
            .font(.system(size: 10, weight: .semibold, design: .rounded))
            .padding(.horizontal, 7)
            .padding(.vertical, 2.5)
            .background((ready ? Color.green : Color.secondary).opacity(0.14), in: Capsule())
            .foregroundStyle(ready ? Color.green : Color.secondary)
    }

    private func saveAndApply() {
        config.saveAll(markOnboardingComplete: true)
        client.sendCommand(["action": "reload_config"])
        spriteBank.triggerTemporaryEmotion(.eating_happy, durationSecs: 3.5)
        local.savedToast = "已保存并热重载到内核！"
        if isOnboarding {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {
                onDismiss()
            }
        }
    }

    private func runGrokSpriteGeneration() {
        let mood = local.customMoodId
        let desc = local.customMoodPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !desc.isEmpty else { return }
        local.isGeneratingSprites = true
        local.genLog = "正在调用 grok CLI 生成 \(mood) 2x2 绿幕精灵图..."

        let customDir = config.customSpritesDir.path
        DispatchQueue.global(qos: .userInitiated).async {
            let rawCandidates: [String?] = [
                Bundle.main.resourceURL?.appendingPathComponent("generate-dafeiyu-sprites.sh").path,
                FileManager.default.currentDirectoryPath + "/scripts/generate-dafeiyu-sprites.sh",
                ProcessInfo.processInfo.environment["PET_REPO_ROOT"].map { $0 + "/scripts/generate-dafeiyu-sprites.sh" }
            ]
            let candidates: [String] = rawCandidates.compactMap { $0 }
            guard let scriptPath = candidates.first(where: { FileManager.default.isExecutableFile(atPath: $0) }) else {
                Task { @MainActor in
                    local.isGeneratingSprites = false
                    local.genLog = "未找到 generate-dafeiyu-sprites.sh 脚本。"
                }
                return
            }

            let proc = Process()
            proc.executableURL = URL(fileURLWithPath: "/bin/bash")
            proc.arguments = [scriptPath, mood, desc, customDir]
            var env = ProcessInfo.processInfo.environment
            env["PATH"] = "\(NSHomeDirectory())/.local/bin:/opt/homebrew/bin:/opt/miniconda3/bin:/usr/local/bin:/usr/bin:/bin"
            proc.environment = env
            let pipe = Pipe()
            proc.standardOutput = pipe
            proc.standardError = pipe

            do {
                try proc.run()
                proc.waitUntilExit()
                let data = pipe.fileHandleForReading.readDataToEndOfFile()
                let output = String(data: data, encoding: .utf8) ?? ""
                Task { @MainActor in
                    local.isGeneratingSprites = false
                    if proc.terminationStatus == 0 {
                        spriteBank.reloadSprites()
                        spriteBank.triggerTemporaryExpression(mood, durationSecs: 8.0)
                        local.genLog = "生成并抠图完成！已在桌面切换预览。"
                    } else {
                        local.genLog = "生成失败：\(output.suffix(220))"
                    }
                }
            } catch {
                Task { @MainActor in
                    local.isGeneratingSprites = false
                    local.genLog = "启动 grok 失败：\(error.localizedDescription)"
                }
            }
        }
    }
}
