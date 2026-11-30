import SwiftUI

/// Sleek, modern floating Thought & Live SSE Speech Bubble positioned cleanly above DaFeiYu's head:
/// - `.thinking`: dreamy sapphire frosted card + animated shimmer dots + dotted circular thought tail (`● ◦`)
/// - `.streaming` / `.reply`: crisp vibrant glass speech card streaming SSE tokens live with blinking cursor `▎` + speech pointer
/// - `.activity`: subtle translucent pill showing what DaFeiYu is doing right now (surfing, sleeping, eating, tools)
struct FloatingBubbleView: View {
    let bubble: FloatingBubbleState
    var onDismiss: () -> Void

    var body: some View {
        VStack(alignment: .trailing, spacing: 0) {
            switch bubble.mode {
            case .thinking:
                thinkingBubbleCard
                thoughtDotsTail
                    .padding(.trailing, 78)
                    .padding(.top, 3)

            case .streaming, .reply:
                speechReplyCard
                speechPointerTail
                    .padding(.trailing, 84)

            case .activity:
                activityWhisperPill
                thoughtDotsTail
                    .padding(.trailing, 82)
                    .padding(.top, 2)
            }
        }
        .frame(maxWidth: 330, alignment: .trailing)
    }

    // MARK: - 1. Dotted Thought Bubble (While Thinking + Live Fast-Model Summary)

    private var thinkingBubbleCard: some View {
        HStack(alignment: .center, spacing: 8) {
            TimelineView(.animation(minimumInterval: 0.28)) { timeline in
                let step = Int(timeline.date.timeIntervalSinceReferenceDate * 3.0) % 3
                HStack(spacing: 3) {
                    ForEach(0..<3, id: \.self) { i in
                        Circle()
                            .fill(Color(red: 0.22, green: 0.56, blue: 0.96).opacity(step == i ? 1.0 : 0.30))
                            .frame(width: 5.5, height: 5.5)
                            .scaleEffect(step == i ? 1.25 : 0.9)
                    }
                }
            }

            VStack(alignment: .leading, spacing: 2) {
                Text(bubble.thoughtText ?? "正在思考中…")
                    .font(.system(size: 12.5, weight: .medium, design: .rounded))
                    .foregroundStyle(.primary)
                    .fixedSize(horizontal: false, vertical: true)
                if let p = bubble.providerLabel, !p.isEmpty {
                    Text(prettyProviderName(p))
                        .font(.system(size: 9.5, weight: .medium))
                        .foregroundStyle(Color(red: 0.25, green: 0.52, blue: 0.92))
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .background(.ultraThickMaterial, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .stroke(
                    LinearGradient(
                        colors: [Color.blue.opacity(0.42), Color.cyan.opacity(0.28)],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    ),
                    lineWidth: 1.2
                )
        )
        .shadow(color: Color.blue.opacity(0.14), radius: 14, y: 5)
    }

    // MARK: - 2. Live SSE Streaming Speech Bubble

    private var speechReplyCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            // Subtle header whisper if a thinking summary preceded the reply + clean dismiss button
            HStack(alignment: .center, spacing: 6) {
                if let thought = bubble.thoughtText, !thought.isEmpty {
                    Text("💭 \(thought)")
                        .font(.system(size: 10.5))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                } else if bubble.mode == .streaming {
                    Text("大肥鱼回复中")
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(Color(red: 0.22, green: 0.52, blue: 0.95))
                }
                Spacer(minLength: 8)
                Button(action: onDismiss) {
                    Image(systemName: "xmark")
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(.secondary)
                        .frame(width: 18, height: 18)
                        .background(Color.primary.opacity(0.06), in: Circle())
                }
                .buttonStyle(.plain)
            }

            // Streaming SSE Body Text
            ScrollView {
                let display = bubble.mode == .streaming ? (bubble.contentText + " ▎") : bubble.contentText
                Text(display)
                    .font(.system(size: 13, weight: .regular, design: .rounded))
                    .lineSpacing(3.5)
                    .foregroundStyle(.primary)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 220)
            .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
        .frame(minWidth: 140, maxWidth: 320, alignment: .leading)
        .background(.ultraThickMaterial, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .stroke(
                    LinearGradient(
                        colors: [Color.white.opacity(0.55), Color.blue.opacity(0.28)],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    ),
                    lineWidth: 1.0
                )
        )
        .shadow(color: Color.black.opacity(0.16), radius: 18, y: 8)
    }

    // MARK: - 3. Compact Live Activity / Current Status Card

    private var activityWhisperPill: some View {
        HStack(alignment: .top, spacing: 8) {
            Text(bubble.contentText)
                .font(.system(size: 11.8, weight: .medium, design: .rounded))
                .lineSpacing(3)
                .foregroundStyle(.primary)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: 280, alignment: .leading)
            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 8.5, weight: .bold))
                    .foregroundStyle(.secondary)
                    .frame(width: 16, height: 16)
                    .background(Color.primary.opacity(0.06), in: Circle())
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 13)
        .padding(.vertical, 9)
        .background(.ultraThickMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .stroke(Color.blue.opacity(0.28), lineWidth: 1)
        )
        .shadow(color: Color.black.opacity(0.14), radius: 12, y: 5)
    }

    // MARK: - Bubble Tails

    private var thoughtDotsTail: some View {
        VStack(alignment: .trailing, spacing: 3) {
            Circle()
                .fill(.ultraThickMaterial)
                .overlay(Circle().stroke(Color.blue.opacity(0.25), lineWidth: 0.8))
                .frame(width: 8, height: 8)
            Circle()
                .fill(.ultraThickMaterial)
                .overlay(Circle().stroke(Color.blue.opacity(0.22), lineWidth: 0.8))
                .frame(width: 5, height: 5)
                .padding(.trailing, 5)
        }
    }

    private var speechPointerTail: some View {
        BubbleTriangle()
            .fill(.ultraThickMaterial)
            .frame(width: 14, height: 8)
            .shadow(color: Color.black.opacity(0.08), radius: 2, y: 2)
    }

    private func prettyProviderName(_ raw: String) -> String {
        if raw.contains("fast-thought") { return "Flash 速览" }
        if raw.contains("grok") { return "Grok 4.7 深度思考" }
        if raw.contains("opencode") || raw.contains("deepseek") { return "DeepSeek V4.1 Flash" }
        if raw.contains("headless") { return "无头浏览器" }
        return raw
    }
}

private struct BubbleTriangle: Shape {
    func path(in rect: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: rect.minX, y: rect.minY))
        p.addLine(to: CGPoint(x: rect.maxX, y: rect.minY))
        p.addLine(to: CGPoint(x: rect.midX, y: rect.maxY))
        p.closeSubpath()
        return p
    }
}
