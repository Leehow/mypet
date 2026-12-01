import SwiftUI

@MainActor
final class ChatHistoryLocalState: ObservableObject {
    @Published var searchText: String = ""
    @Published var draftReply: String = ""
    @Published var pendingImages: [String] = []
}

/// Dedicated macOS window showing strictly host ↔ DaFeiYu chat history
/// (excludes background self-activities like surfing, dreaming, tool forging, or config reloads).
struct ChatHistoryWindowView: View {
    @ObservedObject var client: StemUdsClient
    @ObservedObject var config: ConfigManager
    @ObservedObject var spriteBank: SpriteBank
    @ObservedObject var local: ChatHistoryLocalState
    var onTipEntry: ((ChatLogEntry) -> Void)? = nil

    private static let timeFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "MM-dd HH:mm"
        return f
    }()

    var body: some View {
        VStack(spacing: 0) {
            // Header + Search Bar
            HStack(spacing: 10) {
                if let img = spriteBank.sprite(for: .active_happy)?.image {
                    Image(nsImage: img)
                        .resizable()
                        .interpolation(.high)
                        .aspectRatio(contentMode: .fit)
                        .frame(width: 34, height: 34)
                }
                VStack(alignment: .leading, spacing: 1) {
                    Text("和\(config.petName)的聊天记录")
                        .font(.system(size: 14, weight: .bold, design: .rounded))
                    Text("仅保留你们之间的对话，共 \(filteredMessages.count) 条")
                        .font(.system(size: 11))
                        .foregroundStyle(.secondary)
                }
                Spacer()

                HStack(spacing: 5) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 11))
                        .foregroundStyle(.secondary)
                    TextField("搜索聊天…", text: $local.searchText)
                        .textFieldStyle(.plain)
                        .font(.system(size: 12))
                        .frame(width: 120)
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(Color.primary.opacity(0.06), in: Capsule())

                Button("清空") {
                    client.clearChatHistory()
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .disabled(client.messages.isEmpty)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(Color.blue.opacity(0.06))

            Divider()

            // Conversation List
            if filteredMessages.isEmpty {
                VStack(spacing: 10) {
                    Spacer()
                    Image(systemName: "bubble.left.and.bubble.right")
                        .font(.system(size: 32))
                        .foregroundStyle(.secondary.opacity(0.5))
                    Text(client.messages.isEmpty ? "还没有聊天记录呢，双击大肥鱼聊聊吧~" : "没有匹配「\(local.searchText)」的聊天记录")
                        .font(.system(size: 13, design: .rounded))
                        .foregroundStyle(.secondary)
                    Spacer()
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 12) {
                            ForEach(filteredMessages) { entry in
                                chatRow(entry)
                                    .id(entry.id)
                            }
                        }
                        .padding(14)
                    }
                    .onAppear {
                        if let last = filteredMessages.last {
                            proxy.scrollTo(last.id, anchor: .bottom)
                        }
                    }
                    .onChange(of: client.messages.count) { _, _ in
                        if let last = filteredMessages.last {
                            withAnimation(.easeOut(duration: 0.2)) {
                                proxy.scrollTo(last.id, anchor: .bottom)
                            }
                        }
                    }
                }
            }

            Divider()

            // Pending pasted / attached images preview strip
            if !local.pendingImages.isEmpty {
                PendingImageAttachmentStrip(imagePaths: local.pendingImages) { path in
                    local.pendingImages.removeAll { $0 == path }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 6)
                .background(Color.blue.opacity(0.04))
            }

            // Quick Reply Input Bar
            HStack(spacing: 8) {
                Button {
                    attachOrPasteImage()
                } label: {
                    Image(systemName: local.pendingImages.isEmpty ? "photo.badge.plus" : "photo.stack.fill")
                        .font(.system(size: 16, weight: .medium))
                        .foregroundStyle(local.pendingImages.isEmpty ? Color.secondary : Color.blue)
                }
                .buttonStyle(.plain)
                .help("粘贴剪贴板图片（⌘V）或选择本地图片")

                TextField("继续跟\(config.petName)聊两句，支持 ⌘V 粘贴图片…", text: $local.draftReply)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13, design: .rounded))
                    .onSubmit { sendDraft() }

                Button(action: sendDraft) {
                    Image(systemName: "arrow.up.circle.fill")
                        .font(.system(size: 22))
                        .foregroundStyle(canSend ? Color.blue : Color.secondary.opacity(0.35))
                }
                .buttonStyle(.plain)
                .disabled(!canSend)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(Color.primary.opacity(0.03))
        }
        .frame(minWidth: 440, minHeight: 500)
    }

    private var filteredMessages: [ChatLogEntry] {
        let q = local.searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if q.isEmpty {
            return client.messages
        }
        return client.messages.filter { $0.text.lowercased().contains(q) }
    }

    private var canSend: Bool {
        !local.draftReply.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !local.pendingImages.isEmpty
    }

    private func attachOrPasteImage() {
        let paths: [String]
        if ClipboardImageHelper.clipboardHasImage() {
            paths = ClipboardImageHelper.saveClipboardImages(petHome: config.petHome)
        } else {
            paths = ClipboardImageHelper.pickImagesViaOpenPanel(petHome: config.petHome)
        }
        for p in paths where !local.pendingImages.contains(p) {
            local.pendingImages.append(p)
        }
    }

    private func sendDraft() {
        let text = local.draftReply.trimmingCharacters(in: .whitespacesAndNewlines)
        let imgs = local.pendingImages
        guard !text.isEmpty || !imgs.isEmpty else { return }
        local.draftReply = ""
        local.pendingImages = []
        client.sendUserPrompt(text, imagePaths: imgs)
    }

    @ViewBuilder
    private func chatRow(_ entry: ChatLogEntry) -> some View {
        HStack(alignment: .bottom, spacing: 8) {
            if entry.isUser {
                Spacer(minLength: 56)
                VStack(alignment: .trailing, spacing: 4) {
                    if !entry.imagePaths.isEmpty {
                        ExtractedImageStripView(imagePaths: entry.imagePaths, compact: true)
                            .frame(maxWidth: 300, alignment: .trailing)
                    }
                    Text(entry.text)
                        .font(.system(size: 13, design: .rounded))
                        .lineSpacing(3)
                        .foregroundStyle(.white)
                        .textSelection(.enabled)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .background(
                            LinearGradient(
                                colors: [Color(red: 0.20, green: 0.54, blue: 0.96), Color(red: 0.30, green: 0.44, blue: 0.94)],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            ),
                            in: RoundedRectangle(cornerRadius: 15, style: .continuous)
                        )
                    Text(Self.timeFormatter.string(from: entry.timestamp))
                        .font(.system(size: 9.5))
                        .foregroundStyle(.secondary)
                }
            } else {
                if let img = spriteBank.sprite(for: PetEmotion.fromPoseHint(entry.mood, isSurfing: false))?.image {
                    Image(nsImage: img)
                        .resizable()
                        .interpolation(.high)
                        .aspectRatio(contentMode: .fit)
                        .frame(width: 28, height: 28)
                }
                VStack(alignment: .leading, spacing: 5) {
                    inlineMarkdown(entry.text)
                        .font(.system(size: 13, design: .rounded))
                        .lineSpacing(3.5)
                        .foregroundStyle(.primary)
                        .textSelection(.enabled)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 15, style: .continuous))
                    if !entry.imagePaths.isEmpty {
                        ExtractedImageStripView(imagePaths: entry.imagePaths, compact: false)
                            .frame(maxWidth: 360, alignment: .leading)
                    }
                    HStack(spacing: 8) {
                        Text(Self.timeFormatter.string(from: entry.timestamp))
                            .font(.system(size: 9.5))
                            .foregroundStyle(.secondary)
                        let alreadyTipped = entry.tippedCoins > 0 || client.tippedMessageIds.contains(entry.tipKey)
                        Button {
                            if let cb = onTipEntry {
                                cb(entry)
                            } else {
                                client.sendTip(amount: 10, messageId: entry.tipKey, excerpt: entry.text)
                            }
                        } label: {
                            HStack(spacing: 3) {
                                Text(alreadyTipped ? "✨" : "🐚")
                                    .font(.system(size: 9.5))
                                Text(alreadyTipped ? "已投币 +10" : "投币")
                                    .font(.system(size: 9.8, weight: .semibold, design: .rounded))
                            }
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(
                                alreadyTipped ? Color.orange.opacity(0.18) : Color.orange.opacity(0.10),
                                in: Capsule()
                            )
                            .foregroundStyle(Color(red: 0.82, green: 0.46, blue: 0.05))
                        }
                        .buttonStyle(.plain)
                        .disabled(alreadyTipped)
                        .help(alreadyTipped ? "已给这条回复投过 10 枚贝壳币啦~" : "点一下给大肥鱼投 10 枚贝壳币 + 多巴胺奖励！")
                    }
                }
                Spacer(minLength: 48)
            }
        }
    }

    private func inlineMarkdown(_ raw: String) -> Text {
        let opts = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace
        )
        if let attr = try? AttributedString(markdown: raw, options: opts) {
            return Text(attr)
        }
        return Text(raw)
    }
}
