import SwiftUI

@MainActor
final class EmotionBubbleLocalState: ObservableObject {
    @Published var inputText: String = ""
    @Published var activeModel: String = "auto"
}

/// Interactive HUD + Chat Bubble + Physiological Gauges + Built-in Headless Browser Live Strip + Feeding Tray.
struct EmotionBubbleView: View {
    @ObservedObject var client: StemUdsClient
    @ObservedObject var config: ConfigManager
    @ObservedObject var spriteBank: SpriteBank
    @Binding var isExpanded: Bool
    @ObservedObject var localState: EmotionBubbleLocalState
    var onOpenSettings: () -> Void

    var body: some View {
        VStack(spacing: 10) {
            // Header + Connection Status + Settings Trigger
            HStack {
                Circle()
                    .fill(client.connected ? Color.green : Color.orange)
                    .frame(width: 8, height: 8)
                Text("\(config.petName) · \(client.snapshot.lifecycle_phase)")
                    .font(.system(size: 13, weight: .bold, design: .rounded))
                Spacer()
                Text("周期: \(client.snapshot.hormone_phase)")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                Button {
                    onOpenSettings()
                } label: {
                    Image(systemName: "gearshape.fill")
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .help("打开设置与 Grok / OpenCode 账号配置")
                Button {
                    withAnimation { isExpanded = false }
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
            }

            // Live Blood-State Gauges
            HStack(spacing: 8) {
                MetricPill(
                    label: "ATP 体力",
                    value: client.snapshot.stamina / max(1, client.snapshot.stamina_cap),
                    text: String(format: "%.0f/%.0f", client.snapshot.stamina, client.snapshot.stamina_cap),
                    color: .mint
                )
                MetricPill(
                    label: "困意",
                    value: client.snapshot.sleep_drive,
                    text: "\(Int(client.snapshot.sleep_drive * 100))%",
                    color: .indigo
                )
                MetricPill(
                    label: "皮质醇",
                    value: client.snapshot.cortisol_stress,
                    text: "\(Int(client.snapshot.cortisol_stress * 100))%",
                    color: .orange
                )
                MetricPill(
                    label: "好奇心",
                    value: client.snapshot.curiosity_drive,
                    text: "\(Int(client.snapshot.curiosity_drive * 100))%",
                    color: .cyan
                )
            }

            // Somatic Tags Strip
            if !client.snapshot.somatic_tags.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        Text("预算 \(client.snapshot.max_react_steps) 步")
                            .font(.caption2)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(Color.blue.opacity(0.18), in: Capsule())
                        ForEach(client.snapshot.somatic_tags, id: \.self) { tag in
                            Text(tag)
                                .font(.caption2)
                                .padding(.horizontal, 7)
                                .padding(.vertical, 2)
                                .background(Color.secondary.opacity(0.16), in: Capsule())
                        }
                    }
                }
            }

            // Live Model Switcher (Auto / Grok 4.7 / OpenCode DeepSeek V4.1 Flash)
            HStack(spacing: 6) {
                Image(systemName: "cpu")
                    .font(.caption2)
                    .foregroundStyle(.purple)
                Text("大脑:")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                Picker("", selection: $localState.activeModel) {
                    Text("自动").tag("auto")
                    Text("Grok 4.7").tag("grok-cli")
                    Text("DeepSeek V4.1 Flash").tag("opencode-go")
                }
                .pickerStyle(.segmented)
                .controlSize(.mini)
                .onChange(of: localState.activeModel) { _, newValue in
                    config.llmProvider = newValue
                    client.sendCommand([
                        "action": "switch_llm_provider",
                        "provider": newValue
                    ])
                }
            }

            // Built-in Silent Headless Browser Live Strip
            HStack(spacing: 6) {
                Image(systemName: client.surfing.active ? "globe.badge.chevron.backward" : "safari")
                    .foregroundStyle(.cyan)
                VStack(alignment: .leading, spacing: 1) {
                    Text(client.surfing.active
                         ? "无头浏览器静默冲浪中: \(client.surfing.currentUrl ?? "")"
                         : (client.surfing.paused ? "后台冲浪已挂起（等你忙完续看）" : (client.surfing.summary ?? "内置无头浏览器待命中")))
                        .font(.caption2)
                        .lineLimit(1)
                }
                Spacer()
                Button("去冲浪") {
                    spriteBank.triggerTemporaryEmotion(.surfing_idle, durationSecs: 8.0)
                    client.sendCommand(["action": "trigger_silent_surf"])
                }
                .font(.caption2)
                .buttonStyle(.bordered)
                .controlSize(.mini)
            }
            .padding(6)
            .background(Color.cyan.opacity(0.10), in: RoundedRectangle(cornerRadius: 8))

            // Stem / Evolution notice banner
            if let notice = client.lastNotice {
                Text(notice)
                    .font(.caption2)
                    .foregroundStyle(.purple)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .lineLimit(2)
            }

            // Chat History
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 8) {
                        ForEach(client.messages) { msg in
                            VStack(alignment: msg.isUser ? .trailing : .leading, spacing: 2) {
                                Text(msg.text)
                                    .font(.system(size: 12))
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 6)
                                    .background(
                                        msg.isUser ? Color.accentColor.opacity(0.85) : Color.primary.opacity(0.08),
                                        in: RoundedRectangle(cornerRadius: 10)
                                    )
                                    .foregroundStyle(msg.isUser ? .white : .primary)
                                if !msg.toolTrace.isEmpty {
                                    Text("⚙ \(msg.toolTrace.joined(separator: " · "))")
                                        .font(.system(size: 9, design: .monospaced))
                                        .foregroundStyle(.secondary)
                                }
                            }
                            .frame(maxWidth: .infinity, alignment: msg.isUser ? .trailing : .leading)
                            .id(msg.id)
                        }
                    }
                    .padding(.vertical, 2)
                }
                .frame(height: 170)
                .onChange(of: client.messages.count) { _, _ in
                    if let last = client.messages.last {
                        proxy.scrollTo(last.id, anchor: .bottom)
                    }
                }
            }

            // Quick Feed & Physiological Controls
            HStack(spacing: 5) {
                Button("🍚白米饭") { feed("white_rice") }
                Button("☕美式") { feed("americano_coffee") }
                Button("🍫热可可") { feed("hot_cocoa") }
                Button("🩹暖贴") { feed("heat_patch") }
                Spacer()
                Button(client.snapshot.lifecycle_phase.contains("Consolidating") || client.snapshot.lifecycle_phase.contains("Rem") ? "叫醒" : "午睡") {
                    if client.snapshot.lifecycle_phase == "ActiveWork" || client.snapshot.lifecycle_phase == "IdleBored" {
                        client.sendCommand(["action": "trigger_sleep"])
                    } else {
                        client.sendCommand(["action": "trigger_wake"])
                    }
                }
                Button("加班+1h") { client.sendOvertime(hours: 1) }
            }
            .font(.caption2)
            .buttonStyle(.bordered)
            .controlSize(.mini)

            // Input Field
            HStack(spacing: 6) {
                TextField("和大肥鱼对话、贴网址让它静默浏览，或输入「记住...」", text: $localState.inputText)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 12))
                    .onSubmit { sendCurrentInput() }
                Button("发送") { sendCurrentInput() }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                    .disabled(localState.inputText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(12)
        .frame(width: 400)
        .background(.ultraThickMaterial, in: RoundedRectangle(cornerRadius: 16))
        .overlay(
            RoundedRectangle(cornerRadius: 16)
                .stroke(Color.white.opacity(0.24), lineWidth: 1)
        )
        .shadow(color: .black.opacity(0.28), radius: 14, y: 6)
    }

    private func feed(_ item: String) {
        spriteBank.triggerTemporaryEmotion(.eating_happy, durationSecs: 6.0)
        client.sendConsumable(item)
    }

    private func sendCurrentInput() {
        let trimmed = localState.inputText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        localState.inputText = ""
        client.sendUserPrompt(trimmed)
    }
}

private struct MetricPill: View {
    let label: String
    let value: Double
    let text: String
    let color: Color

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(label).font(.system(size: 9))
                Spacer()
                Text(text).font(.system(size: 9, weight: .semibold, design: .monospaced))
            }
            GeometryReader { geo in
                ZStack(alignment: .leading) {
                    Capsule().fill(Color.primary.opacity(0.10))
                    Capsule()
                        .fill(color)
                        .frame(width: geo.size.width * max(0.02, min(1.0, value)))
                }
            }
            .frame(height: 5)
        }
        .padding(5)
        .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 7))
    }
}
