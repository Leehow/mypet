import AppKit
import SwiftUI

struct PetContextActions {
    var onInspectActivity: () -> Void
    var onPet: () -> Void
    var onToggleInput: () -> Void
    var onOpenSettings: () -> Void
    var onSwitchModel: (String) -> Void
    var onFeed: (String) -> Void
    var onPreviewEmotion: (PetEmotion) -> Void
    var onSurfNow: () -> Void
    var onSleep: () -> Void
    var onWake: () -> Void
    var onOvertime: () -> Void
    var onQuit: () -> Void
    var onMenuStateChanged: (Bool) -> Void
}

/// Zero-flicker native AppKit right-click NSMenu bridge mounted OUTSIDE TimelineView.
/// Locks `PetPanel.contextMenuOpen = true` while open so pixel click-through NEVER interferes!
struct RightClickMenuBridge: NSViewRepresentable {
    let actions: PetContextActions

    func makeCoordinator() -> Coordinator {
        Coordinator(actions: actions)
    }

    func makeNSView(context: Context) -> RightClickCatcherView {
        let v = RightClickCatcherView()
        v.coordinator = context.coordinator
        return v
    }

    func updateNSView(_ nsView: RightClickCatcherView, context: Context) {
        context.coordinator.actions = actions
    }

    final class RightClickCatcherView: NSView {
        weak var coordinator: Coordinator?

        override func hitTest(_ point: NSPoint) -> NSView? {
            // Only intercept right-click events; let left-click, double-click, drag & file drops reach SwiftUI below!
            if let event = NSApp.currentEvent, event.type == .rightMouseDown {
                return self
            }
            return nil
        }

        override func rightMouseDown(with event: NSEvent) {
            guard let coord = coordinator else { return }
            let menu = coord.buildMenu()
            NSMenu.popUpContextMenu(menu, with: event, for: self)
        }
    }

    final class Coordinator: NSObject, NSMenuDelegate {
        var actions: PetContextActions

        init(actions: PetContextActions) {
            self.actions = actions
        }

        func buildMenu() -> NSMenu {
            let menu = NSMenu(title: "大肥鱼")
            menu.delegate = self

            menu.addItem(makeItem("⚙ 设置与账号登录 (Grok / OpenCode / Jev)…", action: #selector(openSettings)))
            menu.addItem(makeItem("🔍 看看大肥鱼现在在做什么", action: #selector(inspectActivity)))
            menu.addItem(makeItem("✋ 摸摸大肥鱼", action: #selector(petPet)))
            menu.addItem(makeItem("💬 打开/收起输入框 (双击)", action: #selector(toggleInput)))
            menu.addItem(.separator())

            // Model switcher submenu
            let modelMenu = NSMenu(title: "切换思考模型")
            modelMenu.addItem(makeItem("自动双模 (Grok 4.7 + DeepSeek Flash)", action: #selector(switchModel(_:)), rep: "auto"))
            modelMenu.addItem(makeItem("Grok 4.7 (grok-cli · 低思考)", action: #selector(switchModel(_:)), rep: "grok-cli"))
            modelMenu.addItem(makeItem("DeepSeek V4.1 Flash (opencode-go · 极速)", action: #selector(switchModel(_:)), rep: "opencode-go"))
            modelMenu.addItem(makeItem("本地离线模式", action: #selector(switchModel(_:)), rep: "offline"))
            let modelRoot = NSMenuItem(title: "🧠 切换思考模型", action: nil, keyEquivalent: "")
            modelRoot.submenu = modelMenu
            menu.addItem(modelRoot)

            // Feed submenu
            let feedMenu = NSMenu(title: "投喂大肥鱼")
            feedMenu.addItem(makeItem("🍚 盛一大碗白米饭 (吃饱喵!)", action: #selector(feedItem(_:)), rep: "white_rice"))
            feedMenu.addItem(makeItem("☕ 冰美式咖啡 (提神醒脑)", action: #selector(feedItem(_:)), rep: "americano_coffee"))
            feedMenu.addItem(makeItem("🍫 热可可 (安抚情绪)", action: #selector(feedItem(_:)), rep: "hot_cocoa"))
            feedMenu.addItem(makeItem("🩹 暖贴 (经期/加班安抚)", action: #selector(feedItem(_:)), rep: "heat_patch"))
            feedMenu.addItem(makeItem("🍪 小饼干零食", action: #selector(feedItem(_:)), rep: "snack"))
            let feedRoot = NSMenuItem(title: "🍚 投喂大肥鱼", action: nil, keyEquivalent: "")
            feedRoot.submenu = feedMenu
            menu.addItem(feedRoot)

            // Emotion preview submenu
            let emoMenu = NSMenu(title: "预览情绪动画")
            for emo in PetEmotion.allCases {
                emoMenu.addItem(makeItem(emo.displayName, action: #selector(previewEmo(_:)), rep: emo.rawValue))
            }
            let emoRoot = NSMenuItem(title: "🎭 预览大肥鱼情绪动画", action: nil, keyEquivalent: "")
            emoRoot.submenu = emoMenu
            menu.addItem(emoRoot)

            menu.addItem(makeItem("🌐 让大肥鱼静默上网冲浪", action: #selector(surfNow)))
            menu.addItem(.separator())

            // Schedule submenu
            let schedMenu = NSMenu(title: "作息与排班")
            schedMenu.addItem(makeItem("立即午睡整理记忆 (NREM)", action: #selector(triggerSleep)))
            schedMenu.addItem(makeItem("叫醒大肥鱼", action: #selector(triggerWake)))
            schedMenu.addItem(makeItem("临时加班 +1 小时", action: #selector(triggerOvertime)))
            let schedRoot = NSMenuItem(title: "🌙 作息与排班控制", action: nil, keyEquivalent: "")
            schedRoot.submenu = schedMenu
            menu.addItem(schedRoot)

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
        @objc private func openSettings() { actions.onOpenSettings() }
        @objc private func toggleInput() { actions.onToggleInput() }
        @objc private func switchModel(_ sender: NSMenuItem) {
            if let p = sender.representedObject as? String { actions.onSwitchModel(p) }
        }
        @objc private func feedItem(_ sender: NSMenuItem) {
            if let f = sender.representedObject as? String { actions.onFeed(f) }
        }
        @objc private func previewEmo(_ sender: NSMenuItem) {
            if let raw = sender.representedObject as? String, let emo = PetEmotion(rawValue: raw) {
                actions.onPreviewEmotion(emo)
            }
        }
        @objc private func surfNow() { actions.onSurfNow() }
        @objc private func triggerSleep() { actions.onSleep() }
        @objc private func triggerWake() { actions.onWake() }
        @objc private func triggerOvertime() { actions.onOvertime() }
        @objc private func quitApp() { actions.onQuit() }
    }
}
