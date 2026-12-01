import AppKit
import SwiftUI

/// Sleek, modern floating Thought & Live SSE Speech Bubble positioned cleanly above DaFeiYu's head:
/// - `.thinking`: dreamy sapphire frosted card + animated shimmer dots + dotted circular thought tail (`● ◦`)
/// - `.streaming` / `.reply`: crisp vibrant glass speech card with LIVE Markdown rendering (**bold**, `code`, lists, headings) + blinking cursor `▎`
/// - `.activity`: subtle translucent card showing what DaFeiYu is doing right now
struct FloatingBubbleView: View {
    let bubble: FloatingBubbleState
    var isPinned: Bool = false
    var isSpeaking: Bool = false
    var isSynthesizingSpeech: Bool = false
    var onToggleSpeak: (() -> Void)? = nil
    var walletCoins: Int = 20
    var isTipped: Bool = false
    var onTip: (() -> Void)? = nil
    var onOpenShop: (() -> Void)? = nil
    var onHoverChanged: (Bool) -> Void = { _ in }
    var onPinBubble: () -> Void = {}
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
        .frame(maxWidth: 336, alignment: .trailing)
        .onHover { hovering in
            onHoverChanged(hovering)
        }
        .simultaneousGesture(
            TapGesture().onEnded {
                onPinBubble()
            }
        )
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
            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 8.5, weight: .bold))
                    .foregroundStyle(.secondary)
                    .frame(width: 16, height: 16)
                    .background(Color.primary.opacity(0.06), in: Circle())
            }
            .buttonStyle(.plain)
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

    // MARK: - 2. Live SSE Streaming Speech Bubble with Full Markdown Rendering

    private var speechReplyCard: some View {
        VStack(alignment: .leading, spacing: 6) {
            // Subtle header whisper + clean dismiss button
            HStack(alignment: .center, spacing: 6) {
                if bubble.providerLabel == "proactive" {
                    Text("💬 凑过来找你聊两句")
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(Color(red: 0.24, green: 0.52, blue: 0.92))
                } else if let thought = bubble.thoughtText, !thought.isEmpty {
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
                if isPinned {
                    Image(systemName: "pin.fill")
                        .font(.system(size: 8.5))
                        .foregroundStyle(Color.blue.opacity(0.65))
                }
                if bubble.mode == .reply, let toggleSpeak = onToggleSpeak {
                    Button(action: toggleSpeak) {
                        Group {
                            if isSynthesizingSpeech {
                                ProgressView()
                                    .controlSize(.mini)
                                    .scaleEffect(0.65)
                            } else {
                                Image(systemName: isSpeaking ? "speaker.wave.2.fill" : "speaker.wave.1")
                                    .font(.system(size: 9.5, weight: .semibold))
                                    .foregroundStyle(isSpeaking ? Color.blue : Color.secondary)
                            }
                        }
                        .frame(width: 18, height: 18)
                        .background((isSpeaking ? Color.blue.opacity(0.14) : Color.primary.opacity(0.06)), in: Circle())
                    }
                    .buttonStyle(.plain)
                    .help(isSpeaking ? "停止大肥鱼朗读" : "让大肥鱼朗读这条回复")
                }
                Button(action: onDismiss) {
                    Image(systemName: "xmark")
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(.secondary)
                        .frame(width: 18, height: 18)
                        .background(Color.primary.opacity(0.06), in: Circle())
                }
                .buttonStyle(.plain)
            }

            // Streaming SSE Markdown Body Text
            ScrollView {
                MarkdownBubbleContent(
                    markdown: bubble.contentText,
                    isStreaming: bubble.mode == .streaming
                )
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: bubble.imagePaths.isEmpty ? 240 : 155)
            .fixedSize(horizontal: false, vertical: true)

            if !bubble.imagePaths.isEmpty {
                ExtractedImageStripView(imagePaths: bubble.imagePaths, compact: true)
            }

            // Bottom AI-response style Tip (`🐚 投币`) action row (`1A`: +10 Shell Coins + Dopamine!)
            if bubble.mode == .reply, let tipAction = onTip {
                HStack(spacing: 8) {
                    if let openShop = onOpenShop {
                        Button(action: openShop) {
                            HStack(spacing: 3) {
                                Text("🐚")
                                    .font(.system(size: 10))
                                Text("\(walletCoins)")
                                    .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                    .foregroundStyle(.secondary)
                            }
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2.5)
                            .background(Color.primary.opacity(0.05), in: Capsule())
                        }
                        .buttonStyle(.plain)
                        .help("打开大肥鱼的小卖部与贝壳钱包")
                    }
                    Spacer()
                    Button(action: tipAction) {
                        HStack(spacing: 4) {
                            Text(isTipped ? "✨" : "🐚")
                                .font(.system(size: 10.5))
                            Text(isTipped ? "已投币 +10" : "投币 +10")
                                .font(.system(size: 10.5, weight: .semibold, design: .rounded))
                        }
                        .padding(.horizontal, 9)
                        .padding(.vertical, 3.5)
                        .background(
                            isTipped
                                ? Color.orange.opacity(0.18)
                                : Color(red: 0.96, green: 0.62, blue: 0.14).opacity(0.14),
                            in: Capsule()
                        )
                        .overlay(
                            Capsule()
                                .stroke(
                                    isTipped ? Color.orange.opacity(0.50) : Color.orange.opacity(0.32),
                                    lineWidth: 0.9
                                )
                        )
                        .foregroundStyle(isTipped ? Color(red: 0.80, green: 0.44, blue: 0.04) : Color(red: 0.85, green: 0.48, blue: 0.06))
                    }
                    .buttonStyle(.plain)
                    .disabled(isTipped)
                    .help(isTipped ? "已给这条回复投过 10 枚贝壳币啦~" : "给大肥鱼投 10 枚贝壳币 + 多巴胺奖励，她自己攒够就会去小卖部买吃的！")
                }
                .padding(.top, 2)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
        .frame(minWidth: 148, maxWidth: 326, alignment: .leading)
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
            ScrollView {
                Text(bubble.contentText)
                    .font(.system(size: 11.8, weight: .medium, design: .rounded))
                    .lineSpacing(3.5)
                    .foregroundStyle(.primary)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .animation(nil, value: bubble.contentText)
            }
            .frame(maxWidth: 292, maxHeight: 220)
            .fixedSize(horizontal: false, vertical: true)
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
        if raw == "terminal-limb" { return "本机终端操控" }
        if raw == "grok-x-search" { return "Grok · X 实时搜索" }
        if raw == "grok-web-search" { return "Grok · 全网实时搜索" }
        if raw == "headless-web-search" { return "无头浏览器 · 全网搜索" }
        if raw == "jev-filter" { return "Jev 极速筛选" }
        if raw == "llm-filter" { return "模型筛选结果" }
        if raw == "decision-filter" { return "智能筛选结果" }
        if raw == "headless-cdp" { return "无头浏览器 · 精读网页" }
        if raw == "skill-route" { return "技能路由" }
        if raw.contains("fast-thought") { return "Flash 速览" }
        if raw.contains("grok") { return "Grok 4.7 深度思考" }
        if raw.contains("opencode") || raw.contains("deepseek") { return "DeepSeek V4.1 Flash" }
        if raw.contains("openai") { return "OpenAI 兼容" }
        if raw.contains("headless") { return "无头浏览器" }
        if raw == "proactive" { return "主动搭话" }
        return raw
    }
}

/// Lightweight, streaming-safe Markdown renderer for macOS desktop speech bubbles.
/// Cleanly renders **bold**, *italic*, `inline code`, [links](url), headings, bullet lists, and fenced code blocks.
private struct MarkdownBubbleContent: View {
    let markdown: String
    let isStreaming: Bool

    private enum Block {
        case heading(level: Int, text: String)
        case bullet(text: String)
        case numbered(prefix: String, text: String)
        case codeBlock(code: String)
        case paragraph(text: String)
    }

    var body: some View {
        let blocks = parseBlocks(markdown)
        VStack(alignment: .leading, spacing: 5) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { idx, block in
                let isLast = (idx == blocks.count - 1)
                let suffix = (isStreaming && isLast) ? " ▎" : ""
                switch block {
                case .heading(let level, let text):
                    inlineMarkdownText(text + suffix)
                        .font(.system(size: level <= 2 ? 13.5 : 13.0, weight: .bold, design: .rounded))
                        .foregroundStyle(.primary)
                        .padding(.top, idx == 0 ? 0 : 2)

                case .bullet(let text):
                    HStack(alignment: .top, spacing: 6) {
                        Text("•")
                            .font(.system(size: 13, weight: .bold))
                            .foregroundStyle(Color(red: 0.25, green: 0.55, blue: 0.95))
                        inlineMarkdownText(text + suffix)
                            .font(.system(size: 12.8, weight: .regular, design: .rounded))
                            .lineSpacing(3)
                            .foregroundStyle(.primary)
                    }

                case .numbered(let prefix, let text):
                    HStack(alignment: .top, spacing: 5) {
                        Text(prefix)
                            .font(.system(size: 12.5, weight: .semibold, design: .rounded))
                            .foregroundStyle(Color(red: 0.25, green: 0.55, blue: 0.95))
                        inlineMarkdownText(text + suffix)
                            .font(.system(size: 12.8, weight: .regular, design: .rounded))
                            .lineSpacing(3)
                            .foregroundStyle(.primary)
                    }

                case .codeBlock(let code):
                    Text(code + suffix)
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(.primary)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 6)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Color.primary.opacity(0.07), in: RoundedRectangle(cornerRadius: 8, style: .continuous))

                case .paragraph(let text):
                    inlineMarkdownText(text + suffix)
                        .font(.system(size: 13, weight: .regular, design: .rounded))
                        .lineSpacing(3.5)
                        .foregroundStyle(.primary)
                }
            }
        }
    }

    private func inlineMarkdownText(_ raw: String) -> Text {
        let opts = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace
        )
        if let attr = try? AttributedString(markdown: raw, options: opts) {
            return Text(attr)
        }
        return Text(raw)
    }

    private func parseBlocks(_ raw: String) -> [Block] {
        let lines = raw.components(separatedBy: "\n")
        var blocks: [Block] = []
        var paraLines: [String] = []
        var inCode = false
        var codeLines: [String] = []

        func flushPara() {
            if !paraLines.isEmpty {
                blocks.append(.paragraph(text: paraLines.joined(separator: "\n")))
                paraLines.removeAll()
            }
        }

        for line in lines {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("```") {
                flushPara()
                if inCode {
                    blocks.append(.codeBlock(code: codeLines.joined(separator: "\n")))
                    codeLines.removeAll()
                    inCode = false
                } else {
                    inCode = true
                }
                continue
            }
            if inCode {
                codeLines.append(line)
                continue
            }
            if trimmed.isEmpty {
                flushPara()
                continue
            }
            if trimmed.hasPrefix("### ") {
                flushPara()
                blocks.append(.heading(level: 3, text: String(trimmed.dropFirst(4))))
            } else if trimmed.hasPrefix("## ") {
                flushPara()
                blocks.append(.heading(level: 2, text: String(trimmed.dropFirst(3))))
            } else if trimmed.hasPrefix("# ") {
                flushPara()
                blocks.append(.heading(level: 1, text: String(trimmed.dropFirst(2))))
            } else if trimmed.hasPrefix("- ") || trimmed.hasPrefix("* ") || trimmed.hasPrefix("• ") {
                flushPara()
                let content = String(trimmed.dropFirst(2)).trimmingCharacters(in: .whitespaces)
                blocks.append(.bullet(text: content))
            } else if let dotRange = trimmed.range(of: ". "),
                      dotRange.lowerBound > trimmed.startIndex,
                      trimmed[..<dotRange.lowerBound].allSatisfy({ $0.isNumber }) {
                flushPara()
                let prefix = String(trimmed[...dotRange.lowerBound])
                let content = String(trimmed[dotRange.upperBound...])
                blocks.append(.numbered(prefix: prefix, text: content))
            } else {
                paraLines.append(trimmed)
            }
        }
        if inCode && !codeLines.isEmpty {
            blocks.append(.codeBlock(code: codeLines.joined(separator: "\n")))
        }
        flushPara()
        if blocks.isEmpty && isStreaming {
            blocks.append(.paragraph(text: ""))
        }
        return blocks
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

/// Interactive horizontal thumbnail gallery for PDF/PPTX figures extracted inside Seatbelt sandbox.
/// Click any thumbnail to open full-res in macOS Preview, or click "打开文件夹" to reveal all in Finder!
struct ExtractedImageStripView: View {
    let imagePaths: [String]
    var compact: Bool = true

    private var existingPaths: [String] {
        imagePaths.filter { FileManager.default.fileExists(atPath: $0) }
    }

    var body: some View {
        let valid = existingPaths
        if !valid.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                ScrollView(.horizontal, showsIndicators: true) {
                    HStack(spacing: 8) {
                        ForEach(valid, id: \.self) { path in
                            thumbnailButton(path: path)
                        }
                    }
                    .padding(.vertical, 2)
                }

                HStack(spacing: 6) {
                    Image(systemName: "photo.on.rectangle.angled")
                        .font(.system(size: 10))
                        .foregroundStyle(Color(red: 0.22, green: 0.52, blue: 0.94))
                    Text("已提取 \(valid.count) 张图 · 点击放大")
                        .font(.system(size: 10, design: .rounded))
                        .foregroundStyle(.secondary)
                    Spacer(minLength: 4)
                    Button {
                        if let first = valid.first {
                            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: first)])
                        }
                    } label: {
                        HStack(spacing: 3) {
                            Image(systemName: "folder")
                                .font(.system(size: 9.5))
                            Text("打开文件夹")
                                .font(.system(size: 10, weight: .medium, design: .rounded))
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(Color.blue.opacity(0.12), in: Capsule())
                        .foregroundStyle(Color(red: 0.16, green: 0.46, blue: 0.90))
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.top, 2)
        }
    }

    @ViewBuilder
    private func thumbnailButton(path: String) -> some View {
        let thumbW: CGFloat = compact ? 124 : 162
        let thumbH: CGFloat = compact ? 90 : 114
        let label = prettyLabel(for: path)
        Button {
            NSWorkspace.shared.open(URL(fileURLWithPath: path))
        } label: {
            ZStack(alignment: .bottomLeading) {
                if let img = NSImage(contentsOfFile: path) {
                    Image(nsImage: img)
                        .resizable()
                        .interpolation(.high)
                        .aspectRatio(contentMode: .fit)
                        .frame(width: thumbW, height: thumbH)
                        .background(Color.white)
                } else {
                    RoundedRectangle(cornerRadius: 8)
                        .fill(Color.secondary.opacity(0.12))
                        .frame(width: thumbW, height: thumbH)
                        .overlay(Image(systemName: "photo").foregroundStyle(.secondary))
                }
                Text(label)
                    .font(.system(size: 9, weight: .semibold, design: .rounded))
                    .foregroundStyle(.white)
                    .lineLimit(1)
                    .padding(.horizontal, 5)
                    .padding(.vertical, 2)
                    .background(Color.black.opacity(0.62), in: Capsule())
                    .padding(4)
            }
            .frame(width: thumbW, height: thumbH)
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .stroke(Color.blue.opacity(0.28), lineWidth: 1)
            )
            .shadow(color: Color.black.opacity(0.08), radius: 3, y: 1)
        }
        .buttonStyle(.plain)
        .help("点击用「预览」打开原图：\(URL(fileURLWithPath: path).lastPathComponent)")
    }

    private func prettyLabel(for path: String) -> String {
        let stem = URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent
        return stem
            .replacingOccurrences(of: "_composite", with: "")
            .replacingOccurrences(of: "_", with: " ")
    }
}
