import AppKit
import Combine
import SwiftUI

@main
struct CyberPetShellApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) var appDelegate

    var body: some Scene {
        MenuBarExtra("大肥鱼", systemImage: "fish.circle.fill") {
            Button("显示/收起大肥鱼对话面板") {
                appDelegate.toggleBubble()
            }
            Button("⚙ 设置与账号登录 (Grok / OpenCode)…") {
                appDelegate.openSettingsWindow(isOnboarding: false)
            }
            Divider()
            Button("🌐 让大肥鱼无头浏览器静默冲浪") {
                appDelegate.spriteBank.triggerTemporaryEmotion(.surfing_idle, durationSecs: 8.0)
                appDelegate.client.sendCommand(["action": "trigger_silent_surf"])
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
    lazy var spriteBank = SpriteBank(customSpritesDir: config.customSpritesDir)
    private lazy var daemon = DaemonSupervisor(petHome: config.petHome)

    private var panel: PetPanel?
    private var settingsWindow: NSWindow?
    private var perception: DesktopPerceptionManager?
    private var ghostOverlay: GhostCursorOverlayController?
    private var cancellables = Set<AnyCancellable>()
    private let expansionStore = BubbleExpansionStore()
    private let bubbleLocalState = EmotionBubbleLocalState()
    private let avatarLocalState = PetAvatarLocalState()
    private let settingsLocalState = SettingsLocalState()

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)

        // 1. Auto-boot Ring 0 pet-stem + pet-kernel when launched directly as 大肥鱼.app!
        daemon.ensureDaemonRunning()
        client.start()
        bubbleLocalState.activeModel = config.llmProvider

        // 2. Start L0-L2 Desktop Perception Funnel & Ghost Cursor Overlay
        let perceptionMgr = DesktopPerceptionManager(client: client)
        perceptionMgr.start()
        self.perception = perceptionMgr

        let ghost = GhostCursorOverlayController(client: client)
        self.ghostOverlay = ghost

        // 3. Create Floating Pixel-Alpha Click-Through Pet Panel
        let screenFrame = NSScreen.main?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1280, height: 800)
        let panelWidth: CGFloat = 430
        let panelHeight: CGFloat = 650
        let origin = NSPoint(
            x: screenFrame.maxX - panelWidth - 28,
            y: screenFrame.minY + 24
        )
        let petPanel = PetPanel(contentRect: NSRect(origin: origin, size: NSSize(width: panelWidth, height: panelHeight)))
        petPanel.alphaLookup = { [weak self] localPt, panelSize in
            guard let self = self else { return 0.0 }
            return self.spriteBank.alphaAt(
                panelPoint: localPt,
                panelSize: panelSize,
                petSize: CGFloat(self.config.petSize)
            )
        }

        let rootView = PetFloatingStageView(
            client: client,
            config: config,
            spriteBank: spriteBank,
            expansion: expansionStore,
            bubbleLocalState: bubbleLocalState,
            avatarLocalState: avatarLocalState,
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
            onQuitApp: {
                NSApp.terminate(nil)
            }
        )
        petPanel.contentView = NSHostingView(rootView: rootView)
        petPanel.orderFrontRegardless()
        self.panel = petPanel

        // Sync bubble expansion state & sign-off visibility to panel click-through
        Publishers.CombineLatest(expansionStore.$isExpanded, client.$pendingSignOff)
            .receive(on: RunLoop.main)
            .sink { [weak petPanel] expanded, signOff in
                petPanel?.bubbleExpanded = expanded || (signOff != nil)
                if expanded {
                    petPanel?.makeKey()
                }
            }
            .store(in: &cancellables)

        client.$ghostCursor
            .receive(on: RunLoop.main)
            .sink { [weak ghost] state in
                ghost?.update(state: state)
            }
            .store(in: &cancellables)

        // 4. Automatically open First-Launch Onboarding when opening for the first time
        //    or when neither Grok nor OpenCode Go Key has been set up yet!
        if config.needsFirstLaunchOnboarding {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { [weak self] in
                self?.openSettingsWindow(isOnboarding: true)
            }
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        perception?.stop()
        ghostOverlay?.hideOverlay()
        client.stop()
        daemon.shutdownIfManaged()
    }

    func toggleBubble() {
        expansionStore.isExpanded.toggle()
    }

    func feed(_ item: String) {
        spriteBank.triggerTemporaryEmotion(.eating_happy, durationSecs: 6.0)
        client.sendConsumable(item)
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
    var onMoveWindow: (CGSize) -> Void
    var onOpenSettings: () -> Void
    var onQuitApp: () -> Void

    var body: some View {
        VStack(alignment: .trailing, spacing: 10) {
            Spacer(minLength: 0)

            if let signOff = client.pendingSignOff {
                SignOffSlipView(request: signOff) { approved in
                    client.sendSignOffDecision(requestId: signOff.requestId, approved: approved)
                }
                .transition(.move(edge: .trailing).combined(with: .opacity))
            }

            if expansion.isExpanded {
                EmotionBubbleView(
                    client: client,
                    config: config,
                    spriteBank: spriteBank,
                    isExpanded: $expansion.isExpanded,
                    localState: bubbleLocalState,
                    onOpenSettings: onOpenSettings
                )
                .transition(.scale(scale: 0.92, anchor: .bottomTrailing).combined(with: .opacity))
            }

            PetAvatarView(
                client: client,
                config: config,
                spriteBank: spriteBank,
                isExpanded: $expansion.isExpanded,
                localState: avatarLocalState,
                onDragWindowDelta: onMoveWindow,
                onOpenSettings: onOpenSettings,
                onQuitApp: onQuitApp
            )
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
        .background(Color.clear)
    }
}
