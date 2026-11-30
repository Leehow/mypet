import SwiftUI
import UniformTypeIdentifiers

@MainActor
final class PetAvatarLocalState: ObservableObject {
    @Published var isDropTargeted = false
    @Published var heartPulse: Double = 0
    var lastDragTranslation: CGSize = .zero
}

/// 120Hz Animated DaFeiYu (大肥鱼) Sprite Renderer:
/// - Renders Grok-generated multi-frame transparent PNG emotions synced with `ModulatorSnapshot`
/// - Adds silky 120Hz breathing, floating dream bob, and joyful bounce spring physics
/// - Captures left-click (toggle HUD), double-click (pet), drag (move), file drop (Drag-to-Grant),
///   and right-click (native Settings & Controls context menu!)
struct PetAvatarView: View {
    @ObservedObject var client: StemUdsClient
    @ObservedObject var config: ConfigManager
    @ObservedObject var spriteBank: SpriteBank
    @Binding var isExpanded: Bool
    @ObservedObject var localState: PetAvatarLocalState
    var onDragWindowDelta: (CGSize) -> Void
    var onOpenSettings: () -> Void
    var onQuitApp: () -> Void

    var body: some View {
        let petSize = CGFloat(config.petSize)

        TimelineView(.animation(minimumInterval: 1.0 / 120.0)) { timeline in
            let t = timeline.date.timeIntervalSinceReferenceDate
            let emotion = resolveActiveEmotion()
            let (frame, frameIdx) = spriteBank.currentFrame(for: emotion, at: t)

            let _ = syncDisplayedFrame(emotion: emotion, frameIdx: frameIdx)

            // 120Hz micro-physics tailored to current physiological state
            let breatheSpeed: Double = (emotion == .sleeping_nrem) ? 1.5 : (emotion == .eating_happy ? 5.2 : 2.6)
            let breatheAmp: CGFloat = (emotion == .sleeping_nrem) ? 0.015 : (emotion == .eating_happy ? 0.035 : 0.020)
            let scaleY = 1.0 + sin(t * breatheSpeed) * breatheAmp
            let scaleX = 1.0 - sin(t * breatheSpeed) * (breatheAmp * 0.55)
            let floatY: CGFloat = (emotion == .dreaming_rem)
                ? CGFloat(sin(t * 2.1) * 7.5)
                : (emotion == .eating_happy ? CGFloat(-abs(sin(t * 5.0)) * 5.0) : 0.0)

            ZStack(alignment: .top) {
                // Animated DaFeiYu Sprite
                Group {
                    if let nsImage = frame?.image {
                        Image(nsImage: nsImage)
                            .resizable()
                            .interpolation(.high)
                            .aspectRatio(contentMode: .fit)
                            .frame(width: petSize, height: petSize)
                            .scaleEffect(x: scaleX, y: scaleY, anchor: .bottom)
                            .offset(y: floatY)
                            .shadow(
                                color: localState.isDropTargeted ? Color.green.opacity(0.65) : Color.blue.opacity(0.20),
                                radius: localState.isDropTargeted ? 14 : 6,
                                y: 3
                            )
                    } else {
                        Circle()
                            .fill(Color.blue.opacity(0.75))
                            .frame(width: petSize * 0.6, height: petSize * 0.6)
                            .overlay(Text("大肥鱼").foregroundStyle(.white).bold())
                    }
                }
                .frame(width: petSize, height: petSize)

                // Subtle floating mood pill or petting heart
                VStack(spacing: 4) {
                    if localState.isDropTargeted {
                        Text("📂 松手即只读投喂给大肥鱼")
                            .font(.system(size: 10.5, weight: .bold, design: .rounded))
                            .padding(.horizontal, 9)
                            .padding(.vertical, 3)
                            .background(Color.green.opacity(0.88), in: Capsule())
                            .foregroundStyle(.white)
                    } else if localState.heartPulse > 0 {
                        Text("♥ 贴贴大肥鱼!")
                            .font(.system(size: 11, weight: .bold, design: .rounded))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(Color.pink.opacity(0.85), in: Capsule())
                            .foregroundStyle(.white)
                    } else if let badge = emotion.badgeText {
                        Text(badge)
                            .font(.system(size: 10, weight: .semibold, design: .rounded))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(.ultraThinMaterial, in: Capsule())
                            .foregroundStyle(badgeColor(for: emotion))
                    }
                    Spacer()
                }
                .frame(width: petSize, height: petSize)
                .allowsHitTesting(false)
            }
            .frame(width: petSize, height: petSize)
            .contentShape(Rectangle())
            .onTapGesture(count: 2) {
                client.sendPetted(intensity: 1.0)
                spriteBank.triggerTemporaryEmotion(.eating_happy, durationSecs: 3.0)
                withAnimation(.spring()) { localState.heartPulse += 1 }
                DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) {
                    withAnimation { localState.heartPulse = 0 }
                }
            }
            .onTapGesture(count: 1) {
                withAnimation(.spring(response: 0.30, dampingFraction: 0.82)) {
                    isExpanded.toggle()
                }
            }
            .gesture(
                DragGesture(minimumDistance: 5)
                    .onChanged { value in
                        let dx = value.translation.width - localState.lastDragTranslation.width
                        let dy = value.translation.height - localState.lastDragTranslation.height
                        localState.lastDragTranslation = value.translation
                        onDragWindowDelta(CGSize(width: dx, height: dy))
                    }
                    .onEnded { _ in
                        localState.lastDragTranslation = .zero
                    }
            )
            .onDrop(of: [UTType.fileURL], isTargeted: $localState.isDropTargeted) { providers in
                DragGrantReceiver.handleDroppedProviders(providers) { ticket, paths in
                    guard let tk = ticket, !paths.isEmpty else { return }
                    let names = paths.map { URL(fileURLWithPath: $0).lastPathComponent }.joined(separator: ", ")
                    client.sendUserPrompt("大肥鱼帮我看看拖给你的文件：\(names)", ticket: tk)
                    withAnimation { isExpanded = true }
                }
                return true
            }
            .contextMenu {
                Button("⚙ 设置与账号登录 (Grok / OpenCode)…") {
                    onOpenSettings()
                }
                Button(isExpanded ? "💬 收起对话与生理面板" : "💬 打开对话与生理面板") {
                    withAnimation { isExpanded.toggle() }
                }
                Divider()
                Menu("🧠 切换思考模型") {
                    Button("自动双模 (Grok 4.7 + DeepSeek Flash)") {
                        client.sendCommand(["action": "switch_llm_provider", "provider": "auto"])
                    }
                    Button("Grok 4.7 (grok-cli · 低思考)") {
                        client.sendCommand(["action": "switch_llm_provider", "provider": "grok-cli"])
                    }
                    Button("DeepSeek V4.1 Flash (opencode-go · 极速)") {
                        client.sendCommand(["action": "switch_llm_provider", "provider": "opencode-go"])
                    }
                    Button("本地离线模式") {
                        client.sendCommand(["action": "switch_llm_provider", "provider": "offline"])
                    }
                }
                Menu("🍚 投喂大肥鱼") {
                    Button("🍚 盛一大碗白米饭 (吃饱喵!)") { feed("white_rice") }
                    Button("☕ 冰美式咖啡 (提神醒脑)") { feed("americano_coffee") }
                    Button("🍫 热可可 (安抚情绪)") { feed("hot_cocoa") }
                    Button("🩹 暖贴 (经期/加班安抚)") { feed("heat_patch") }
                    Button("🍪 小饼干零食") { feed("snack") }
                }
                Menu("🎭 预览大肥鱼情绪动画") {
                    ForEach(PetEmotion.allCases) { emo in
                        Button(emo.displayName) {
                            spriteBank.triggerTemporaryEmotion(emo, durationSecs: 6.0)
                        }
                    }
                }
                Button("🌐 让大肥鱼静默上网冲浪") {
                    spriteBank.triggerTemporaryEmotion(.surfing_idle, durationSecs: 10.0)
                    client.sendCommand(["action": "trigger_silent_surf"])
                }
                Divider()
                Menu("🌙 作息与排班控制") {
                    Button("立即午睡整理记忆 (NREM)") {
                        client.sendCommand(["action": "trigger_sleep"])
                    }
                    Button("叫醒大肥鱼") {
                        client.sendCommand(["action": "trigger_wake"])
                    }
                    Button("临时加班 +1 小时") {
                        client.sendOvertime(hours: 1)
                    }
                }
                Divider()
                Button("退出大肥鱼") {
                    onQuitApp()
                }
            }
        }
    }

    private func feed(_ item: String) {
        spriteBank.triggerTemporaryEmotion(.eating_happy, durationSecs: 6.0)
        client.sendConsumable(item)
    }

    private func resolveActiveEmotion() -> PetEmotion {
        if let forced = spriteBank.temporaryOverride {
            return forced
        }
        return PetEmotion.fromPoseHint(client.snapshot.avatar_pose_hint, isSurfing: client.surfing.active)
    }

    private func syncDisplayedFrame(emotion: PetEmotion, frameIdx: Int) -> Bool {
        if spriteBank.currentDisplayedEmotion != emotion || spriteBank.currentDisplayedFrameIdx != frameIdx {
            DispatchQueue.main.async {
                spriteBank.currentDisplayedEmotion = emotion
                spriteBank.currentDisplayedFrameIdx = frameIdx
            }
        }
        return true
    }

    private func badgeColor(for emotion: PetEmotion) -> Color {
        switch emotion {
        case .dreaming_rem: return .purple
        case .surfing_idle: return .cyan
        case .stressed_overtime, .grumpy_tired: return .orange
        case .eating_happy: return .pink
        case .sleeping_nrem, .drowsy_blinking: return .indigo
        case .active_happy: return .blue
        }
    }
}
