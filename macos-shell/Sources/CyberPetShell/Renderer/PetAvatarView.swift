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

/// True 60Hz GPU-Animated DaFeiYu (大肥鱼) Rig powering all 100 Expressions:
/// - ZERO frame-swap / ZERO cross-fade APNG ghosting! Renders ONE razor-sharp transparent PNG per expression.
/// - Real-time 60Hz compound breathing, volume-preserving squash-and-stretch, damped spring hop on switches,
///   and 11 tailored vector particle profiles (`bounce | sway | float | nod | puff | shiver | sleep | glow | sparkle | heart | idea`).
/// - Gentle alive idle pose shifts every ~32s while awake & idle so DaFeiYu naturally varies her poses on desktop!
struct PetAvatarView: View {
    @ObservedObject var client: StemUdsClient
    @ObservedObject var config: ConfigManager
    @ObservedObject var spriteBank: SpriteBank
    @Binding var isExpanded: Bool
    @ObservedObject var localState: PetAvatarLocalState
    var onDragWindowDelta: (CGSize) -> Void
    var contextActions: PetContextActions

    /// Calm, lively poses DaFeiYu naturally cycles through every ~32s while happily awake & idle
    private static let awakeIdleVariety: [String] = [
        "joy_wave",
        "aff_headtilt",
        "cur_chin_rest",
        "aff_hug_whale",
        "play_headphones",
        "joy_twirl",
        "cur_think_chin",
        "aff_peek",
        "joy_peace",
        "play_cat_ears",
        "sleep_stretch",
        "aff_blush_smile"
    ]

    private static let hungryIdleVariety: [String] = [
        "food_empty_bowl",
        "grump_pout",
        "food_rice_bowl"
    ]

    private static let drowsyIdleVariety: [String] = [
        "sleep_yawn",
        "sleep_droopy",
        "sleep_pillow",
        "sleep_stargaze"
    ]

    var body: some View {
        let petSize = CGFloat(config.petSize)

        ZStack {
            // Pure 60Hz GPU Transform + Vector Particle Rig isolated inside TimelineView (menus stay OUTSIDE!)
            TimelineView(.animation(minimumInterval: 1.0 / 60.0)) { timeline in
                let t = timeline.date.timeIntervalSinceReferenceDate
                let expressionId = resolveActiveExpressionId(time: t)
                let profile = spriteBank.motionProfile(for: expressionId)
                let sprite = spriteBank.sprite(forId: expressionId)
                let _ = syncDisplayedExpression(expressionId: expressionId)

                let motion = computeRigMotion(profile: profile, time: t)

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

                    // Crisp 60Hz Vector Particle Layer tailored to all 11 motion profiles!
                    AmbientParticleCanvas(profile: profile, time: t, size: petSize)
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

            // Native AppKit Mouse/Drag/Click/Right-Click/Drop catcher mounted OUTSIDE TimelineView!
            RightClickMenuBridge(actions: contextActions, spriteBank: spriteBank)
                .frame(width: petSize, height: petSize)
        }
        .frame(width: petSize, height: petSize)
        .contentShape(Rectangle())
    }

    private func resolveActiveExpressionId(time t: TimeInterval) -> String {
        // 1. Explicit user preview override (from Settings gallery or Right-Click menu)
        if let forced = spriteBank.temporaryOverrideId, !forced.isEmpty {
            return spriteBank.resolveExpressionId(from: forced, isSurfing: false)
        }
        // 2. Live conversational / activity reaction pushed by Rust BrainEngine (all 100 expressions!)
        if let liveMood = client.liveReactionMood, !liveMood.isEmpty {
            return spriteBank.resolveExpressionId(from: liveMood, isSurfing: false)
        }
        // 3. Active background headless browser surfing
        if client.surfing.active {
            return spriteBank.resolveExpressionId(from: "cur_browse_tablet", isSurfing: false)
        }

        // 4. Physiological baseline with alive 32-second micro-pose shifts so she feels genuinely animated!
        let hint = client.snapshot.avatar_pose_hint
        let slot = Int(floor(t / 32.0))
        switch hint {
        case "sleeping_nrem":
            let sleepPool = ["sleep_curled", "sleep_blanket", "sleep_pillow"]
            return spriteBank.resolveExpressionId(from: sleepPool[slot % sleepPool.count], isSurfing: false)
        case "dreaming_rem":
            let dreamPool = ["sleep_dream_float", "sci_star_chart"]
            return spriteBank.resolveExpressionId(from: dreamPool[slot % dreamPool.count], isSurfing: false)
        case "drowsy_blinking":
            let pick = Self.drowsyIdleVariety[slot % Self.drowsyIdleVariety.count]
            return spriteBank.resolveExpressionId(from: pick, isSurfing: false)
        case "stressed_overtime":
            let stressPool = ["stress_overtime", "stress_sigh", "stress_melted"]
            return spriteBank.resolveExpressionId(from: stressPool[slot % stressPool.count], isSurfing: false)
        case "grumpy_tired":
            let pick = Self.hungryIdleVariety[slot % Self.hungryIdleVariety.count]
            return spriteBank.resolveExpressionId(from: pick, isSurfing: false)
        case "active_happy", "idle_daydream", "idle_curious", "":
            if client.snapshot.stamina < 28.0 {
                let pick = Self.hungryIdleVariety[slot % Self.hungryIdleVariety.count]
                return spriteBank.resolveExpressionId(from: pick, isSurfing: false)
            }
            if client.snapshot.sleep_drive > 0.65 {
                let pick = Self.drowsyIdleVariety[slot % Self.drowsyIdleVariety.count]
                return spriteBank.resolveExpressionId(from: pick, isSurfing: false)
            }
            let pick = Self.awakeIdleVariety[slot % Self.awakeIdleVariety.count]
            return spriteBank.resolveExpressionId(from: pick, isSurfing: false)
        default:
            return spriteBank.resolveExpressionId(from: hint, isSurfing: false)
        }
    }

    private func syncDisplayedExpression(expressionId: String) -> Bool {
        if spriteBank.currentDisplayedExpressionId != expressionId {
            DispatchQueue.main.async {
                spriteBank.currentDisplayedExpressionId = expressionId
                localState.triggerBounce(strength: 0.78)
            }
        }
        return true
    }

    // MARK: - 60Hz Real-Time Procedural Rig Physics (11 Motion Profiles)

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

    private func computeRigMotion(profile: String, time t: TimeInterval) -> RigMotion {
        // Damped spring hop from recent click or expression switch
        let dtImpulse = max(0.0, t - localState.impulseStartTime)
        var impulseHop: Double = 0.0
        var impulseSquash: Double = 0.0
        if dtImpulse < 0.85 && localState.impulseStrength > 0.01 {
            let decay = exp(-6.8 * dtImpulse) * localState.impulseStrength
            impulseHop = -abs(sin(dtImpulse * 11.5)) * 11.5 * decay
            impulseSquash = cos(dtImpulse * 19.0) * 0.052 * decay
        }

        var breathY: Double = 0
        var tilt: Double = 0
        var ox: Double = 0
        var oy: Double = 0
        var glow = Color.blue.opacity(0.18)
        var glowR: CGFloat = 6

        switch profile {
        case "bounce":
            breathY = sin(t * 3.8) * 0.032 + sin(t * 1.4) * 0.008
            tilt = sin(t * 2.4) * 2.9
            oy = -abs(sin(t * 2.6)) * 5.2
            glow = Color.cyan.opacity(0.22)
            glowR = 8

        case "heart":
            breathY = sin(t * 2.6) * 0.026
            tilt = sin(t * 1.6) * 2.8
            oy = -abs(sin(t * 1.6)) * 2.8
            glow = Color.pink.opacity(0.24)
            glowR = 9

        case "sparkle":
            breathY = sin(t * 3.4) * 0.028
            tilt = sin(t * 2.1) * 2.4
            oy = -abs(sin(t * 2.2)) * 4.5
            glow = Color(red: 1.0, green: 0.78, blue: 0.25).opacity(0.28)
            glowR = 11

        case "glow":
            breathY = sin(t * 2.0) * 0.019
            tilt = sin(t * 1.05) * 1.7
            oy = sin(t * 2.0) * 2.6
            glow = Color.cyan.opacity(0.32)
            glowR = 12

        case "idea":
            breathY = sin(t * 2.8) * 0.022
            tilt = sin(t * 1.5) * 2.3
            oy = -abs(sin(t * 1.5)) * 2.6
            glow = Color(red: 0.98, green: 0.84, blue: 0.34).opacity(0.24)
            glowR = 10

        case "float":
            breathY = sin(t * 1.85) * 0.022
            tilt = sin(t * 1.1) * 3.1
            oy = -4.5 + sin(t * 1.85) * 7.5
            glow = Color.purple.opacity(0.30)
            glowR = 12

        case "sleep":
            breathY = sin(t * 1.15) * 0.028
            tilt = -1.8 + sin(t * 0.6) * 0.8
            oy = 2.8
            glow = Color.indigo.opacity(0.16)
            glowR = 5

        case "nod":
            let nodCycle = pow(max(0.0, sin(t * 0.95)), 3.0)
            breathY = sin(t * 1.55) * 0.020 - nodCycle * 0.018
            tilt = nodCycle * 4.6 - 1.0
            oy = nodCycle * 2.4

        case "puff":
            breathY = sin(t * 3.4) * 0.032
            tilt = sin(t * 3.4) * 2.7
            ox = sin(t * 6.8) * 1.4
            glow = Color.pink.opacity(0.24)
            glowR = 8

        case "shiver":
            breathY = sin(t * 4.0) * 0.024
            tilt = sin(t * 14.5) * 1.05
            ox = sin(t * 19.0) * 0.85
            glow = Color.orange.opacity(0.22)
            glowR = 8

        default: // "sway"
            breathY = sin(t * 2.2) * 0.022 + sin(t * 1.05) * 0.008
            tilt = sin(t * 1.3) * 2.2 + sin(t * 0.55) * 0.7
            oy = -abs(sin(t * 1.15)) * 2.0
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

/// Crisp 60Hz SwiftUI Canvas ambient particles tailored to each expression's `motion_profile`.
private struct AmbientParticleCanvas: View {
    let profile: String
    let time: TimeInterval
    let size: CGFloat

    var body: some View {
        Canvas { ctx, canvasSize in
            let w = canvasSize.width
            let h = canvasSize.height

            switch profile {
            case "sleep", "nod":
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

            case "float":
                for i in 0..<5 {
                    let angle = time * 1.15 + Double(i) * (.pi * 2.0 / 5.0)
                    let rx = w * 0.40
                    let ry = h * 0.16
                    let x = w * 0.50 + CGFloat(cos(angle)) * rx
                    let y = h * 0.24 + CGFloat(sin(angle)) * ry
                    let twinkle = 0.45 + 0.55 * sin(time * 4.2 + Double(i) * 1.7)
                    let r = CGFloat(2.2 + twinkle * 2.0)
                    ctx.fill(
                        Path(ellipseIn: CGRect(x: x - r, y: y - r, width: r * 2, height: r * 2)),
                        with: .color(Color(red: 1.0, green: 0.86, blue: 0.42).opacity(twinkle * 0.9))
                    )
                }

            case "glow":
                for i in 0..<4 {
                    let phase = (time * 0.65 + Double(i) * 0.25).truncatingRemainder(dividingBy: 1.0)
                    let alpha = sin(phase * .pi) * 0.78
                    let x = w * (0.26 + CGFloat(i) * 0.15) + CGFloat(sin(phase * 6.0) * 4.0)
                    let y = h * 0.50 - CGFloat(phase * 36.0)
                    let r: CGFloat = 2.4
                    ctx.fill(
                        Path(ellipseIn: CGRect(x: x - r, y: y - r, width: r * 2, height: r * 2)),
                        with: .color(Color.cyan.opacity(alpha))
                    )
                }

            case "heart":
                for i in 0..<3 {
                    let phase = (time * 0.58 + Double(i) * 0.33).truncatingRemainder(dividingBy: 1.0)
                    let alpha = sin(phase * .pi) * 0.88
                    let side: CGFloat = (i % 2 == 0) ? 0.24 : 0.77
                    let x = w * side + CGFloat(sin(phase * 4.2 + Double(i)) * 6.0)
                    let y = h * 0.36 - CGFloat(phase * 38.0)
                    let heart = Text("♥")
                        .font(.system(size: 8.5 + phase * 4.5, weight: .bold))
                        .foregroundColor(Color(red: 1.0, green: 0.45, blue: 0.66).opacity(alpha))
                    ctx.draw(heart, at: CGPoint(x: x, y: y))
                }

            case "sparkle", "idea":
                for i in 0..<4 {
                    let phase = (time * 0.82 + Double(i) * 0.25).truncatingRemainder(dividingBy: 1.0)
                    let alpha = sin(phase * .pi) * 0.92
                    let side: CGFloat = (i % 2 == 0) ? 0.22 : 0.78
                    let x = w * side + CGFloat(sin(phase * 5.0 + Double(i)) * 7.0)
                    let y = h * 0.35 - CGFloat(phase * 36.0)
                    let spark = Text("✦")
                        .font(.system(size: 9.0 + phase * 4.0, weight: .bold))
                        .foregroundColor(Color(red: 1.0, green: 0.78, blue: 0.24).opacity(alpha))
                    ctx.draw(spark, at: CGPoint(x: x, y: y))
                }

            case "shiver":
                let phase = (time * 0.95).truncatingRemainder(dividingBy: 1.0)
                let alpha = phase < 0.8 ? 0.85 : (1.0 - phase) * 4.25
                let x = w * 0.76
                let y = h * 0.20 + CGFloat(phase * 22.0)
                let drop = Path(ellipseIn: CGRect(x: x - 3.0, y: y - 4.5, width: 6.0, height: 9.0))
                ctx.fill(drop, with: .color(Color(red: 0.45, green: 0.78, blue: 1.0).opacity(alpha)))

            case "puff":
                let pulse = 0.55 + 0.45 * sin(time * 5.2)
                let mark = Text("💢")
                    .font(.system(size: 11.0 + pulse * 2.5))
                    .foregroundColor(Color.red.opacity(0.68 + pulse * 0.22))
                ctx.draw(mark, at: CGPoint(x: w * 0.77, y: h * 0.17 - CGFloat(pulse * 2.5)))

            default: // "bounce", "sway"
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
