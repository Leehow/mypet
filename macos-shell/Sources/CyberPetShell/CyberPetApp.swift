import AppKit
import Combine
import SwiftUI

@main
struct CyberPetShellApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) var appDelegate

    var body: some Scene {
        MenuBarExtra("大肥鱼", systemImage: "fish.circle.fill") {
            Button("显示/收起输入框") {
                appDelegate.toggleBubble()
            }
            Button("💬 查看聊天历史记录…") {
                appDelegate.openChatHistoryWindow()
            }
            Button("🐚 小卖部与贝壳钱包…") {
                appDelegate.openShopWindow()
            }
            Button("📈 查看激素 · 心跳与睡眠监测…") {
                appDelegate.openEndocrineDashboardWindow()
            }
            Button("🎯 重置大肥鱼位置") {
                appDelegate.resetPetPosition()
            }
            Button("⚙ 设置与模型配置 (OpenAI 兼容 / 语音 / 更多)…") {
                appDelegate.openSettingsWindow(isOnboarding: false)
            }
            Button(appDelegate.client.remoteStatus.enabled ? "📱 DeepWood 远程控制（\(appDelegate.client.remoteStatus.status)）…" : "📱 DeepWood 远程控制…") {
                appDelegate.openRemoteSettingsWindow()
            }
            if let pairUrl = appDelegate.client.remoteStatus.pairUrl, appDelegate.client.remoteStatus.enabled {
                Button("📋 复制 DeepWood 配对链接") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(pairUrl, forType: .string)
                    appDelegate.client.showSideToast("📋 已复制 DeepWood 配对链接！")
                }
            }
            Button(appDelegate.config.ttsEnabled ? "🔊 语音播报：已开启 (点击静音)" : "🔇 语音播报：已关闭 (点击开启)") {
                appDelegate.toggleTtsEnabled()
            }
            Menu(appDelegate.mediaMenuTitle()) {
                Text("当前状态：\(appDelegate.mediaStateSummary())")
                Divider()
                Button("🎵 邀请一起听歌") {
                    appDelegate.inviteMusicCompanion()
                }
                Button("🍿 邀请一起看视频") {
                    appDelegate.inviteVideoCompanion()
                }
                if appDelegate.client.mediaCompanion.isActive {
                    Button("⏹ 结束当前一起听/看") {
                        appDelegate.leaveMediaCompanion()
                    }
                }
                Divider()
                Button(appDelegate.config.musicListeningEnabled ? "👂 被动系统音频感知：\(appDelegate.audioListener.statusHint) (点击关闭)" : "👂 被动系统音频感知：已关闭 (点击开启)") {
                    appDelegate.toggleMusicListening()
                }
            }
            Menu(appDelegate.client.situationState.isPrivacyPaused ? "🙈 隐私暂停：已闭眼捂耳" : "🛡️ 隐私管理（闭眼捂耳）") {
                if appDelegate.client.situationState.isPrivacyPaused {
                    Button("👀 立即恢复桌面与听觉感知") {
                        appDelegate.client.setPrivacyPause(paused: false, clearCache: false)
                    }
                } else {
                    Button("🙈 隐私暂停 30 分钟（闭眼捂耳）") {
                        appDelegate.client.setPrivacyPause(paused: true, durationSecs: 1800, clearCache: true)
                    }
                    Button("🙈 隐私暂停（直到手动恢复）") {
                        appDelegate.client.setPrivacyPause(paused: true, durationSecs: nil, clearCache: true)
                    }
                }
                Divider()
                Button("🧹 清空临时视频帧与情景轨迹缓存") {
                    appDelegate.client.setPrivacyPause(paused: appDelegate.client.situationState.isPrivacyPaused, durationSecs: nil, clearCache: true)
                }
            }
            Divider()
            Button("🌐 让大肥鱼无头浏览器静默冲浪") {
                appDelegate.spriteBank.triggerTemporaryEmotion(.surfing_idle, durationSecs: 8.0)
                appDelegate.client.sendCommand(["action": "trigger_silent_surf"])
            }
            Menu("👗 切换外观形象") {
                ForEach(PetSkin.allCases) { skin in
                    Button("\(skin.icon) \(skin.shortName)\(appDelegate.spriteBank.activeSkin == skin ? " ✓" : "")") {
                        appDelegate.selectSkin(skin)
                    }
                }
            }
            Menu("🧠 切换思考模型") {
                Button("自动模式 (优先已配置模型)") {
                    appDelegate.client.sendCommand(["action": "switch_llm_provider", "provider": "auto"])
                }
                Button("OpenAI 兼容模型 (openai-compat)") {
                    appDelegate.client.sendCommand(["action": "switch_llm_provider", "provider": "openai-compat"])
                }
                Button("本地离线模式") {
                    appDelegate.client.sendCommand(["action": "switch_llm_provider", "provider": "offline"])
                }
                Divider()
                Button("Grok 4.7 (grok-cli · 更多)") {
                    appDelegate.client.sendCommand(["action": "switch_llm_provider", "provider": "grok-cli"])
                }
                Button("DeepSeek V4.1 Flash (opencode-go · 更多)") {
                    appDelegate.client.sendCommand(["action": "switch_llm_provider", "provider": "opencode-go"])
                }
            }
            Divider()
            Button("退出大肥鱼") {
                NSApp.terminate(nil)
            }
        }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let config = ConfigManager()
    let client = StemUdsClient()
    let audioListener = SystemAudioListener()
    lazy var ttsManager = TtsVoiceManager(petHome: config.petHome)
    lazy var spriteBank = SpriteBank(
        customSpritesDir: config.customSpritesDir,
        initialSkin: PetSkin(rawValue: config.activeSkin) ?? .deepseek
    )
    private lazy var daemon = DaemonSupervisor(petHome: config.petHome)

    private var panel: PetPanel?
    private var settingsWindow: NSWindow?
    private var chatHistoryWindow: NSWindow?
    private var endocrineWindow: NSWindow?
    private var shopWindow: NSWindow?
    private var perception: DesktopPerceptionManager?
    private var watchTogether: WatchTogetherManager?
    private var screenGlance: ScreenGlanceManager?
    private var ghostOverlay: GhostCursorOverlayController?
    private var cancellables = Set<AnyCancellable>()
    private let expansionStore = BubbleExpansionStore()
    private let bubbleLocalState = EmotionBubbleLocalState()
    private let avatarLocalState = PetAvatarLocalState()
    private let settingsLocalState = SettingsLocalState()
    private let chatHistoryLocalState = ChatHistoryLocalState()
    private let endocrineLocalState = EndocrineDashboardLocalState()
    private let shopLocalState = ShopWalletLocalState()
    private var pasteMonitor: Any?

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)
        config.syncLaunchAtLoginOnStartup()

        daemon.ensureDaemonRunning()
        client.onAssistantSpeechReady = { [weak self] text, isProactiveOrInteraction in
            guard let self = self else { return }
            guard self.config.ttsEnabled else { return }
            if isProactiveOrInteraction && !self.config.ttsSpeakProactive { return }
            if !isProactiveOrInteraction && !self.config.ttsSpeakReplies { return }
            // Never let a background proactive nudge interrupt DaFeiYu while she is still finishing a reply!
            if isProactiveOrInteraction && (self.ttsManager.isSpeaking || self.ttsManager.isSynthesizing) {
                return
            }
            self.ttsManager.speak(text: text, config: self.config, snapshot: self.client.snapshot, force: false)
        }
        client.start()

        let perceptionMgr = DesktopPerceptionManager(client: client)
        perceptionMgr.start()
        self.perception = perceptionMgr

        audioListener.attach(client: client)
        if config.musicListeningEnabled {
            audioListener.start()
        }
        self.watchTogether = WatchTogetherManager(
            client: client,
            audioListener: audioListener,
            petHome: URL(fileURLWithPath: config.petHome)
        )

        self.screenGlance = ScreenGlanceManager(
            client: client,
            config: config,
            petHome: URL(fileURLWithPath: config.petHome)
        )

        let ghost = GhostCursorOverlayController(client: client)
        self.ghostOverlay = ghost

        let screenFrame = (NSScreen.main ?? NSScreen.screens.first)?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1280, height: 800)
        let panelWidth: CGFloat = 390
        let panelHeight: CGFloat = 640
        // Keep generous clearance above macOS Dock so the minimal input capsule is never clipped!
        let origin = NSPoint(
            x: screenFrame.maxX - panelWidth - 40,
            y: screenFrame.minY + 120
        )
        let petPanel = PetPanel(contentRect: NSRect(origin: origin, size: NSSize(width: panelWidth, height: panelHeight)))
        petPanel.petDisplaySize = CGFloat(config.petSize)
        petPanel.alphaLookup = { [weak self] localPt, panelSize in
            guard let self = self else { return 0.0 }
            return self.spriteBank.alphaAt(
                panelPoint: localPt,
                panelSize: panelSize,
                petSize: CGFloat(self.config.petSize)
            )
        }
        petPanel.onDismissInputBar = { [weak self] in
            Task { @MainActor in
                withAnimation(.easeOut(duration: 0.18)) {
                    self?.expansionStore.isExpanded = false
                    self?.bubbleLocalState.showExtrasDrawer = false
                }
            }
        }
        petPanel.onClickedOutsideBubble = { [weak self] in
            Task { @MainActor in
                self?.client.armBubbleAutoHideCountdown(reason: "clicked_elsewhere")
            }
        }

        let contextActions = PetContextActions(
            onInspectActivity: { [weak self] in
                self?.avatarLocalState.triggerBounce(strength: 0.95)
                if let self = self {
                    self.ttsManager.playCuteSfx(.pop, enabled: self.config.ttsCuteSfxEnabled, volume: self.config.ttsVolume)
                }
                self?.client.sendCommand(["action": "query_current_status"])
            },
            onPet: { [weak self] in
                self?.avatarLocalState.triggerBounce(strength: 1.1)
                if let self = self {
                    self.ttsManager.playCuteSfx(.pet, enabled: self.config.ttsCuteSfxEnabled, volume: self.config.ttsVolume)
                }
                self?.spriteBank.triggerTemporaryExpression("aff_pat_enjoy", durationSecs: 4.5)
                self?.client.sendPetted(intensity: 0.9)
            },
            onToggleInput: { [weak self] in
                self?.avatarLocalState.triggerBounce(strength: 0.75)
                self?.toggleBubble()
            },
            onOpenChatHistory: { [weak self] in self?.openChatHistoryWindow() },
            onOpenEndocrineDashboard: { [weak self] in self?.openEndocrineDashboardWindow() },
            onOpenShop: { [weak self] in self?.openShopWindow() },
            walletCoins: { [weak self] in self?.client.snapshot.shell_coins ?? 20 },
            onOpenSettings: { [weak self] in self?.openSettingsWindow(isOnboarding: false) },
            onOpenRemoteSettings: { [weak self] in self?.openRemoteSettingsWindow() },
            remoteStatusSummary: { [weak self] in
                guard let rs = self?.client.remoteStatus else { return "未开启" }
                if !rs.enabled { return "未开启" }
                switch rs.status {
                case "paired": return "手机在线"
                case "ready": return "待配对"
                case "connecting": return "连接中"
                default: return rs.status
                }
            },
            onSwitchModel: { [weak self] provider in
                self?.client.sendCommand(["action": "switch_llm_provider", "provider": provider])
            },
            onToggleTts: { [weak self] in self?.toggleTtsEnabled() },
            isTtsEnabled: { [weak self] in self?.config.ttsEnabled ?? false },
            onSelectSkin: { [weak self] skin in self?.selectSkin(skin) },
            onPreviewExpression: { [weak self] exprId in
                self?.spriteBank.triggerTemporaryExpression(exprId, durationSecs: 8.0)
            },
            onRandomExpression: { [weak self] in
                self?.spriteBank.triggerRandomExpression(durationSecs: 8.0)
            },
            onSurfNow: { [weak self] in
                self?.spriteBank.triggerTemporaryExpression("cur_browse_tablet", durationSecs: 10.0)
                self?.client.sendCommand(["action": "trigger_silent_surf"])
            },
            onSleep: { [weak self] in
                self?.spriteBank.temporaryOverrideId = nil
                self?.client.sendCommand(["action": "trigger_sleep"])
            },
            onDream: { [weak self] in
                self?.spriteBank.temporaryOverrideId = nil
                self?.client.sendCommand(["action": "trigger_dream_analysis"])
            },
            onWake: { [weak self] in self?.client.sendCommand(["action": "trigger_wake"]) },
            onOvertime: { [weak self] in self?.client.sendOvertime(hours: 1) },
            onResetPosition: { [weak self] in self?.resetPetPosition() },
            onQuit: { NSApp.terminate(nil) },
            onMenuStateChanged: { [weak petPanel] isOpen in
                petPanel?.contextMenuOpen = isOpen
            },
            onDropTargetedChanged: { [weak self] targeted in
                Task { @MainActor in
                    self?.avatarLocalState.isDropTargeted = targeted
                }
            },
            onFilesDropped: { [weak self] ticket, paths in
                let names = paths.map { URL(fileURLWithPath: $0).lastPathComponent }.joined(separator: ", ")
                self?.client.sendUserPrompt("大肥鱼帮我看看拖给你的文件：\(names)", ticket: ticket)
            }
        )

        let rootView = PetFloatingStageView(
            client: client,
            config: config,
            spriteBank: spriteBank,
            ttsManager: ttsManager,
            audioListener: audioListener,
            expansion: expansionStore,
            bubbleLocalState: bubbleLocalState,
            avatarLocalState: avatarLocalState,
            contextActions: contextActions,
            onMoveWindow: { [weak petPanel] delta in
                guard let p = petPanel else { return }
                var next = p.frame.origin
                next.x += delta.width
                next.y -= delta.height
                p.setFrameOrigin(next)
            },
            onOpenSettings: { [weak self] in
                self?.openSettingsWindow(isOnboarding: false)
            },
            onOpenShop: { [weak self] in
                self?.openShopWindow()
            },
            onOpenEndocrine: { [weak self] in
                self?.openEndocrineDashboardWindow()
            },
            onTipMessage: { [weak self] messageId, excerpt in
                self?.tipMessage(messageId: messageId, excerpt: excerpt)
            }
        )
        let hosting = NSHostingView(rootView: rootView)
        hosting.sizingOptions = []
        hosting.frame = NSRect(origin: .zero, size: NSSize(width: panelWidth, height: panelHeight))
        petPanel.contentView = hosting
        petPanel.setContentSize(NSSize(width: panelWidth, height: panelHeight))
        petPanel.orderFrontRegardless()
        self.panel = petPanel

        // Sync UI overlay flags to PetPanel pixel hit-testing
        Publishers.CombineLatest4(
            expansionStore.$isExpanded,
            bubbleLocalState.$showExtrasDrawer,
            client.$activeBubble,
            client.$pendingSignOff
        )
        .receive(on: RunLoop.main)
        .sink { [weak petPanel, weak self] expanded, drawerOpen, bubble, signOff in
            petPanel?.inputBarVisible = expanded
            petPanel?.extrasDrawerOpen = drawerOpen
            petPanel?.hasFloatingBubble = (bubble != nil)
            petPanel?.hasSignOffCard = (signOff != nil)
            if bubble?.providerLabel == "proactive" {
                self?.avatarLocalState.triggerBounce(strength: 0.95)
            }
            if expanded {
                // Ensure the panel clears the macOS Dock when opening the bottom input capsule
                if let p = petPanel,
                   let vis = (p.screen ?? NSScreen.main)?.visibleFrame,
                   p.frame.minY < vis.minY + 56 {
                    var lifted = p.frame.origin
                    lifted.y = vis.minY + 76
                    p.setFrameOrigin(lifted)
                }
                petPanel?.makeKey()
            }
        }
        .store(in: &cancellables)

        config.$petSize
            .receive(on: RunLoop.main)
            .sink { [weak petPanel] sz in
                petPanel?.petDisplaySize = CGFloat(sz)
            }
            .store(in: &cancellables)

        client.bubbleAutoHideSecs = config.bubbleAutoHideSecs
        config.$bubbleAutoHideSecs
            .receive(on: RunLoop.main)
            .sink { [weak self] secs in
                self?.client.bubbleAutoHideSecs = secs
            }
            .store(in: &cancellables)

        client.$ghostCursor
            .receive(on: RunLoop.main)
            .sink { [weak ghost] state in
                ghost?.update(state: state)
            }
            .store(in: &cancellables)

        if config.needsFirstLaunchOnboarding {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { [weak self] in
                self?.openSettingsWindow(isOnboarding: true)
            }
        }

        // Local Cmd+V monitor so pasting screenshots / copied images works seamlessly in both
        // the floating quick-chat capsule AND the Chat History reply bar (normal text Cmd+V untouched!).
        self.pasteMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self = self else { return event }
            let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
            let isCmdV = flags == .command && event.charactersIgnoringModifiers?.lowercased() == "v"
            guard isCmdV, ClipboardImageHelper.clipboardHasImage() else {
                return event
            }
            let saved = ClipboardImageHelper.saveClipboardImages(petHome: self.config.petHome)
            guard !saved.isEmpty else { return event }
            if self.chatHistoryWindow?.isKeyWindow == true {
                for p in saved where !self.chatHistoryLocalState.pendingImages.contains(p) {
                    self.chatHistoryLocalState.pendingImages.append(p)
                }
                return nil
            }
            if self.settingsWindow?.isKeyWindow == true {
                return event
            }
            if !self.expansionStore.isExpanded {
                withAnimation(.spring(response: 0.25, dampingFraction: 0.85)) {
                    self.expansionStore.isExpanded = true
                }
            }
            for p in saved where !self.bubbleLocalState.pendingImages.contains(p) {
                self.bubbleLocalState.pendingImages.append(p)
            }
            self.client.armBubbleAutoHideCountdown(reason: "paste_image")
            return nil
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        if let m = pasteMonitor {
            NSEvent.removeMonitor(m)
            pasteMonitor = nil
        }
        perception?.stop()
        watchTogether?.stop()
        screenGlance?.stop()
        ttsManager.stopSpeaking()
        ghostOverlay?.hideOverlay()
        client.stop()
        audioListener.stop()
        daemon.shutdownIfManaged()
    }

    func mediaMenuTitle() -> String {
        switch client.mediaCompanion.mode {
        case "music": return "🎧 听歌共赏中（点击管理）"
        case "video": return "🍿 看视频共赏中（点击管理）"
        default: return "🎧 听歌 / 🍿 看视频共赏"
        }
    }

    func mediaStateSummary() -> String {
        let m = client.mediaCompanion
        switch m.mode {
        case "music":
            let who = m.invitedByHost ? "主人邀请" : "自主加入"
            return "共同听歌 (\(who)) · \(m.title ?? audioListener.statusHint)"
        case "video":
            let who = m.invitedByHost ? "主人邀请" : "自主加入"
            return "一起看视频 (\(who)) · \(m.title ?? "视频窗口")"
        default:
            return "未加入（大肥鱼可自主决定，或等你邀请）"
        }
    }

    func inviteMusicCompanion() {
        if !config.musicListeningEnabled {
            config.musicListeningEnabled = true
            config.saveShellPrefsOnly()
            audioListener.start()
        }
        client.setMediaCompanion(
            mode: "music",
            targetApp: audioListener.currentSourceApp.isEmpty ? nil : audioListener.currentSourceApp,
            title: audioListener.currentTrackTitle.isEmpty ? nil : audioListener.currentTrackTitle,
            invited: true
        )
    }

    func inviteVideoCompanion() {
        if !config.musicListeningEnabled {
            config.musicListeningEnabled = true
            config.saveShellPrefsOnly()
            audioListener.start()
        }
        client.setMediaCompanion(
            mode: "video",
            targetApp: audioListener.currentSourceApp.isEmpty ? nil : audioListener.currentSourceApp,
            title: audioListener.currentTrackTitle.isEmpty ? nil : audioListener.currentTrackTitle,
            invited: true
        )
    }

    func leaveMediaCompanion() {
        client.setMediaCompanion(mode: "off", invited: false)
    }

    func toggleMusicListening() {
        config.musicListeningEnabled.toggle()
        config.saveShellPrefsOnly()
        if config.musicListeningEnabled {
            audioListener.start()
            client.showSideToast("👂 已开启被动音频感知（大肥鱼会自己决定要不要来听/看，或等你邀请~）")
        } else {
            client.setMediaCompanion(mode: "off", invited: false)
            audioListener.stop()
            client.showSideToast("👂 已关闭系统音频感知")
        }
    }

    func toggleTtsEnabled() {
        config.ttsEnabled.toggle()
        if !config.ttsEnabled {
            ttsManager.stopSpeaking()
        } else {
            ttsManager.playCuteSfx(.chime, enabled: config.ttsCuteSfxEnabled, volume: config.ttsVolume)
        }
        config.saveAll(markOnboardingComplete: false)
    }

    func toggleBubble() {
        withAnimation(.spring(response: 0.28, dampingFraction: 0.82)) {
            expansionStore.isExpanded.toggle()
        }
    }

    func resetPetPosition() {
        guard let p = panel else { return }
        let vis = (NSScreen.main ?? NSScreen.screens.first)?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1280, height: 800)
        p.setFrameOrigin(NSPoint(
            x: vis.maxX - p.frame.width - 40,
            y: vis.minY + 120
        ))
        p.orderFrontRegardless()
    }

    func selectSkin(_ skin: PetSkin) {
        config.activeSkin = skin.rawValue
        config.saveShellPrefsOnly()
        spriteBank.setSkin(skin)
        avatarLocalState.triggerBounce(strength: 1.05)
    }

    func feed(_ item: String) {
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
        ttsManager.playCuteSfx(.feed, enabled: config.ttsCuteSfxEnabled, volume: config.ttsVolume)
        client.sendConsumable(item)
    }

    func tipMessage(messageId: String, excerpt: String) {
        guard !client.tippedMessageIds.contains(messageId) else { return }
        avatarLocalState.triggerBounce(strength: 1.2)
        // Never interrupt DaFeiYu's active eating animation with a blush override!
        if !client.snapshot.avatar_pose_hint.hasPrefix("eating:") {
            spriteBank.triggerTemporaryExpression("aff_blush_shy", durationSecs: 4.5)
        }
        ttsManager.playCuteSfx(.chime, enabled: config.ttsCuteSfxEnabled, volume: config.ttsVolume)
        client.sendTip(amount: 10, messageId: messageId, excerpt: excerpt)
    }

    func openShopWindow() {
        if let existing = shopWindow {
            existing.title = "\(config.petName) · 小卖部与贝壳钱包"
            NSApp.activate(ignoringOtherApps: true)
            existing.makeKeyAndOrderFront(nil)
            return
        }

        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 760, height: 690),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        win.title = "\(config.petName) · 小卖部与贝壳钱包"
        win.isReleasedWhenClosed = false
        win.center()
        win.contentView = NSHostingView(
            rootView: ShopWalletView(
                client: client,
                config: config,
                spriteBank: spriteBank,
                local: shopLocalState
            )
        )
        self.shopWindow = win
        NSApp.activate(ignoringOtherApps: true)
        win.makeKeyAndOrderFront(nil)
    }

    func openChatHistoryWindow() {
        if let existing = chatHistoryWindow {
            existing.title = "和\(config.petName)的聊天记录"
            NSApp.activate(ignoringOtherApps: true)
            existing.makeKeyAndOrderFront(nil)
            return
        }

        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 460, height: 560),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        win.title = "和\(config.petName)的聊天记录"
        win.isReleasedWhenClosed = false
        win.center()
        win.contentView = NSHostingView(
            rootView: ChatHistoryWindowView(
                client: client,
                config: config,
                spriteBank: spriteBank,
                local: chatHistoryLocalState,
                onTipEntry: { [weak self] entry in
                    self?.tipMessage(messageId: entry.tipKey, excerpt: entry.text)
                }
            )
        )
        self.chatHistoryWindow = win
        NSApp.activate(ignoringOtherApps: true)
        win.makeKeyAndOrderFront(nil)
    }

    func openEndocrineDashboardWindow() {
        if let existing = endocrineWindow {
            existing.title = "\(config.petName) · 神经内分泌 × 心跳与睡眠监测"
            NSApp.activate(ignoringOtherApps: true)
            existing.makeKeyAndOrderFront(nil)
            return
        }

        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 820, height: 780),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        win.title = "\(config.petName) · 神经内分泌 × 心跳与睡眠监测"
        win.isReleasedWhenClosed = false
        win.center()
        win.contentView = NSHostingView(
            rootView: EndocrineDashboardView(
                client: client,
                config: config,
                spriteBank: spriteBank,
                local: endocrineLocalState
            )
        )
        self.endocrineWindow = win
        NSApp.activate(ignoringOtherApps: true)
        win.makeKeyAndOrderFront(nil)
    }

    func openRemoteSettingsWindow() {
        settingsLocalState.selectedTab = 4
        openSettingsWindow(isOnboarding: false)
    }

    func openSettingsWindow(isOnboarding: Bool) {
        config.refreshCredentialStatus()
        if isOnboarding {
            settingsLocalState.selectedTab = 0
        }
        settingsLocalState.savedToast = nil

        if let existing = settingsWindow {
            existing.contentView = NSHostingView(
                rootView: SettingsOnboardingView(
                    config: config,
                    client: client,
                    spriteBank: spriteBank,
                    tts: ttsManager,
                    local: settingsLocalState,
                    isOnboarding: isOnboarding,
                    onDismiss: { [weak existing] in existing?.close() }
                )
            )
            existing.title = isOnboarding ? "欢迎领养大肥鱼 · 首次启动配置" : "大肥鱼 · 设置与账号登录"
            NSApp.activate(ignoringOtherApps: true)
            existing.makeKeyAndOrderFront(nil)
            return
        }

        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 600, height: 590),
            styleMask: [.titled, .closable, .miniaturizable],
            backing: .buffered,
            defer: false
        )
        win.title = isOnboarding ? "欢迎领养大肥鱼 · 首次启动配置" : "大肥鱼 · 设置与账号登录"
        win.isReleasedWhenClosed = false
        win.center()
        win.contentView = NSHostingView(
            rootView: SettingsOnboardingView(
                config: config,
                client: client,
                spriteBank: spriteBank,
                tts: ttsManager,
                local: settingsLocalState,
                isOnboarding: isOnboarding,
                onDismiss: { [weak win] in win?.close() }
            )
        )
        self.settingsWindow = win
        NSApp.activate(ignoringOtherApps: true)
        win.makeKeyAndOrderFront(nil)
    }
}

@MainActor
final class BubbleExpansionStore: ObservableObject {
    @Published var isExpanded: Bool = false
}

private struct PetFloatingStageView: View {
    @ObservedObject var client: StemUdsClient
    @ObservedObject var config: ConfigManager
    @ObservedObject var spriteBank: SpriteBank
    @ObservedObject var ttsManager: TtsVoiceManager
    @ObservedObject var audioListener: SystemAudioListener
    @ObservedObject var expansion: BubbleExpansionStore
    @ObservedObject var bubbleLocalState: EmotionBubbleLocalState
    @ObservedObject var avatarLocalState: PetAvatarLocalState
    let contextActions: PetContextActions
    var onMoveWindow: (CGSize) -> Void
    var onOpenSettings: () -> Void
    var onOpenShop: () -> Void
    var onOpenEndocrine: () -> Void
    var onTipMessage: (String, String) -> Void

    var body: some View {
        VStack(alignment: .trailing, spacing: 6) {
            Spacer(minLength: 16)

            // Anthropomorphic Sign-Off Card when destructive op / conservative evolution awaits approval
            if let signOff = client.pendingSignOff {
                SignOffSlipView(request: signOff) { approved in
                    client.sendSignOffDecision(requestId: signOff.requestId, approved: approved)
                }
                .transition(.move(edge: .trailing).combined(with: .opacity))
            }

            // Live Thought / SSE Speech / Activity Bubble floating directly above DaFeiYu's head!
            // Auto-hides 8s after appearing unless hovered or clicked to pin!
            if let bubble = client.activeBubble {
                FloatingBubbleView(
                    bubble: bubble,
                    isPinned: client.isBubblePinned,
                    isSpeaking: ttsManager.isSpeaking,
                    isSynthesizingSpeech: ttsManager.isSynthesizing,
                    onToggleSpeak: config.ttsReady ? {
                        if ttsManager.isSpeaking || ttsManager.isSynthesizing {
                            ttsManager.stopSpeaking()
                        } else {
                            ttsManager.speak(text: bubble.contentText, config: config, snapshot: client.snapshot, force: true)
                        }
                    } : nil,
                    walletCoins: client.snapshot.shell_coins,
                    isTipped: client.tippedMessageIds.contains(bubble.messageId),
                    onTip: {
                        onTipMessage(bubble.messageId, bubble.contentText)
                    },
                    onOpenShop: onOpenShop,
                    onHoverChanged: { hovering in
                        client.setBubbleHovered(hovering)
                    },
                    onPinBubble: {
                        client.pinBubble()
                    },
                    onDismiss: {
                        ttsManager.stopSpeaking()
                        withAnimation(.easeOut(duration: 0.2)) {
                            client.dismissBubble()
                        }
                    }
                )
                .padding(.trailing, 8)
                .transition(.scale(scale: 0.90, anchor: .bottomTrailing).combined(with: .opacity))
            }

            // Animated DaFeiYu Sprite + non-intrusive floating side toast (tip rewards & Agent status)!
            ZStack(alignment: .trailing) {
                if let toast = client.sideToastText {
                    let isAgentNote = toast.hasPrefix("✅") || toast.hasPrefix("🚀") || toast.hasPrefix("🛑") || toast.hasPrefix("⚠️")
                    let accentColor: Color = isAgentNote ? .blue : .orange
                    let textColor: Color = isAgentNote
                        ? Color(red: 0.12, green: 0.36, blue: 0.72)
                        : Color(red: 0.72, green: 0.40, blue: 0.04)
                    HStack(spacing: 5) {
                        Text(toast)
                            .font(.system(size: 11.2, weight: .semibold, design: .rounded))
                            .foregroundStyle(textColor)
                            .fixedSize(horizontal: false, vertical: true)
                            .animation(nil, value: toast)
                    }
                    .padding(.horizontal, 11)
                    .padding(.vertical, 7)
                    .frame(maxWidth: max(150, 370 - CGFloat(config.petSize)), alignment: .leading)
                    .background(.ultraThickMaterial, in: RoundedRectangle(cornerRadius: 13, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 13, style: .continuous)
                            .stroke(
                                LinearGradient(
                                    colors: [accentColor.opacity(0.55), (isAgentNote ? Color.cyan : Color.yellow).opacity(0.35)],
                                    startPoint: .topLeading,
                                    endPoint: .bottomTrailing
                                ),
                                lineWidth: 1.1
                            )
                    )
                    .shadow(color: accentColor.opacity(0.20), radius: 10, y: 4)
                    .padding(.trailing, CGFloat(config.petSize) + 8)
                    .allowsHitTesting(false)
                    .transition(.move(edge: .trailing).combined(with: .opacity))
                }

                PetAvatarView(
                    client: client,
                    config: config,
                    spriteBank: spriteBank,
                    audioListener: audioListener,
                    isExpanded: $expansion.isExpanded,
                    localState: avatarLocalState,
                    onDragWindowDelta: onMoveWindow,
                    contextActions: contextActions
                )
            }
            .frame(maxWidth: .infinity, alignment: .trailing)
            .animation(.spring(response: 0.28, dampingFraction: 0.80), value: client.sideToastText)

            // Ultra-Clean Minimal Glass Input Capsule right beneath DaFeiYu when clicked!
            if expansion.isExpanded {
                EmotionBubbleView(
                    client: client,
                    config: config,
                    spriteBank: spriteBank,
                    isExpanded: $expansion.isExpanded,
                    localState: bubbleLocalState,
                    onOpenSettings: onOpenSettings,
                    onOpenShop: onOpenShop,
                    onOpenEndocrine: onOpenEndocrine
                )
                .padding(.trailing, 4)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .padding(.bottom, 6)
        .frame(width: 390, height: 640, alignment: .bottomTrailing)
        .animation(.easeOut(duration: 0.24), value: client.activeBubble?.messageId)
        .background(Color.clear)
    }
}
