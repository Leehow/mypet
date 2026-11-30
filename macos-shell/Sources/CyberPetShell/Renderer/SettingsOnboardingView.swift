import AppKit
import SwiftUI

@MainActor
final class SettingsLocalState: ObservableObject {
    @Published var selectedTab: Int = 0
    @Published var showApiKey: Bool = false
    @Published var savedToast: String?
    @Published var customMoodId: String = "active_happy"
    @Published var customMoodPrompt: String = ""
    @Published var isGeneratingSprites: Bool = false
    @Published var genLog: String = ""
}

/// First-Launch Onboarding & Right-Click Settings Window:
/// Lets the user log in to Grok CLI (`grok login`), configure OpenCode Go (`OPENCODE_GO_API_KEY`),
/// preview all 8 DaFeiYu emotion animations, generate new animations with Grok CLI, and tune schedule/hormones.
struct SettingsOnboardingView: View {
    @ObservedObject var config: ConfigManager
    @ObservedObject var client: StemUdsClient
    @ObservedObject var spriteBank: SpriteBank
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
                         ? "首次启动请配置 Grok CLI 登录或 OpenCode Go API Key（也可先体验离线模式，随时右键大肥鱼再修改）。"
                         : "修改后立即热重载到 Rust 内核，无需重启大肥鱼。")
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                }
                Spacer()
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 14)
            .background(Color.blue.opacity(0.08))

            // Section Switcher
            Picker("", selection: $local.selectedTab) {
                Text("模型与账号登录").tag(0)
                Text("形象与情绪动画").tag(1)
                Text("作息与无头浏览器").tag(2)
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
                        spritesWorkshopTab
                    } else {
                        physiologyAndBrowserTab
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
        .frame(width: 560, height: 540)
        .onAppear {
            config.refreshCredentialStatus()
        }
    }

    // MARK: - Tab 0: Grok CLI & OpenCode Go Key Setup

    private var modelAccountsTab: some View {
        VStack(alignment: .leading, spacing: 14) {
            // Active Default Provider
            VStack(alignment: .leading, spacing: 6) {
                Text("默认大脑引擎").font(.headline)
                Picker("默认思考引擎", selection: $config.llmProvider) {
                    Text("自动双模（推荐：疲惫用 Flash，清醒用 Grok）").tag("auto")
                    Text("Grok 4.7 (grok-cli)").tag("grok-cli")
                    Text("DeepSeek V4.1 Flash (opencode-go)").tag("opencode-go")
                    Text("本地离线仿生模式").tag("offline")
                }
                .labelsHidden()
            }
            .padding(12)
            .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 10))

            // Grok CLI Login Card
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

            // OpenCode Go Key Card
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

            // TypeSafe Jev System-1 Reflex Card
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Label("TypeSafe Jev System-1 (`jev-1.13.0`)", systemImage: "brain.head.profile")
                        .font(.system(size: 13.5, weight: .bold))
                    Spacer()
                    let ready = !config.jevApiKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || config.jevEnvPresent
                    statusBadge(
                        ok: ready,
                        okText: config.jevEnvPresent && config.jevApiKey.isEmpty ? "已从环境变量读取" : "Key 已配置 (~0.3s 反射)",
                        badText: "可选（未填则用本地启发式）"
                    )
                }
                Text("约 0.3 秒超快并行反射分类：负责秒切情绪表情、区分闲聊(Flash)/深思考(Grok)、检测防附和风险及自主闲逛决策（约 $0.042/MTok）。")
                    .font(.caption)
                    .foregroundStyle(.secondary)

                HStack(spacing: 6) {
                    if local.showApiKey {
                        TextField("粘贴 JEV_API_KEY (可选)...", text: $config.jevApiKey)
                            .textFieldStyle(.roundedBorder)
                    } else {
                        SecureField("粘贴 JEV_API_KEY (可选)...", text: $config.jevApiKey)
                            .textFieldStyle(.roundedBorder)
                    }
                    TextField("jev-1.13.0", text: $config.jevModel)
                        .textFieldStyle(.roundedBorder)
                        .frame(width: 110)
                }
            }
            .padding(12)
            .background(Color.purple.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.purple.opacity(0.20), lineWidth: 1))
        }
    }

    // MARK: - Tab 1: DaFeiYu Sprites & Grok Animation Generator

    private var spritesWorkshopTab: some View {
        VStack(alignment: .leading, spacing: 14) {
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

            Text("已装载的大肥鱼 8 组情绪动画（点击任意卡片在桌面实时预览 6 秒）")
                .font(.caption)
                .foregroundStyle(.secondary)

            LazyVGrid(columns: [GridItem(.adaptive(minimum: 115), spacing: 10)], spacing: 10) {
                ForEach(PetEmotion.allCases) { emotion in
                    let hasImg = spriteBank.primaryByEmotion[emotion] != nil
                    Button {
                        spriteBank.triggerTemporaryEmotion(emotion, durationSecs: 6.0)
                    } label: {
                        VStack(spacing: 4) {
                            if let img = spriteBank.sprite(for: emotion)?.image {
                                Image(nsImage: img)
                                    .resizable()
                                    .interpolation(.high)
                                    .aspectRatio(contentMode: .fit)
                                    .frame(width: 72, height: 72)
                            } else {
                                RoundedRectangle(cornerRadius: 8)
                                    .fill(Color.secondary.opacity(0.15))
                                    .frame(width: 72, height: 72)
                            }
                            Text(emotion.displayName)
                                .font(.caption2).bold()
                            Text(hasImg ? "60Hz 实时动画" : "待生成")
                                .font(.system(size: 9))
                                .foregroundStyle(.secondary)
                        }
                        .padding(8)
                        .frame(maxWidth: .infinity)
                        .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 10))
                    }
                    .buttonStyle(.plain)
                }
            }

            // Grok CLI Sprite Re-generator
            VStack(alignment: .leading, spacing: 8) {
                Label("用 Grok Build CLI 重绘/生成新情绪动画", systemImage: "wand.and.stars")
                    .font(.system(size: 13, weight: .bold))
                HStack {
                    Picker("目标情绪槽位", selection: $local.customMoodId) {
                        ForEach(PetEmotion.allCases) { emo in
                            Text("\(emo.displayName) (\(emo.rawValue))").tag(emo.rawValue)
                        }
                    }
                    .frame(width: 230)
                    Button("重载本地素材") {
                        spriteBank.reloadSprites()
                        local.savedToast = "已重新加载精灵图素材"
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
            .padding(12)
            .background(Color.purple.opacity(0.06), in: RoundedRectangle(cornerRadius: 10))
        }
    }

    // MARK: - Tab 2: Duty Roster, Hormone Cycle & Silent Headless Browser

    private var physiologyAndBrowserTab: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 8) {
                Text("在岗排班表（工作日）").font(.headline)
                HStack {
                    Text("上班时间:")
                    Stepper("\(config.dutyStartHour) 时", value: $config.dutyStartHour, in: 0...23)
                    Stepper("\(config.dutyStartMinute) 分", value: $config.dutyStartMinute, in: 0...59, step: 15)
                }
                HStack {
                    Text("下班时间:")
                    Stepper("\(config.dutyEndHour) 时", value: $config.dutyEndHour, in: 0...23)
                    Stepper("\(config.dutyEndMinute) 分", value: $config.dutyEndMinute, in: 0...59, step: 15)
                }
            }
            .padding(12)
            .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 10))

            VStack(alignment: .leading, spacing: 8) {
                Toggle("启用生理激素周期曲线（影响体力上限、脾气与体感标签）", isOn: $config.hormoneEnabled)
                if config.hormoneEnabled {
                    HStack {
                        Text("当前周期日：第 \(config.hormoneDay) 天 / 28 天")
                        Slider(value: Binding(
                            get: { Double(config.hormoneDay) },
                            set: { config.hormoneDay = Int($0) }
                        ), in: 1...28, step: 1)
                    }
                }
            }
            .padding(12)
            .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 10))

            VStack(alignment: .leading, spacing: 8) {
                Toggle("无聊时允许大肥鱼启动内置无头浏览器静默上网冲浪", isOn: $config.idleSurfEnabled)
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
        }
    }

    private func statusBadge(ok: Bool, okText: String, badText: String) -> some View {
        Text(ok ? "● \(okText)" : "○ \(badText)")
            .font(.caption2).bold()
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background((ok ? Color.green : Color.orange).opacity(0.18), in: Capsule())
            .foregroundStyle(ok ? .green : .orange)
    }

    private func saveAndApply() {
        config.saveAll(markOnboardingComplete: true)
        client.sendCommand(["action": "reload_config"])
        client.sendCommand(["action": "set_hormone_day", "day": config.hormoneDay])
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
                NSHomeDirectory() + "/leehow/code2/mypet/scripts/generate-dafeiyu-sprites.sh"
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
                        if let emo = PetEmotion(rawValue: mood) {
                            spriteBank.triggerTemporaryEmotion(emo, durationSecs: 8.0)
                        }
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
