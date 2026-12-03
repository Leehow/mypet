import SwiftUI

/// One drawable element of the ambient particle overlay, in top-left (y-down)
/// coordinates of the pet's square frame. `PetRigLayerView` maps these onto
/// pooled Core Animation layers so the GPU composites them every frame.
enum ParticlePrimitive {
    case glyph(String, size: CGFloat, weight: Font.Weight, rounded: Bool, color: Color, center: CGPoint)
    case ellipse(CGRect, fill: Color)
    case roundedRect(CGRect, radius: CGFloat, fill: Color, stroke: Color, lineWidth: CGFloat)
}

/// Ambient particles tailored to each expression's `motion_profile`, plus live
/// cardiac pulse / N2 sleep spindle / ovulatory sparkle overlays.
/// Pure function of time and state: returns what to show this frame.
enum AmbientParticles {
    static func frame(profile: String, time: TimeInterval, w: CGFloat, h: CGFloat,
                      snap: ModulatorSnapshot, beat: LiveAudioBeatSample) -> [ParticlePrimitive] {
        var out: [ParticlePrimitive] = []
        func text(_ g: String, _ size: Double, _ weight: Font.Weight, rounded: Bool = false,
                  _ color: Color, _ at: CGPoint) {
            out.append(.glyph(g, size: CGFloat(size), weight: weight, rounded: rounded, color: color, center: at))
        }
        func ellipse(_ r: CGRect, _ c: Color) { out.append(.ellipse(r, fill: c)) }

        switch profile {
        case "music_groove":
            // Beat-pulsing floating musical notes
            let noteGlyphs = ["♪", "♫", "♬", "♪", "♫"]
            let noteColors: [Color] = [
                Color(red: 0.35, green: 0.84, blue: 1.0),
                Color(red: 1.0, green: 0.46, blue: 0.76),
                Color(red: 0.72, green: 0.56, blue: 1.0),
                Color(red: 1.0, green: 0.82, blue: 0.30),
                Color(red: 0.40, green: 0.94, blue: 0.78)
            ]
            let driftRate = max(0.55, min(1.25, (beat.bpm > 55 ? beat.bpm : 108.0) / 140.0))
            for i in 0..<5 {
                let phase = (time * driftRate + Double(i) * 0.20).truncatingRemainder(dividingBy: 1.0)
                let alpha = sin(phase * .pi) * (0.72 + 0.28 * beat.beatPulse)
                let side: CGFloat = (i % 2 == 0) ? 0.18 : 0.82
                let x = w * side + CGFloat(sin(phase * 5.2 + Double(i) * 1.4) * (8.0 + beat.beatPulse * 4.0))
                let y = h * 0.42 - CGFloat(phase * 52.0)
                let fontSize = 10.5 + phase * 4.5 + beat.beatPulse * 4.2
                text(noteGlyphs[i], fontSize, .bold, rounded: true, noteColors[i].opacity(alpha), CGPoint(x: x, y: y))
            }

        case "watching_video":
            let glyphs = ["🍿", "✦", "🎬"]
            let cols: [Color] = [
                Color(red: 1.0, green: 0.80, blue: 0.34),
                Color(red: 0.45, green: 0.85, blue: 1.0),
                Color(red: 0.86, green: 0.66, blue: 1.0)
            ]
            for i in 0..<3 {
                let phase = (time * 0.42 + Double(i) * 0.33).truncatingRemainder(dividingBy: 1.0)
                let alpha = sin(phase * .pi) * 0.76
                let side: CGFloat = (i % 2 == 0) ? 0.19 : 0.81
                let x = w * side + CGFloat(sin(phase * 3.8 + Double(i)) * 6.0)
                let y = h * 0.40 - CGFloat(phase * 40.0)
                text(glyphs[i], 9.5 + phase * 3.5, .bold, cols[i].opacity(alpha), CGPoint(x: x, y: y))
            }

        case "sleep", "nod":
            let driftSpeed = snap.sleep_stage == "N3" ? 0.30 : 0.44
            for i in 0..<3 {
                let phase = (time * driftSpeed + Double(i) * 0.33).truncatingRemainder(dividingBy: 1.0)
                let alpha = sin(phase * .pi) * 0.85
                let x = w * 0.72 + CGFloat(sin(phase * 4.5 + Double(i)) * 8.0) + CGFloat(phase * 14.0)
                let y = h * 0.28 - CGFloat(phase * 44.0)
                let fontSize = (snap.sleep_stage == "N3" ? 11.5 : 9.5) + phase * 6.0
                let glyph = snap.sleep_stage == "N3" ? "Z" : "z"
                text(glyph, fontSize, .bold, rounded: true, Color(red: 0.42, green: 0.62, blue: 0.98).opacity(alpha), CGPoint(x: x, y: y))
            }
            // N2 sleep-spindle memory consolidation glints
            if snap.sleep_stage == "N2" && snap.sleep_spindle_index >= 0.50 {
                for i in 0..<3 {
                    let sp = pow(max(0.0, sin(time * 2.4 + Double(i) * 2.1)), 8.0)
                    if sp > 0.08 {
                        let sx = w * (0.24 + CGFloat(i) * 0.18)
                        let sy = h * (0.24 + CGFloat(i % 2) * 0.08)
                        text("✦", 8.5 + sp * 4.0, .bold, Color.cyan.opacity(sp * 0.85), CGPoint(x: sx, y: sy))
                    }
                }
            }

        case "rem_dream":
            // 1) Warm glowing crescent moon gently bobbing upper-left
            let moonY = h * 0.18 + CGFloat(sin(time * 0.95) * 3.8)
            let moonX = w * 0.19 + CGFloat(cos(time * 0.65) * 2.0)
            let moonHaloR: CGFloat = 14.0 + CGFloat(sin(time * 1.2) * 1.8)
            ellipse(CGRect(x: moonX - moonHaloR, y: moonY - moonHaloR, width: moonHaloR * 2, height: moonHaloR * 2),
                    Color(red: 1.0, green: 0.90, blue: 0.52).opacity(0.18))
            text("☾", 16.5, .bold, rounded: true, Color(red: 1.0, green: 0.89, blue: 0.46).opacity(0.92), CGPoint(x: moonX, y: moonY))

            // 2) Translucent dream thought-cloud + ascending tiny dream bubbles upper-right
            let cloudDriftY = CGFloat(cos(time * 0.88) * 3.4)
            let bubbleTrail: [(CGFloat, CGFloat, CGFloat, Double)] = [
                (w * 0.65, h * 0.32 + cloudDriftY * 0.35, 2.8, 0.55),
                (w * 0.70, h * 0.27 + cloudDriftY * 0.60, 4.2, 0.70),
            ]
            for (bx, by, br, ba) in bubbleTrail {
                ellipse(CGRect(x: bx - br, y: by - br, width: br * 2, height: br * 2),
                        Color(red: 0.88, green: 0.85, blue: 1.0).opacity(ba))
            }
            let cx = w * 0.78
            let cy = h * 0.17 + cloudDriftY
            out.append(.roundedRect(
                CGRect(x: cx - 17, y: cy - 11, width: 34, height: 22),
                radius: 11,
                fill: Color(red: 0.94, green: 0.92, blue: 1.0).opacity(0.84),
                stroke: Color(red: 0.64, green: 0.54, blue: 0.98).opacity(0.55),
                lineWidth: 1.1
            ))
            // Gently cycling dream motif inside the cloud (~6.5s per motif, smooth fade)
            let dreamMotifs = ["🐟", "✦", "♪", "🍚"]
            let motifCycle = (time / 6.5).truncatingRemainder(dividingBy: Double(dreamMotifs.count))
            let motifIdx = Int(floor(motifCycle)) % dreamMotifs.count
            let motifFrac = motifCycle - floor(motifCycle)
            let motifAlpha = sin(min(1.0, max(0.0, motifFrac)) * .pi)
            text(dreamMotifs[motifIdx], 11.5, .bold,
                 Color(red: 0.44, green: 0.36, blue: 0.88).opacity(0.35 + 0.65 * motifAlpha), CGPoint(x: cx, y: cy))

            // 3) Slow orbiting pastel stardust halo
            for i in 0..<6 {
                let angle = time * 0.58 + Double(i) * (.pi * 2.0 / 6.0)
                let sx = w * 0.50 + CGFloat(cos(angle)) * w * 0.41
                let sy = h * 0.34 + CGFloat(sin(angle)) * h * 0.15
                let twinkle = 0.42 + 0.58 * sin(time * 1.9 + Double(i) * 1.4)
                if i % 2 == 0 {
                    text("✦", 7.5 + twinkle * 3.0, .bold,
                         Color(red: 1.0, green: 0.88, blue: 0.48).opacity(twinkle * 0.88), CGPoint(x: sx, y: sy))
                } else {
                    let r = CGFloat(2.0 + twinkle * 1.6)
                    ellipse(CGRect(x: sx - r, y: sy - r, width: r * 2, height: r * 2),
                            Color(red: 0.68, green: 0.62, blue: 1.0).opacity(twinkle * 0.85))
                }
            }

            // 4) Soft drifting lavender sleep `z`
            for i in 0..<2 {
                let zPhase = (time * 0.32 + Double(i) * 0.5).truncatingRemainder(dividingBy: 1.0)
                let zAlpha = sin(zPhase * .pi) * 0.78
                let zx = w * 0.78 + CGFloat(sin(zPhase * 3.8 + Double(i)) * 5.0) + CGFloat(zPhase * 8.0)
                let zy = h * 0.46 - CGFloat(zPhase * 32.0)
                text("z", 9.0 + zPhase * 4.5, .bold, rounded: true,
                     Color(red: 0.58, green: 0.50, blue: 0.96).opacity(zAlpha), CGPoint(x: zx, y: zy))
            }

        case "float":
            for i in 0..<5 {
                let angle = time * 1.15 + Double(i) * (.pi * 2.0 / 5.0)
                let x = w * 0.50 + CGFloat(cos(angle)) * w * 0.40
                let y = h * 0.24 + CGFloat(sin(angle)) * h * 0.16
                let twinkle = 0.45 + 0.55 * sin(time * 4.2 + Double(i) * 1.7)
                let r = CGFloat(2.2 + twinkle * 2.0)
                ellipse(CGRect(x: x - r, y: y - r, width: r * 2, height: r * 2),
                        Color(red: 1.0, green: 0.86, blue: 0.42).opacity(twinkle * 0.9))
            }

        case "glow":
            for i in 0..<4 {
                let phase = (time * 0.65 + Double(i) * 0.25).truncatingRemainder(dividingBy: 1.0)
                let alpha = sin(phase * .pi) * 0.78
                let x = w * (0.26 + CGFloat(i) * 0.15) + CGFloat(sin(phase * 6.0) * 4.0)
                let y = h * 0.50 - CGFloat(phase * 36.0)
                let r: CGFloat = 2.4
                ellipse(CGRect(x: x - r, y: y - r, width: r * 2, height: r * 2), Color.cyan.opacity(alpha))
            }

        case "eating":
            // Rising warm food steam wisps, golden sparkles and happy munching notes
            for i in 0..<3 {
                let phase = (time * 0.62 + Double(i) * 0.33).truncatingRemainder(dividingBy: 1.0)
                let alpha = sin(phase * .pi) * 0.80
                let x = w * (0.36 + CGFloat(i) * 0.14) + CGFloat(sin(phase * 5.2 + Double(i)) * 5.5)
                let y = h * 0.56 - CGFloat(phase * 36.0)
                text("〰", 10.0 + phase * 3.5, .medium, Color.white.opacity(alpha * 0.85), CGPoint(x: x, y: y))
            }
            let yumGlyphs = ["✦", "♪", "♥", "✦"]
            for i in 0..<4 {
                let phase = (time * 0.78 + Double(i) * 0.25).truncatingRemainder(dividingBy: 1.0)
                let alpha = sin(phase * .pi) * 0.92
                let side: CGFloat = (i % 2 == 0) ? 0.21 : 0.79
                let x = w * side + CGFloat(sin(phase * 4.5 + Double(i)) * 7.0)
                let y = h * 0.38 - CGFloat(phase * 38.0)
                let col: Color = (i == 2)
                    ? Color(red: 1.0, green: 0.45, blue: 0.64)
                    : Color(red: 1.0, green: 0.74, blue: 0.22)
                text(yumGlyphs[i], 9.5 + phase * 4.0, .bold, col.opacity(alpha), CGPoint(x: x, y: y))
            }

        case "heart":
            for i in 0..<3 {
                let phase = (time * 0.58 + Double(i) * 0.33).truncatingRemainder(dividingBy: 1.0)
                let alpha = sin(phase * .pi) * 0.88
                let side: CGFloat = (i % 2 == 0) ? 0.24 : 0.77
                let x = w * side + CGFloat(sin(phase * 4.2 + Double(i)) * 6.0)
                let y = h * 0.36 - CGFloat(phase * 38.0)
                text("♥", 8.5 + phase * 4.5, .bold, Color(red: 1.0, green: 0.45, blue: 0.66).opacity(alpha), CGPoint(x: x, y: y))
            }

        case "sparkle", "idea":
            for i in 0..<4 {
                let phase = (time * 0.82 + Double(i) * 0.25).truncatingRemainder(dividingBy: 1.0)
                let alpha = sin(phase * .pi) * 0.92
                let side: CGFloat = (i % 2 == 0) ? 0.22 : 0.78
                let x = w * side + CGFloat(sin(phase * 5.0 + Double(i)) * 7.0)
                let y = h * 0.35 - CGFloat(phase * 36.0)
                text("✦", 9.0 + phase * 4.0, .bold, Color(red: 1.0, green: 0.78, blue: 0.24).opacity(alpha), CGPoint(x: x, y: y))
            }

        case "shiver":
            let phase = (time * 0.95).truncatingRemainder(dividingBy: 1.0)
            let alpha = phase < 0.8 ? 0.85 : (1.0 - phase) * 4.25
            let x = w * 0.76
            let y = h * 0.20 + CGFloat(phase * 22.0)
            ellipse(CGRect(x: x - 3.0, y: y - 4.5, width: 6.0, height: 9.0),
                    Color(red: 0.45, green: 0.78, blue: 1.0).opacity(alpha))

        case "puff":
            let pulse = 0.55 + 0.45 * sin(time * 5.2)
            text("💢", 11.0 + pulse * 2.5, .regular, Color.red.opacity(0.68 + pulse * 0.22),
                 CGPoint(x: w * 0.77, y: h * 0.17 - CGFloat(pulse * 2.5)))

        default: // "bounce", "sway"
            // Soft, slow hormone-tinted ambient accent (never strobing)
            let pulse = pow(max(0.0, sin(time * 1.2)), 6.0)
            if pulse > 0.05 {
                let isOvulatory = snap.hormone_phase == "ovulatory"
                let isAffectionate = snap.oxytocin_bond >= 0.68 && snap.hormone_phase == "luteal"
                let glyph = isAffectionate ? "♥" : "✦"
                let col: Color = isOvulatory
                    ? Color(red: 1.0, green: 0.78, blue: 0.30)
                    : (isAffectionate ? Color(red: 1.0, green: 0.48, blue: 0.68) : Color(red: 0.45, green: 0.78, blue: 1.0))
                text(glyph, 10, .bold, col.opacity(pulse * 0.72), CGPoint(x: w * 0.76, y: h * 0.16 - CGFloat(pulse * 5.0)))
            }
        }
        return out
    }
}
