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
            Button("🎯 重置大肥鱼位置") {
                appDelegate.resetPetPosition()
            }
            Button("⚙ 设置与账号登录 (Grok / OpenCode / Jev)…") {
                appDelegate.openSettingsWindow(isOnboarding: false)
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
                Button("自动双模 (Grok 4.7 + DeepSeek Flash)") {
                    appDelegate.client.sendCommand(["action": "switch_llm_provider", "provider": "auto"])
                }
                Button("Grok 4.7 (grok-cli · 低思考)") {
                    appDelegate.client.sendCommand(["action": "switch_llm_provider", "provider": "grok-cli"])
                }
                Button("DeepSeek V4.1 Flash (opencode-go · 极速)") {
                    appDelegate.client.sendCommand(["action": "switch_llm_provider", "provider": "opencode-go"])
                }
            }
            Menu("🍚 投喂大肥鱼") {
                Button("🍚 盛一大碗白米饭") { appDelegate.feed("white_rice") }
                Button("☕ 冰美式咖啡") { appDelegate.feed("americano_coffee") }
                Button("🍫 热可可") { appDelegate.feed("hot_cocoa") }
                Button("🩹 暖贴") { appDelegate.feed("heat_patch") }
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
    lazy var spriteBank = SpriteBank(
        customSpritesDir: config.customSpritesDir,
        initialSkin: PetSkin(rawValue: config.activeSkin) ?? .deepseek
    )
    private lazy var daemon = DaemonSupervisor(petHome: config.petHome)

    private var panel: PetPanel?
    private var settingsWindow: NSWindow?
    private var chatHistoryWindow: NSWindow?
    private var perception: DesktopPerceptionManager?
    private var ghostOverlay: GhostCursorOverlayController?
    private var cancellables = Set<AnyCancellable>()
    private let expansionStore = BubbleExpansionStore()
    private let bubbleLocalState = EmotionBubbleLocalState()
    private let avatarLocalState = PetAvatarLocalState()
    private let settingsLocalState = SettingsLocalState()
    private let chatHistoryLocalState = ChatHistoryLocalState()
    private var pasteMonitor: Any?

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)

        daemon.ensureDaemonRunning()
        client.start()

        let perceptionMgr = DesktopPerceptionManager(client: client)
        perceptionMgr.start()
        self.perception = perceptionMgr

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
                self?.client.sendCommand(["action": "query_current_status"])
            },
            onPet: { [weak self] in
                self?.avatarLocalState.triggerBounce(strength: 1.1)
                self?.spriteBank.triggerTemporaryExpression("aff_pat_enjoy", durationSecs: 4.5)
                self?.client.sendPetted(intensity: 0.9)
            },
            onToggleInput: { [weak self] in
                self?.avatarLocalState.triggerBounce(strength: 0.75)
                self?.toggleBubble()
            },
            onOpenChatHistory: { [weak self] in self?.openChatHistoryWindow() },
            onOpenSettings: { [weak self] in self?.openSettingsWindow(isOnboarding: false) },
            onSwitchModel: { [weak self] provider in
                self?.client.sendCommand(["action": "switch_llm_provider", "provider": provider])
            },
            onFeed: { [weak self] item in self?.feed(item) },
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
            onSleep: { [weak self] in self?.client.sendCommand(["action": "trigger_sleep"]) },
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
        ghostOverlay?.hideOverlay()
        client.stop()
        daemon.shutdownIfManaged()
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
        client.sendConsumable(item)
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
                local: chatHistoryLocalState
            )
        )
        self.chatHistoryWindow = win
        NSApp.activate(ignoringOtherApps: true)
        win.makeKeyAndOrderFront(nil)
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
            contentRect: NSRect(x: 0, y: 0, width: 560, height: 540),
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
    @ObservedObject var expansion: BubbleExpansionStore
    @ObservedObject var bubbleLocalState: EmotionBubbleLocalState
    @ObservedObject var avatarLocalState: PetAvatarLocalState
    let contextActions: PetContextActions
    var onMoveWindow: (CGSize) -> Void
    var onOpenSettings: () -> Void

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
                    onHoverChanged: { hovering in
                        client.setBubbleHovered(hovering)
                    },
                    onPinBubble: {
                        client.pinBubble()
                    },
                    onDismiss: {
                        withAnimation(.easeOut(duration: 0.2)) {
                            client.dismissBubble()
                        }
                    }
                )
                .padding(.trailing, 8)
                .transition(.scale(scale: 0.90, anchor: .bottomTrailing).combined(with: .opacity))
            }

            // Animated DaFeiYu Sprite
            PetAvatarView(
                client: client,
                config: config,
                spriteBank: spriteBank,
                isExpanded: $expansion.isExpanded,
                localState: avatarLocalState,
                onDragWindowDelta: onMoveWindow,
                contextActions: contextActions
            )

            // Ultra-Clean Minimal Glass Input Capsule right beneath DaFeiYu when clicked!
            if expansion.isExpanded {
                EmotionBubbleView(
                    client: client,
                    config: config,
                    spriteBank: spriteBank,
                    isExpanded: $expansion.isExpanded,
                    localState: bubbleLocalState,
                    onOpenSettings: onOpenSettings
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
