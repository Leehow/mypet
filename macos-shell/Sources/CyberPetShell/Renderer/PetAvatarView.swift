import AppKit
import SwiftUI
import UniformTypeIdentifiers

@MainActor
final class PetAvatarLocalState: ObservableObject {
    @Published var isDropTargeted = false
    /// Timestamp of last click/mood bounce for smooth 60Hz damped-spring impulse (no frame swap!)
    var impulseStartTime: TimeInterval = 0
    var impulseStrength: Double = 0
    var lastDragTranslation: CGSize = .zero

    func triggerBounce(strength: Double = 1.0) {
        impulseStartTime = Date().timeIntervalSinceReferenceDate
        impulseStrength = strength
    }
}

/// True 60Hz GPU-Animated DaFeiYu (大肥鱼) Rig:
/// - ZERO frame-swap / ZERO cross-fade APNG ghosting! Renders ONE razor-sharp PNG per emotion.
/// - Real-time 60Hz compound breathing, volume-preserving squash-and-stretch, organic sway,
///   damped spring hop on clicks/mood switches, and crisp vector particle Canvas (`Zzz`, stars,
///   tablet glow, hearts, sweatdrop).
/// - Single-click: asks DaFeiYu what she is currently doing & feeling right now!
/// - Double-click: toggles the minimal Spotlight-style input capsule!
/// - Right-click: native AppKit NSMenu mounted OUTSIDE TimelineView (zero flicker).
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
            // Pure 60Hz GPU Transform + Vector Particle Rig isolated inside TimelineView (menus stay OUTSIDE!)
            TimelineView(.animation(minimumInterval: 1.0 / 60.0)) { timeline in
                let t = timeline.date.timeIntervalSinceReferenceDate
                let emotion = resolveActiveEmotion()
                let sprite = spriteBank.sprite(for: emotion)
                let _ = syncDisplayedEmotion(emotion: emotion)

                let motion = computeRigMotion(emotion: emotion, time: t)

                ZStack {
                    // Subtle soft ground shadow that breathes & shrinks as she hops/levitates
                    Ellipse()
                        .fill(
                            RadialGradient(
                                colors: [
                                    Color(red: 0.16, green: 0.32, blue: 0.62).opacity(motion.shadowOpacity),
                                    Color.clear
                                ],
                                center: .center,
                                startRadius: 4,
                                endRadius: petSize * 0.34
                            )
                        )
                        .frame(width: petSize * 0.56 * motion.shadowScale, height: petSize * 0.12)
                        .offset(y: petSize * 0.43)
                        .allowsHitTesting(false)

                    // Crisp Single-Frame Character Sprite driven by 60Hz GPU Transforms
                    if let nsImage = sprite?.image {
                        Image(nsImage: nsImage)
                            .resizable()
                            .interpolation(.high)
                            .aspectRatio(contentMode: .fit)
                            .frame(width: petSize, height: petSize)
                            .scaleEffect(x: motion.scaleX, y: motion.scaleY, anchor: .bottom)
                            .rotationEffect(.degrees(motion.tiltDegrees), anchor: .bottom)
                            .offset(x: motion.offsetX, y: motion.offsetY)
                            .shadow(
                                color: localState.isDropTargeted
                                    ? Color.green.opacity(0.65)
                                    : motion.glowColor,
                                radius: localState.isDropTargeted ? 14 : motion.glowRadius,
                                y: 3
                            )
                    } else {
                        Circle()
                            .fill(Color.blue.opacity(0.75))
                            .frame(width: petSize * 0.6, height: petSize * 0.6)
                            .overlay(Text("大肥鱼").foregroundStyle(.white).bold())
                    }

                    // Crisp 60Hz Vector Particle Layer (Zzz, REM stars, surfing glow motes, happy hearts, sweatdrop)
                    AmbientParticleCanvas(emotion: emotion, time: t, size: petSize)
                        .frame(width: petSize, height: petSize)
                        .allowsHitTesting(false)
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
            localState.triggerBounce(strength: 0.75)
            withAnimation(.spring(response: 0.28, dampingFraction: 0.82)) {
                isExpanded.toggle()
            }
        }
        .onTapGesture(count: 1) {
            // Single-click pops up what DaFeiYu is currently doing & feeling right now!
            localState.triggerBounce(strength: 0.95)
            client.sendCommand(["action": "query_current_status"])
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

    private func syncDisplayedEmotion(emotion: PetEmotion) -> Bool {
        if spriteBank.currentDisplayedEmotion != emotion {
            DispatchQueue.main.async {
                spriteBank.currentDisplayedEmotion = emotion
                localState.triggerBounce(strength: 0.85)
            }
        }
        return true
    }

    // MARK: - 60Hz Real-Time Procedural Rig Physics

    private struct RigMotion {
        var scaleX: CGFloat
        var scaleY: CGFloat
        var tiltDegrees: Double
        var offsetX: CGFloat
        var offsetY: CGFloat
        var shadowScale: CGFloat
        var shadowOpacity: Double
        var glowColor: Color
        var glowRadius: CGFloat
    }

    private func computeRigMotion(emotion: PetEmotion, time t: TimeInterval) -> RigMotion {
        // Damped spring hop from recent click or mood change
        let dtImpulse = max(0.0, t - localState.impulseStartTime)
        var impulseHop: Double = 0.0
        var impulseSquash: Double = 0.0
        if dtImpulse < 0.85 && localState.impulseStrength > 0.01 {
            let decay = exp(-6.8 * dtImpulse) * localState.impulseStrength
            impulseHop = -abs(sin(dtImpulse * 11.5)) * 12.0 * decay
            impulseSquash = cos(dtImpulse * 19.0) * 0.055 * decay
        }

        // Organic compound breathing + emotion-tailored continuous 60Hz movement
        var breathY: Double = 0
        var tilt: Double = 0
        var ox: Double = 0
        var oy: Double = 0
        var glow = Color.blue.opacity(0.18)
        var glowR: CGFloat = 6

        switch emotion {
        case .active_happy:
            breathY = sin(t * 2.4) * 0.024 + sin(t * 1.13) * 0.009
            tilt = sin(t * 1.35) * 2.1 + sin(t * 0.57) * 0.8
            oy = -abs(sin(t * 1.2)) * 2.2

        case .eating_happy:
            breathY = sin(t * 5.2) * 0.042
            tilt = sin(t * 4.4) * 3.8
            oy = -abs(sin(t * 4.8)) * 7.5
            glow = Color.orange.opacity(0.24)
            glowR = 9

        case .surfing_idle:
            breathY = sin(t * 2.1) * 0.018
            tilt = sin(t * 0.95) * 1.6
            oy = sin(t * 2.1) * 2.4
            glow = Color.cyan.opacity(0.32)
            glowR = 11

        case .sleeping_nrem:
            breathY = sin(t * 1.15) * 0.028
            tilt = -2.0 + sin(t * 0.6) * 0.8
            oy = 3.0
            glow = Color.indigo.opacity(0.16)
            glowR = 5

        case .dreaming_rem:
            breathY = sin(t * 1.85) * 0.022
            tilt = sin(t * 1.1) * 3.2
            oy = -4.0 + sin(t * 1.85) * 7.5
            glow = Color.purple.opacity(0.30)
            glowR = 12

        case .drowsy_blinking:
            // Gentle nodding off & perking up curve
            let nodCycle = pow(max(0.0, sin(t * 0.9)), 3.0)
            breathY = sin(t * 1.55) * 0.020 - nodCycle * 0.018
            tilt = nodCycle * 4.8 - 1.2
            oy = nodCycle * 2.5

        case .grumpy_tired:
            breathY = sin(t * 3.1) * 0.030
            tilt = sin(t * 3.1) * 2.6
            ox = sin(t * 6.2) * 1.2
            glow = Color.pink.opacity(0.22)
            glowR = 7

        case .stressed_overtime:
            breathY = sin(t * 3.8) * 0.024
            tilt = sin(t * 14.0) * 0.9
            ox = sin(t * 18.0) * 0.7
            glow = Color.orange.opacity(0.22)
            glowR = 7
        }

        let totalStretch = breathY + impulseSquash
        let scaleY = CGFloat(1.0 + totalStretch)
        let scaleX = CGFloat(1.0 - totalStretch * 0.56)
        let finalY = CGFloat(oy + impulseHop)
        let liftFactor = max(0.0, Double(-finalY) / 18.0)
        let shadowScale = CGFloat(max(0.68, 1.0 - liftFactor * 0.28))
        let shadowOpacity = max(0.08, 0.24 - liftFactor * 0.12)

        return RigMotion(
            scaleX: scaleX,
            scaleY: scaleY,
            tiltDegrees: tilt,
            offsetX: CGFloat(ox),
            offsetY: finalY,
            shadowScale: shadowScale,
            shadowOpacity: shadowOpacity,
            glowColor: glow,
            glowRadius: glowR
        )
    }
}

/// Crisp 60Hz SwiftUI Canvas ambient particles that add genuine liveliness with ZERO sprite ghosting!
private struct AmbientParticleCanvas: View {
    let emotion: PetEmotion
    let time: TimeInterval
    let size: CGFloat

    var body: some View {
        Canvas { ctx, canvasSize in
            let w = canvasSize.width
            let h = canvasSize.height

            switch emotion {
            case .sleeping_nrem, .drowsy_blinking:
                // Floating translucent Z bubbles drifting upward on top-right
                for i in 0..<3 {
                    let phase = (time * 0.42 + Double(i) * 0.33).truncatingRemainder(dividingBy: 1.0)
                    let alpha = sin(phase * .pi) * 0.85
                    let x = w * 0.72 + CGFloat(sin(phase * 4.5 + Double(i)) * 8.0) + CGFloat(phase * 14.0)
                    let y = h * 0.28 - CGFloat(phase * 44.0)
                    let fontSize = 10.0 + phase * 6.0
                    let text = Text("z")
                        .font(.system(size: fontSize, weight: .bold, design: .rounded))
                        .foregroundColor(Color(red: 0.42, green: 0.62, blue: 0.98).opacity(alpha))
                    ctx.draw(text, at: CGPoint(x: x, y: y))
                }

            case .dreaming_rem:
                // Orbiting dreamy starlight sparks
                for i in 0..<5 {
                    let angle = time * 1.15 + Double(i) * (.pi * 2.0 / 5.0)
                    let rx = w * 0.40
                    let ry = h * 0.16
                    let x = w * 0.50 + CGFloat(cos(angle)) * rx
                    let y = h * 0.24 + CGFloat(sin(angle)) * ry
                    let twinkle = 0.45 + 0.55 * sin(time * 4.2 + Double(i) * 1.7)
                    let r = CGFloat(2.2 + twinkle * 2.0)
                    let rect = CGRect(x: x - r, y: y - r, width: r * 2, height: r * 2)
                    ctx.fill(Path(ellipseIn: rect), with: .color(Color(red: 1.0, green: 0.86, blue: 0.42).opacity(twinkle * 0.9)))
                }

            case .surfing_idle:
                // Subtle luminous cyan data motes rising from her tablet
                for i in 0..<4 {
                    let phase = (time * 0.65 + Double(i) * 0.25).truncatingRemainder(dividingBy: 1.0)
                    let alpha = sin(phase * .pi) * 0.75
                    let x = w * (0.28 + CGFloat(i) * 0.14) + CGFloat(sin(phase * 6.0) * 4.0)
                    let y = h * 0.52 - CGFloat(phase * 34.0)
                    let r: CGFloat = 2.4
                    ctx.fill(
                        Path(ellipseIn: CGRect(x: x - r, y: y - r, width: r * 2, height: r * 2)),
                        with: .color(Color.cyan.opacity(alpha))
                    )
                }

            case .eating_happy:
                // Joyful floating golden sparkles
                for i in 0..<4 {
                    let phase = (time * 0.85 + Double(i) * 0.25).truncatingRemainder(dividingBy: 1.0)
                    let alpha = sin(phase * .pi) * 0.92
                    let side: CGFloat = (i % 2 == 0) ? 0.22 : 0.78
                    let x = w * side + CGFloat(sin(phase * 5.0 + Double(i)) * 7.0)
                    let y = h * 0.36 - CGFloat(phase * 36.0)
                    let spark = Text("✦")
                        .font(.system(size: 9.0 + phase * 4.0, weight: .bold))
                        .foregroundColor(Color(red: 1.0, green: 0.76, blue: 0.24).opacity(alpha))
                    ctx.draw(spark, at: CGPoint(x: x, y: y))
                }

            case .stressed_overtime:
                // Animated falling anime sweatdrop on upper-right temple
                let phase = (time * 0.95).truncatingRemainder(dividingBy: 1.0)
                let alpha = phase < 0.8 ? 0.85 : (1.0 - phase) * 4.25
                let x = w * 0.76
                let y = h * 0.20 + CGFloat(phase * 22.0)
                let drop = Path(ellipseIn: CGRect(x: x - 3.0, y: y - 4.5, width: 6.0, height: 9.0))
                ctx.fill(drop, with: .color(Color(red: 0.45, green: 0.78, blue: 1.0).opacity(alpha)))

            case .active_happy, .grumpy_tired:
                // Very subtle occasional sparkle near ahoge (hair antenna) so she feels alive without clutter
                let pulse = pow(max(0.0, sin(time * 1.4)), 6.0)
                if pulse > 0.05 {
                    let spark = Text("✦")
                        .font(.system(size: 10, weight: .bold))
                        .foregroundColor(Color(red: 0.45, green: 0.78, blue: 1.0).opacity(pulse * 0.78))
                    ctx.draw(spark, at: CGPoint(x: w * 0.76, y: h * 0.16 - CGFloat(pulse * 5.0)))
                }
            }
        }
    }
}
