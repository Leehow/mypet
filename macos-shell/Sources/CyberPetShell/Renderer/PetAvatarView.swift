import SwiftUI
import UniformTypeIdentifiers

@MainActor
final class PetAvatarLocalState: ObservableObject {
    @Published var isDropTargeted = false
    var lastDragTranslation: CGSize = .zero
}

/// 30fps Silky Animated DaFeiYu (大肥鱼) Sprite View with ZERO-FLICKER native AppKit right-click menu.
struct PetAvatarView: View {
    @ObservedObject var client: StemUdsClient
    @ObservedObject var config: ConfigManager
    @ObservedObject var spriteBank: SpriteBank
    @Binding var isExpanded: Bool
    @ObservedObject var localState: PetAvatarLocalState
    var onDragWindowDelta: (CGSize) -> Void
    var contextActions: PetContextActions

    var body: some View {
        let petSize = CGFloat(config.petSize)

        ZStack {
            // Animated sprite isolated inside its own 30fps TimelineView (no menus inside!)
            TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { timeline in
                let t = timeline.date.timeIntervalSinceReferenceDate
                let emotion = resolveActiveEmotion()
                let (frame, frameIdx) = spriteBank.currentFrame(for: emotion, at: t)
                let _ = syncDisplayedFrame(emotion: emotion, frameIdx: frameIdx)

                let breatheSpeed: Double = (emotion == .sleeping_nrem) ? 1.5 : (emotion == .eating_happy ? 5.0 : 2.5)
                let breatheAmp: CGFloat = (emotion == .sleeping_nrem) ? 0.015 : (emotion == .eating_happy ? 0.032 : 0.018)
                let scaleY = 1.0 + sin(t * breatheSpeed) * breatheAmp
                let scaleX = 1.0 - sin(t * breatheSpeed) * (breatheAmp * 0.55)
                let floatY: CGFloat = (emotion == .dreaming_rem)
                    ? CGFloat(sin(t * 2.1) * 7.0)
                    : (emotion == .eating_happy ? CGFloat(-abs(sin(t * 4.8)) * 4.5) : 0.0)

                if let nsImage = frame?.image {
                    Image(nsImage: nsImage)
                        .resizable()
                        .interpolation(.high)
                        .aspectRatio(contentMode: .fit)
                        .frame(width: petSize, height: petSize)
                        .scaleEffect(x: scaleX, y: scaleY, anchor: .bottom)
                        .offset(y: floatY)
                        .shadow(
                            color: localState.isDropTargeted ? Color.green.opacity(0.65) : Color.blue.opacity(0.18),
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

            if localState.isDropTargeted {
                VStack {
                    Text("📂 松手即只读投喂给大肥鱼")
                        .font(.system(size: 10.5, weight: .bold, design: .rounded))
                        .padding(.horizontal, 9)
                        .padding(.vertical, 3)
                        .background(Color.green.opacity(0.90), in: Capsule())
                        .foregroundStyle(.white)
                    Spacer()
                }
                .allowsHitTesting(false)
            }

            // Native AppKit Right-Click NSMenu catcher mounted OUTSIDE TimelineView -> zero flicker!
            RightClickMenuBridge(actions: contextActions)
                .frame(width: petSize, height: petSize)
        }
        .frame(width: petSize, height: petSize)
        .contentShape(Rectangle())
        .onTapGesture(count: 2) {
            // Double-click DaFeiYu to open / toggle the sleek minimal glass input bar!
            withAnimation(.spring(response: 0.28, dampingFraction: 0.82)) {
                isExpanded.toggle()
            }
        }
        .onTapGesture(count: 1) {
            // Single-click gently pats DaFeiYu!
            client.sendPetted(intensity: 0.9)
            spriteBank.triggerTemporaryEmotion(.eating_happy, durationSecs: 2.5)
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
            }
            return true
        }
    }

    private func resolveActiveEmotion() -> PetEmotion {
        if let forced = spriteBank.temporaryOverride {
            return forced
        }
        if client.activeBubble?.mode == .thinking {
            return .active_happy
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
}
