import SwiftUI

@MainActor
final class EmotionBubbleLocalState: ObservableObject {
    @Published var inputText: String = ""
    @Published var pendingImages: [String] = []
    @Published var showExtrasDrawer: Bool = false
    @Published var showHistory: Bool = false
}

/// Ultra-Clean, Spotlight-Inspired Minimal Frosted-Glass Input Capsule.
/// All telemetry/status/feeding parameters stay cleanly tucked away unless the user taps `⋯`!
struct EmotionBubbleView: View {
    @ObservedObject var client: StemUdsClient
    @ObservedObject var config: ConfigManager
    @ObservedObject var spriteBank: SpriteBank
    @Binding var isExpanded: Bool
    @ObservedObject var localState: EmotionBubbleLocalState
    var onOpenSettings: () -> Void
    var onOpenShop: () -> Void = {}
    var onOpenEndocrine: () -> Void = {}

    var body: some View {
        VStack(alignment: .trailing, spacing: 8) {
            // Optional collapsible mini drawer (hidden by default!)
            if localState.showExtrasDrawer {
                compactExtrasDrawer
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }

            // Pasted / attached image preview thumbnails right above the input capsule
            if !localState.pendingImages.isEmpty {
                PendingImageAttachmentStrip(imagePaths: localState.pendingImages) { path in
                    localState.pendingImages.removeAll { $0 == path }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .frame(width: 320, alignment: .leading)
                .background(.ultraThickMaterial, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .stroke(Color.blue.opacity(0.28), lineWidth: 0.9)
                )
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }

            // Primary Minimal Frosted-Glass Pill Input Bar
            HStack(spacing: 8) {
                Button {
                    withAnimation(.spring(response: 0.26, dampingFraction: 0.82)) {
                        localState.showExtrasDrawer.toggle()
                    }
                } label: {
                    Image(systemName: localState.showExtrasDrawer ? "chevron.down.circle.fill" : "ellipsis.circle")
                        .font(.system(size: 16, weight: .medium))
                        .foregroundStyle(localState.showExtrasDrawer ? Color.blue : Color.secondary)
                }
                .buttonStyle(.plain)
                .help("展开/收起生理状态与快捷投喂")

                TextField("跟\(config.petName)说点什么，支持 ⌘V 贴图…", text: $localState.inputText)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13, weight: .regular, design: .rounded))
                    .onSubmit { sendCurrentInput() }
                    .onChange(of: localState.inputText) { _, newValue in
                        if !newValue.isEmpty {
                            client.armBubbleAutoHideCountdown(reason: "typing")
                        }
                    }

                Button {
                    attachOrPasteImage()
                } label: {
                    Image(systemName: localState.pendingImages.isEmpty ? "photo.badge.plus" : "photo.stack.fill")
                        .font(.system(size: 14, weight: .medium))
                        .foregroundStyle(localState.pendingImages.isEmpty ? Color.secondary : Color.blue)
                }
                .buttonStyle(.plain)
                .help("粘贴剪贴板图片（⌘V）或选择本地图片")

                Button(action: sendCurrentInput) {
                    Image(systemName: "arrow.up")
                        .font(.system(size: 12, weight: .bold))
                        .foregroundStyle(.white)
                        .frame(width: 26, height: 26)
                        .background(
                            canSend
                                ? LinearGradient(
                                    colors: [Color(red: 0.22, green: 0.56, blue: 0.98), Color(red: 0.34, green: 0.44, blue: 0.96)],
                                    startPoint: .topLeading,
                                    endPoint: .bottomTrailing
                                )
                                : LinearGradient(
                                    colors: [Color.secondary.opacity(0.30), Color.secondary.opacity(0.30)],
                                    startPoint: .topLeading,
                                    endPoint: .bottomTrailing
                                ),
                            in: Circle()
                        )
                }
                .buttonStyle(.plain)
                .disabled(!canSend)
            }
            .padding(.leading, 12)
            .padding(.trailing, 8)
            .padding(.vertical, 8)
            .frame(width: 320)
            .background(.ultraThickMaterial, in: Capsule())
            .overlay(
                Capsule()
                    .stroke(
                        LinearGradient(
                            colors: [Color.white.opacity(0.55), Color.blue.opacity(0.35)],
                            startPoint: .topLeading,
                            endPoint: .bottomTrailing
                        ),
                        lineWidth: 1.0
                    )
            )
            .shadow(color: Color.black.opacity(0.18), radius: 16, y: 6)
        }
    }

    private var canSend: Bool {
        !localState.inputText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !localState.pendingImages.isEmpty
    }

    // MARK: - Optional Compact Drawer (Only Shown When Clicking `⋯`)

    private var compactExtrasDrawer: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Circle()
                    .fill(client.connected ? Color.green : Color.orange)
                    .frame(width: 7, height: 7)
                Text("ATP \(Int(client.snapshot.stamina))/\(Int(client.snapshot.stamina_cap))")
                    .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                Text("❤️ \(Int(client.snapshot.heart_rate_bpm.rounded()))")
                    .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                    .foregroundStyle(.pink)
                Text("🐚 \(client.snapshot.shell_coins)")
                    .font(.system(size: 10.5, weight: .bold, design: .monospaced))
                    .foregroundStyle(.orange)
                Text("· \(client.snapshot.sleep_stage)")
                    .font(.system(size: 10.5))
                    .foregroundStyle(.secondary)
                Spacer()
                Button {
                    withAnimation { localState.showHistory.toggle() }
                } label: {
                    Image(systemName: "clock.arrow.circlepath")
                        .font(.system(size: 12))
                        .foregroundStyle(localState.showHistory ? .blue : .secondary)
                }
                .buttonStyle(.plain)
                .help("查看最近对话记录")

                Button(action: onOpenSettings) {
                    Image(systemName: "gearshape")
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .help("设置与账号")
            }

            // Compact quick actions (pure allowance shop — no free feeding!)
            HStack(spacing: 6) {
                miniActionPill("🐚 小卖部 (\(client.snapshot.shell_coins))") { onOpenShop() }
                miniActionPill("📈 激素心跳") { onOpenEndocrine() }
                miniActionPill("🌐 冲浪") {
                    spriteBank.triggerTemporaryEmotion(.surfing_idle, durationSecs: 8.0)
                    client.sendCommand(["action": "trigger_silent_surf"])
                }
            }

            // Optional recent chat log
            if localState.showHistory && !client.messages.isEmpty {
                Divider()
                ScrollView {
                    VStack(alignment: .leading, spacing: 5) {
                        ForEach(client.messages.suffix(8)) { msg in
                            HStack(alignment: .top, spacing: 6) {
                                Text(msg.isUser ? "我:" : "🐟:")
                                    .font(.system(size: 10.5, weight: .bold))
                                    .foregroundStyle(msg.isUser ? .blue : .cyan)
                                Text(msg.text)
                                    .font(.system(size: 11))
                                    .foregroundStyle(.primary)
                                    .lineLimit(3)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                }
                .frame(maxHeight: 120)
            }
        }
        .padding(10)
        .frame(width: 320)
        .background(.ultraThickMaterial, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.white.opacity(0.32), lineWidth: 0.8)
        )
        .shadow(color: Color.black.opacity(0.14), radius: 12, y: 4)
    }

    private func miniActionPill(_ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label)
                .font(.system(size: 11, weight: .medium, design: .rounded))
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(Color.primary.opacity(0.06), in: Capsule())
        }
        .buttonStyle(.plain)
    }

    private func feed(_ item: String) {
        let expr: String
        switch item {
        case "white_rice", "rice": expr = "food_rice_bowl"
        case "americano_coffee", "coffee": expr = "food_coffee"
        case "hot_cocoa": expr = "food_cocoa"
        case "heat_patch": expr = "stress_heatpatch"
        case "snack": expr = "food_cookie"
        default: expr = "food_rice_chomp"
        }
        spriteBank.triggerTemporaryExpression(expr, durationSecs: 6.5)
        client.sendConsumable(item)
    }

    private func attachOrPasteImage() {
        let paths: [String]
        if ClipboardImageHelper.clipboardHasImage() {
            paths = ClipboardImageHelper.saveClipboardImages(petHome: config.petHome)
        } else {
            paths = ClipboardImageHelper.pickImagesViaOpenPanel(petHome: config.petHome)
        }
        guard !paths.isEmpty else { return }
        for p in paths where !localState.pendingImages.contains(p) {
            localState.pendingImages.append(p)
        }
        client.armBubbleAutoHideCountdown(reason: "image_attached")
    }

    private func sendCurrentInput() {
        let trimmed = localState.inputText.trimmingCharacters(in: .whitespacesAndNewlines)
        let imgs = localState.pendingImages
        guard !trimmed.isEmpty || !imgs.isEmpty else { return }
        localState.inputText = ""
        localState.pendingImages = []
        localState.showExtrasDrawer = false
        client.sendUserPrompt(trimmed, imagePaths: imgs)
    }
}
