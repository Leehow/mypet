import AppKit
import SwiftUI

/// Translucent "Ghost Claw" Desktop CUA Overlay (Section 7.3):
/// Projects the pet's intended click trajectory and immediately emits `CuaUserYield`
/// if the human moves their physical mouse!
@MainActor
final class GhostCursorOverlayController {
    private var panel: NSPanel?
    private var mouseMoveMonitor: Any?
    private weak var client: StemUdsClient?

    init(client: StemUdsClient) {
        self.client = client
    }

    func update(state: GhostCursorState) {
        if state.visible {
            showOverlay(state: state)
        } else {
            hideOverlay()
        }
    }

    private func showOverlay(state: GhostCursorState) {
        guard let screen = NSScreen.main else { return }
        if panel == nil {
            let p = NSPanel(
                contentRect: screen.frame,
                styleMask: [.borderless, .nonactivatingPanel],
                backing: .buffered,
                defer: false
            )
            p.level = .screenSaver
            p.isOpaque = false
            p.backgroundColor = .clear
            p.ignoresMouseEvents = true
            p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
            panel = p
        }

        panel?.contentView = NSHostingView(rootView: GhostClawCanvas(state: state))
        panel?.orderFrontRegardless()

        if mouseMoveMonitor == nil {
            mouseMoveMonitor = NSEvent.addGlobalMonitorForEvents(matching: .mouseMoved) { [weak self] _ in
                Task { @MainActor in
                    self?.client?.sendCuaUserYield(reason: "human moved physical mouse during Ghost Claw CUA")
                    self?.hideOverlay()
                }
            }
        }
    }

    func hideOverlay() {
        panel?.orderOut(nil)
        if let m = mouseMoveMonitor {
            NSEvent.removeMonitor(m)
            mouseMoveMonitor = nil
        }
    }
}

private struct GhostClawCanvas: View {
    let state: GhostCursorState

    var body: some View {
        GeometryReader { _ in
            VStack(spacing: 4) {
                ZStack {
                    Circle()
                        .stroke(Color.cyan.opacity(0.8), lineWidth: 2.5)
                        .frame(width: 34, height: 34)
                    Image(systemName: "pawprint.fill")
                        .font(.system(size: 16))
                        .foregroundStyle(.cyan.opacity(0.9))
                }
                if !state.actionLabel.isEmpty {
                    Text(state.actionLabel)
                        .font(.system(size: 11, weight: .semibold, design: .rounded))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(.ultraThinMaterial, in: Capsule())
                        .foregroundStyle(.cyan)
                }
            }
            .position(x: state.x, y: state.y)
        }
        .allowsHitTesting(false)
    }
}
