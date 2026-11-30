import SwiftUI
import UniformTypeIdentifiers

@MainActor
final class PetAvatarLocalState: ObservableObject {
    @Published var isDropTargeted = false
    @Published var heartPulse: Double = 0
    var lastDragTranslation: CGSize = .zero
}

/// 120Hz Procedural Bionic Cyber-Pet Renderer (Section 3.1):
/// Reflects real-time endocrine blood state (`avatar_pose_hint`, cortisol eye-bags, menstrual warmth,
/// NREM Zzz, REM cyber-gears, and built-in silent Headless Browser holographic visor!).
struct PetAvatarView: View {
    @ObservedObject var client: StemUdsClient
    @Binding var isExpanded: Bool
    @ObservedObject var localState: PetAvatarLocalState
    var onDragWindowDelta: (CGSize) -> Void

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 120.0)) { timeline in
            let t = timeline.date.timeIntervalSinceReferenceDate
            let pose = client.snapshot.avatar_pose_hint
            let isSurfing = client.surfing.active || pose == "surfing_idle"
            let isSleeping = pose == "sleeping_nrem" || pose == "dreaming_rem"
            let isDreaming = pose == "dreaming_rem"
            let isStressed = pose == "stressed_overtime" || client.snapshot.cortisol_stress > 0.55
            let isGrumpy = pose == "grumpy_tired" || client.snapshot.sleep_inertia_secs > 0

            ZStack {
                Canvas { ctx, size in
                    let w = size.width
                    let h = size.height
                    let cx = w * 0.50
                    let breathe = sin(t * (isSleeping ? 1.4 : 2.8)) * (isSleeping ? 2.5 : 4.2)
                    let cy = h * 0.55 + breathe

                    // Ambient bio-luminescent aura
                    let auraColor: Color = isDreaming
                        ? .purple
                        : (isSurfing ? .cyan : (isStressed ? .orange : (localState.isDropTargeted ? .green : .mint)))
                    let auraRect = CGRect(x: cx - 58, y: cy - 54, width: 116, height: 108)
                    ctx.fill(
                        Path(ellipseIn: auraRect),
                        with: .radialGradient(
                            Gradient(colors: [auraColor.opacity(0.36), auraColor.opacity(0.0)]),
                            center: CGPoint(x: cx, y: cy),
                            startRadius: 8,
                            endRadius: 64
                        )
                    )

                    // Animated swaying cyber-tail
                    let tailSwing = sin(t * (isSleeping ? 0.9 : 3.8)) * 12.0
                    var tail = Path()
                    tail.move(to: CGPoint(x: cx + 30, y: cy + 16))
                    tail.addCurve(
                        to: CGPoint(x: cx + 56, y: cy - 12 + tailSwing),
                        control1: CGPoint(x: cx + 52, y: cy + 20),
                        control2: CGPoint(x: cx + 62, y: cy + tailSwing * 0.5)
                    )
                    ctx.stroke(
                        tail,
                        with: .linearGradient(
                            Gradient(colors: [Color(red: 0.22, green: 0.78, blue: 0.92), auraColor]),
                            startPoint: CGPoint(x: cx + 30, y: cy + 16),
                            endPoint: CGPoint(x: cx + 56, y: cy - 12)
                        ),
                        style: StrokeStyle(lineWidth: 9, lineCap: .round)
                    )

                    // Ears with subtle twitch
                    let earTwitch = (Int(t * 2) % 7 == 0) ? sin(t * 24) * 3.0 : 0.0
                    drawEar(ctx: &ctx, base: CGPoint(x: cx - 26, y: cy - 28), tip: CGPoint(x: cx - 40 + earTwitch, y: cy - 60), innerColor: auraColor)
                    drawEar(ctx: &ctx, base: CGPoint(x: cx + 26, y: cy - 28), tip: CGPoint(x: cx + 40 - earTwitch, y: cy - 60), innerColor: auraColor)

                    // Main bionic body
                    let bodyRect = CGRect(x: cx - 44, y: cy - 38, width: 88, height: 78)
                    let bodyPath = Path(roundedRect: bodyRect, cornerRadius: 38)
                    ctx.fill(
                        bodyPath,
                        with: .linearGradient(
                            Gradient(colors: [
                                Color(red: 0.14, green: 0.18, blue: 0.28),
                                Color(red: 0.08, green: 0.11, blue: 0.19)
                            ]),
                            startPoint: CGPoint(x: cx, y: cy - 38),
                            endPoint: CGPoint(x: cx, y: cy + 40)
                        )
                    )
                    ctx.stroke(bodyPath, with: .color(auraColor.opacity(0.85)), lineWidth: localState.isDropTargeted ? 3.5 : 2.0)

                    // Glowing chest ATP core indicator
                    let staminaRatio = max(0.05, min(1.0, client.snapshot.stamina / max(1.0, client.snapshot.stamina_cap)))
                    let coreRect = CGRect(x: cx - 10, y: cy + 18, width: 20, height: 8)
                    ctx.fill(Path(roundedRect: coreRect, cornerRadius: 4), with: .color(.white.opacity(0.12)))
                    let fillCore = CGRect(x: cx - 10, y: cy + 18, width: 20 * staminaRatio, height: 8)
                    let coreColor: Color = staminaRatio < 0.2 ? .red : (staminaRatio < 0.45 ? .yellow : .mint)
                    ctx.fill(Path(roundedRect: fillCore, cornerRadius: 4), with: .color(coreColor))

                    // Eyes & expressions
                    let blinkPhase = t.truncatingRemainder(dividingBy: 4.3)
                    let isBlinking = !isSleeping && blinkPhase > 4.15
                    let leftEye = CGPoint(x: cx - 16, y: cy - 6)
                    let rightEye = CGPoint(x: cx + 16, y: cy - 6)

                    if isSleeping || isBlinking {
                        drawClosedEye(ctx: &ctx, center: leftEye)
                        drawClosedEye(ctx: &ctx, center: rightEye)
                    } else if isSurfing {
                        // Holographic cyan headless-browser visor!
                        let visorRect = CGRect(x: cx - 30, y: cy - 16, width: 60, height: 18)
                        ctx.fill(Path(roundedRect: visorRect, cornerRadius: 9), with: .color(.cyan.opacity(0.28)))
                        ctx.stroke(Path(roundedRect: visorRect, cornerRadius: 9), with: .color(.cyan), lineWidth: 1.8)
                        // Scanning data bar inside visor
                        let scanX = cx - 22 + (sin(t * 5.0) * 0.5 + 0.5) * 44
                        ctx.fill(Path(CGRect(x: scanX - 4, y: cy - 12, width: 8, height: 10)), with: .color(.white.opacity(0.9)))
                    } else {
                        let eyeHeight: CGFloat = (pose == "drowsy_blinking") ? 5 : 11
                        drawOpenEye(ctx: &ctx, center: leftEye, height: eyeHeight, color: auraColor, grumpy: isGrumpy)
                        drawOpenEye(ctx: &ctx, center: rightEye, height: eyeHeight, color: auraColor, grumpy: isGrumpy)

                        // Dark eye-bags when cortisol stress is high during overtime
                        if isStressed {
                            let bagL = Path(CGRect(x: leftEye.x - 7, y: leftEye.y + 7, width: 14, height: 3))
                            let bagR = Path(CGRect(x: rightEye.x - 7, y: rightEye.y + 7, width: 14, height: 3))
                            ctx.fill(bagL, with: .color(.purple.opacity(0.55)))
                            ctx.fill(bagR, with: .color(.purple.opacity(0.55)))
                        }
                    }

                    // Cute cat mouth
                    var mouth = Path()
                    mouth.move(to: CGPoint(x: cx - 6, y: cy + 7))
                    mouth.addQuadCurve(to: CGPoint(x: cx, y: cy + 10), control: CGPoint(x: cx - 3, y: cy + 12))
                    mouth.addQuadCurve(to: CGPoint(x: cx + 6, y: cy + 7), control: CGPoint(x: cx + 3, y: cy + 12))
                    ctx.stroke(mouth, with: .color(.white.opacity(0.8)), lineWidth: 1.5)

                    // Floating REM DreamForge holographic orbit rings
                    if isDreaming {
                        for i in 0..<3 {
                            let angle = t * 2.2 + Double(i) * (2.0 * .pi / 3.0)
                            let ox = cx + cos(angle) * 48
                            let oy = cy - 42 + sin(angle) * 14
                            ctx.fill(Path(ellipseIn: CGRect(x: ox - 4, y: oy - 4, width: 8, height: 8)), with: .color(.purple.opacity(0.9)))
                        }
                    }
                }
                .frame(width: 180, height: 180)

                // Floating status badge above pet
                VStack {
                    if isSleeping {
                        Text(isDreaming ? "REM 打铁中..." : "Zzz 浅睡整理")
                            .font(.system(size: 10, weight: .semibold, design: .rounded))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(.ultraThinMaterial, in: Capsule())
                            .foregroundStyle(isDreaming ? .purple : .indigo)
                    } else if isSurfing {
                        Text("🌐 静默冲浪中")
                            .font(.system(size: 10, weight: .semibold, design: .rounded))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(.ultraThinMaterial, in: Capsule())
                            .foregroundStyle(.cyan)
                    } else if localState.isDropTargeted {
                        Text("📂 松手即只读授权")
                            .font(.system(size: 10, weight: .bold, design: .rounded))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(Color.green.opacity(0.85), in: Capsule())
                            .foregroundStyle(.white)
                    } else if localState.heartPulse > 0 {
                        Text("♥")
                            .font(.system(size: 16))
                            .foregroundStyle(.pink)
                            .transition(.scale.combined(with: .opacity))
                    }
                    Spacer()
                }
                .frame(width: 180, height: 175)
                .allowsHitTesting(false)
            }
            .contentShape(Circle())
            .onTapGesture(count: 2) {
                // Double-click pets the organism
                client.sendPetted(intensity: 1.0)
                withAnimation(.spring()) { localState.heartPulse += 1 }
                DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) {
                    withAnimation { localState.heartPulse = 0 }
                }
            }
            .onTapGesture(count: 1) {
                withAnimation(.spring(response: 0.32, dampingFraction: 0.82)) {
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
                    client.sendUserPrompt("帮你分析一下我刚拖给你的文件：\(names)", ticket: tk)
                    withAnimation { isExpanded = true }
                }
                return true
            }
        }
    }

    private func drawEar(ctx: inout GraphicsContext, base: CGPoint, tip: CGPoint, innerColor: Color) {
        var ear = Path()
        ear.move(to: CGPoint(x: base.x - 10, y: base.y + 8))
        ear.addLine(to: tip)
        ear.addLine(to: CGPoint(x: base.x + 12, y: base.y + 2))
        ear.closeSubpath()
        ctx.fill(ear, with: .color(Color(red: 0.14, green: 0.18, blue: 0.28)))
        ctx.stroke(ear, with: .color(innerColor.opacity(0.85)), lineWidth: 1.8)
    }

    private func drawOpenEye(ctx: inout GraphicsContext, center: CGPoint, height: CGFloat, color: Color, grumpy: Bool) {
        let rect = CGRect(x: center.x - 6, y: center.y - height / 2, width: 12, height: height)
        ctx.fill(Path(ellipseIn: rect), with: .color(color))
        ctx.fill(Path(ellipseIn: CGRect(x: center.x - 2, y: center.y - height / 2 + 1, width: 4, height: 4)), with: .color(.white))
        if grumpy {
            var brow = Path()
            brow.move(to: CGPoint(x: center.x - 8, y: center.y - 9))
            brow.addLine(to: CGPoint(x: center.x + 8, y: center.y - 5))
            ctx.stroke(brow, with: .color(.orange), lineWidth: 2)
        }
    }

    private func drawClosedEye(ctx: inout GraphicsContext, center: CGPoint) {
        var arc = Path()
        arc.move(to: CGPoint(x: center.x - 7, y: center.y))
        arc.addQuadCurve(to: CGPoint(x: center.x + 7, y: center.y), control: CGPoint(x: center.x, y: center.y + 5))
        ctx.stroke(arc, with: .color(.white.opacity(0.75)), lineWidth: 2)
    }
}
