import AppKit
import SwiftUI

struct PetContextActions {
    var onInspectActivity: () -> Void
    var onPet: () -> Void
    var onToggleInput: () -> Void
    var onOpenChatHistory: () -> Void
    var onOpenEndocrineDashboard: () -> Void
    var onOpenShop: () -> Void
    var walletCoins: () -> Int
    var onOpenSettings: () -> Void
    var onOpenRemoteSettings: () -> Void
    var remoteStatusSummary: () -> String
    var onSwitchModel: (String) -> Void
    var onToggleTts: () -> Void
    var isTtsEnabled: () -> Bool
    var onSelectSkin: (PetSkin) -> Void
    var onPreviewExpression: (String) -> Void
    var onRandomExpression: () -> Void
    var onSurfNow: () -> Void
    var onSleep: () -> Void
    var onDream: () -> Void
    var onWake: () -> Void
    var onOvertime: () -> Void
    var onResetPosition: () -> Void
    var onQuit: () -> Void
    var onMenuStateChanged: (Bool) -> Void
    var onDropTargetedChanged: (Bool) -> Void
    var onFilesDropped: (CapabilityTicket, [String]) -> Void
}

/// Native AppKit interaction overlay mounted OUTSIDE TimelineView:
/// - Smooth global-screen-coordinate window dragging (ZERO SwiftUI `.local` feedback jitter & locks `PetPanel.isDraggingPet`)
/// - Crisp single-click (inspect current activity) vs double-click (toggle minimal input capsule)
/// - Zero-flicker native AppKit right-click `NSMenu` with 10-category x 10-expression preview submenus
/// - Native macOS Drag-to-Grant file drop (`CapabilityTicket`)
struct RightClickMenuBridge: NSViewRepresentable {
    let actions: PetContextActions
    let spriteBank: SpriteBank

    func makeCoordinator() -> Coordinator {
        Coordinator(actions: actions, spriteBank: spriteBank)
    }

    func makeNSView(context: Context) -> RightClickCatcherView {
        let v = RightClickCatcherView()
        v.coordinator = context.coordinator
        return v
    }

    func updateNSView(_ nsView: RightClickCatcherView, context: Context) {
        context.coordinator.actions = actions
        context.coordinator.spriteBank = spriteBank
    }

    final class RightClickCatcherView: NSView {
        weak var coordinator: Coordinator?

        private var dragStartMouseScreen: NSPoint = .zero
        private var dragStartWindowOrigin: NSPoint = .zero
        private var didDrag: Bool = false
        private var singleClickWork: DispatchWorkItem?

        override init(frame frameRect: NSRect) {
            super.init(frame: frameRect)
            registerForDraggedTypes([.fileURL])
        }

        required init?(coder: NSCoder) {
            super.init(coder: coder)
            registerForDraggedTypes([.fileURL])
        }

        /// CRITICAL for `.nonactivatingPanel`: lets first click/drag start immediately without needing focus!
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
            true
        }

        override func mouseDown(with event: NSEvent) {
            dragStartMouseScreen = NSEvent.mouseLocation
            dragStartWindowOrigin = window?.frame.origin ?? .zero
            didDrag = false
            if let panel = window as? PetPanel {
                panel.isDraggingPet = true
            }
        }

        override func mouseDragged(with event: NSEvent) {
            guard let win = window else { return }
            let cur = NSEvent.mouseLocation
            let dx = cur.x - dragStartMouseScreen.x
            let dy = cur.y - dragStartMouseScreen.y
            if !didDrag && hypot(dx, dy) >= 4.0 {
                didDrag = true
                singleClickWork?.cancel()
            }
            guard didDrag else { return }

            var nextOrigin = NSPoint(
                x: dragStartWindowOrigin.x + dx,
                y: dragStartWindowOrigin.y + dy
            )
            let screensUnion = NSScreen.screens.reduce(NSRect.null) { $0.union($1.visibleFrame) }
            if !screensUnion.isNull {
                let petSize = (win as? PetPanel)?.petDisplaySize ?? 210
                let minX = screensUnion.minX - (win.frame.width - petSize)
                let maxX = screensUnion.maxX - petSize * 0.45
                let minY = screensUnion.minY - 12
                let maxY = screensUnion.maxY - petSize * 0.65
                nextOrigin.x = min(max(nextOrigin.x, minX), maxX)
                nextOrigin.y = min(max(nextOrigin.y, minY), maxY)
            }
            win.setFrameOrigin(nextOrigin)
        }

        override func mouseUp(with event: NSEvent) {
            if let panel = window as? PetPanel {
                panel.isDraggingPet = false
            }
            if didDrag {
                didDrag = false
                return
            }

            if event.clickCount >= 2 {
                singleClickWork?.cancel()
                singleClickWork = nil
                coordinator?.actions.onToggleInput()
            } else if event.clickCount == 1 {
                singleClickWork?.cancel()
                let work = DispatchWorkItem { [weak self] in
                    self?.coordinator?.actions.onInspectActivity()
                }
                singleClickWork = work
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.22, execute: work)
            }
        }

        override func rightMouseDown(with event: NSEvent) {
            guard let coord = coordinator else { return }
            let menu = coord.buildMenu()
            NSMenu.popUpContextMenu(menu, with: event, for: self)
        }

        // MARK: - Native Drag-to-Grant File Drop

        override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
            let hasFiles = sender.draggingPasteboard.canReadObject(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
            if hasFiles {
                coordinator?.actions.onDropTargetedChanged(true)
                return .copy
            }
            return []
        }

        override func draggingExited(_ sender: NSDraggingInfo?) {
            coordinator?.actions.onDropTargetedChanged(false)
        }

        override func draggingEnded(_ sender: NSDraggingInfo) {
            coordinator?.actions.onDropTargetedChanged(false)
        }

        override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
            coordinator?.actions.onDropTargetedChanged(false)
            guard let urls = sender.draggingPasteboard.readObjects(
                forClasses: [NSURL.self],
                options: [.urlReadingFileURLsOnly: true]
            ) as? [URL], !urls.isEmpty else {
                return false
            }
            let paths = urls.map { $0.path }
            let ticket = CapabilityTicket(
                ticket_id: UUID().uuidString.lowercased(),
                granted_paths: paths,
                read_only: true,
                allow_network: false,
                expires_at_unix: UInt64(Date().timeIntervalSince1970) + 1800
            )
            coordinator?.actions.onFilesDropped(ticket, paths)
            return true
        }
    }

    final class Coordinator: NSObject, NSMenuDelegate {
        var actions: PetContextActions
        var spriteBank: SpriteBank

        init(actions: PetContextActions, spriteBank: SpriteBank) {
            self.actions = actions
            self.spriteBank = spriteBank
        }

        @MainActor
        func buildMenu() -> NSMenu {
            let menu = NSMenu(title: "大肥鱼")
            menu.delegate = self

            menu.addItem(makeItem("⚙ 设置与模型配置 (OpenAI 兼容 / 语音 / 更多)…", action: #selector(openSettings)))
            menu.addItem(makeItem("📱 DeepWood 远程控制（\(actions.remoteStatusSummary())）…", action: #selector(openRemoteSettings)))
            menu.addItem(makeItem("💬 查看聊天历史记录…", action: #selector(openChatHistory)))
            menu.addItem(makeItem("🐚 小卖部与贝壳钱包（当前 \(actions.walletCoins()) 🐚）…", action: #selector(openShop)))
            menu.addItem(makeItem("📈 查看激素 · 心跳与睡眠监测…", action: #selector(openEndocrineDashboard)))
            menu.addItem(makeItem("🔍 看看大肥鱼现在在做什么", action: #selector(inspectActivity)))
            menu.addItem(makeItem("✋ 摸摸大肥鱼", action: #selector(petPet)))
            menu.addItem(makeItem("⌨️ 打开/收起输入框 (双击)", action: #selector(toggleInput)))
            let ttsOn = actions.isTtsEnabled()
            menu.addItem(makeItem(ttsOn ? "🔊 语音播报：已开启 (点击静音)" : "🔇 语音播报：已关闭 (点击开启)", action: #selector(toggleTts)))
            menu.addItem(.separator())

            // Model switcher submenu
            let modelMenu = NSMenu(title: "切换思考模型")
            modelMenu.addItem(makeItem("自动模式 (优先已配置模型)", action: #selector(switchModel(_:)), rep: "auto"))
            modelMenu.addItem(makeItem("OpenAI 兼容模型 (openai-compat)", action: #selector(switchModel(_:)), rep: "openai-compat"))
            modelMenu.addItem(makeItem("本地离线模式", action: #selector(switchModel(_:)), rep: "offline"))
            modelMenu.addItem(.separator())
            modelMenu.addItem(makeItem("Grok 4.7 (grok-cli · 更多)", action: #selector(switchModel(_:)), rep: "grok-cli"))
            modelMenu.addItem(makeItem("DeepSeek V4.1 Flash (opencode-go · 更多)", action: #selector(switchModel(_:)), rep: "opencode-go"))
            let modelRoot = NSMenuItem(title: "🧠 切换思考模型", action: nil, keyEquivalent: "")
            modelRoot.submenu = modelMenu
            menu.addItem(modelRoot)

            // Multi-Skin Character Switcher submenu
            let skinMenu = NSMenu(title: "切换桌宠外观形象")
            for skin in PetSkin.allCases {
                let item = makeItem("\(skin.icon) \(skin.shortName)", action: #selector(selectSkin(_:)), rep: skin.rawValue)
                item.state = (skin == spriteBank.activeSkin) ? .on : .off
                skinMenu.addItem(item)
            }
            let skinRoot = NSMenuItem(title: "👗 切换外观形象 (\(spriteBank.activeSkin.icon) \(spriteBank.activeSkin.compactLabel))", action: nil, keyEquivalent: "")
            skinRoot.submenu = skinMenu
            menu.addItem(skinRoot)

            // 100-Expression Category Submenu
            let emoMenu = NSMenu(title: "预览表情")
            emoMenu.addItem(makeItem("🎲 随机换个表情看看", action: #selector(randomExpression)))
            emoMenu.addItem(.separator())
            for cat in spriteBank.categories {
                let items = spriteBank.expressions(in: cat.id)
                let catMenu = NSMenu(title: cat.name)
                for expr in items {
                    catMenu.addItem(makeItem(expr.display_name, action: #selector(previewExpression(_:)), rep: expr.id))
                }
                let catRoot = NSMenuItem(title: "\(cat.icon) \(cat.name) (\(items.count))", action: nil, keyEquivalent: "")
                catRoot.submenu = catMenu
                emoMenu.addItem(catRoot)
            }
            let emoRoot = NSMenuItem(title: "🎭 预览大肥鱼表情 (\(spriteBank.catalog.count)组)", action: nil, keyEquivalent: "")
            emoRoot.submenu = emoMenu
            menu.addItem(emoRoot)

            menu.addItem(makeItem("🌐 让大肥鱼出去逛逛看世界", action: #selector(surfNow)))
            menu.addItem(makeItem("💤 哄大肥鱼去午睡", action: #selector(triggerSleep)))
            menu.addItem(makeItem("✨ 让大肥鱼做个梦 (REM 梦境动画)", action: #selector(triggerDream)))
            menu.addItem(makeItem("☀️ 叫醒大肥鱼", action: #selector(triggerWake)))
            menu.addItem(.separator())

            menu.addItem(makeItem("🎯 重置大肥鱼位置", action: #selector(resetPos)))
            menu.addItem(.separator())
            menu.addItem(makeItem("退出大肥鱼", action: #selector(quitApp)))
            return menu
        }

        private func makeItem(_ title: String, action: Selector, rep: Any? = nil) -> NSMenuItem {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
            item.target = self
            item.representedObject = rep
            return item
        }

        func menuWillOpen(_ menu: NSMenu) {
            actions.onMenuStateChanged(true)
        }

        func menuDidClose(_ menu: NSMenu) {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) {
                self.actions.onMenuStateChanged(false)
            }
        }

        @objc private func inspectActivity() { actions.onInspectActivity() }
        @objc private func petPet() { actions.onPet() }
        @objc private func openChatHistory() { actions.onOpenChatHistory() }
        @objc private func openEndocrineDashboard() { actions.onOpenEndocrineDashboard() }
        @objc private func openShop() { actions.onOpenShop() }
        @objc private func openSettings() { actions.onOpenSettings() }
        @objc private func openRemoteSettings() { actions.onOpenRemoteSettings() }
        @objc private func toggleInput() { actions.onToggleInput() }
        @objc private func toggleTts() { actions.onToggleTts() }
        @objc private func switchModel(_ sender: NSMenuItem) {
            if let p = sender.representedObject as? String { actions.onSwitchModel(p) }
        }
        @objc private func selectSkin(_ sender: NSMenuItem) {
            if let raw = sender.representedObject as? String, let skin = PetSkin(rawValue: raw) {
                actions.onSelectSkin(skin)
            }
        }
        @objc private func previewExpression(_ sender: NSMenuItem) {
            if let exprId = sender.representedObject as? String {
                actions.onPreviewExpression(exprId)
            }
        }
        @objc private func randomExpression() { actions.onRandomExpression() }
        @objc private func surfNow() { actions.onSurfNow() }
        @objc private func triggerSleep() { actions.onSleep() }
        @objc private func triggerDream() { actions.onDream() }
        @objc private func triggerWake() { actions.onWake() }
        @objc private func resetPos() { actions.onResetPosition() }
        @objc private func quitApp() { actions.onQuit() }
    }
}
