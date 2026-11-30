import AppKit
import Combine
import SwiftUI

@main
struct CyberPetShellApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) var appDelegate

    var body: some Scene {
        MenuBarExtra("Cyber-Pet", systemImage: "pawprint.circle.fill") {
            Button("显示/切换桌宠面板") {
                appDelegate.toggleBubble()
            }
            Button("让它用无头浏览器静默冲浪") {
                appDelegate.client.sendCommand(["action": "trigger_silent_surf"])
            }
            Menu("切换思考模型") {
                Button("自动调度 (Grok + DeepSeek Flash)") {
                    appDelegate.client.sendCommand(["action": "switch_llm_provider", "provider": "auto"])
                }
                Button("Grok 4.7 (grok-cli · 低思考)") {
                    appDelegate.client.sendCommand(["action": "switch_llm_provider", "provider": "grok-cli"])
                }
                Button("DeepSeek V4.1 Flash (opencode-go · 极速)") {
                    appDelegate.client.sendCommand(["action": "switch_llm_provider", "provider": "opencode-go"])
                }
            }
            Divider()
            Button("投喂美式咖啡 ☕") { appDelegate.client.sendConsumable("americano_coffee") }
            Button("投喂热可可 🍫") { appDelegate.client.sendConsumable("hot_cocoa") }
            Button("贴上暖贴 🩹") { appDelegate.client.sendConsumable("heat_patch") }
            Divider()
            Button("退出 Cyber-Pet Shell") {
                NSApp.terminate(nil)
            }
        }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    let client = StemUdsClient()
    private var panel: PetPanel?
    private var perception: DesktopPerceptionManager?
    private var ghostOverlay: GhostCursorOverlayController?
    private var cancellables = Set<AnyCancellable>()
    private let expansionStore = BubbleExpansionStore()
    private let bubbleLocalState = EmotionBubbleLocalState()
    private let avatarLocalState = PetAvatarLocalState()

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.accessory)

        client.start()

        let perceptionMgr = DesktopPerceptionManager(client: client)
        perceptionMgr.start()
        self.perception = perceptionMgr

        let ghost = GhostCursorOverlayController(client: client)
        self.ghostOverlay = ghost

        let screenFrame = NSScreen.main?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1280, height: 800)
        let panelWidth: CGFloat = 420
        let panelHeight: CGFloat = 620
        let origin = NSPoint(
            x: screenFrame.maxX - panelWidth - 24,
            y: screenFrame.minY + 24
        )
        let petPanel = PetPanel(contentRect: NSRect(origin: origin, size: NSSize(width: panelWidth, height: panelHeight)))
        let rootView = PetFloatingStageView(
            client: client,
            expansion: expansionStore,
            bubbleLocalState: bubbleLocalState,
            avatarLocalState: avatarLocalState,
            onMoveWindow: { [weak petPanel] delta in
                guard let p = petPanel else { return }
                var next = p.frame.origin
                next.x += delta.width
                next.y -= delta.height
                p.setFrameOrigin(next)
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
    }

    func applicationWillTerminate(_ notification: Notification) {
        perception?.stop()
        ghostOverlay?.hideOverlay()
        client.stop()
    }

    func toggleBubble() {
        expansionStore.isExpanded.toggle()
    }
}

@MainActor
final class BubbleExpansionStore: ObservableObject {
    @Published var isExpanded: Bool = false
}

private struct PetFloatingStageView: View {
    @ObservedObject var client: StemUdsClient
    @ObservedObject var expansion: BubbleExpansionStore
    @ObservedObject var bubbleLocalState: EmotionBubbleLocalState
    @ObservedObject var avatarLocalState: PetAvatarLocalState
    var onMoveWindow: (CGSize) -> Void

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
                EmotionBubbleView(client: client, isExpanded: $expansion.isExpanded, localState: bubbleLocalState)
                    .transition(.scale(scale: 0.92, anchor: .bottomTrailing).combined(with: .opacity))
            }

            PetAvatarView(
                client: client,
                isExpanded: $expansion.isExpanded,
                localState: avatarLocalState,
                onDragWindowDelta: onMoveWindow
            )
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
        .background(Color.clear)
    }
}
