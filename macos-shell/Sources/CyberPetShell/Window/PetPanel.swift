import AppKit
import CoreGraphics
import Foundation

/// Borderless, non-activating floating NSPanel with TRUE pixel-exact Alpha click-through (Section 3.1).
/// Queries `SpriteBank` for the exact pixel alpha of DaFeiYu's currently displayed animation frame:
/// - alpha <= 0.05 (transparent margin) -> `ignoresMouseEvents = true` (clicks pass straight through!)
/// - alpha > 0.05 (DaFeiYu's body/hair/ears/tail) -> captures left-click, drag, double-click, right-click & file drops!
final class PetPanel: NSPanel {
    var bubbleExpanded: Bool = false {
        didSet {
            if bubbleExpanded {
                self.ignoresMouseEvents = false
            }
        }
    }

    var alphaLookup: ((NSPoint, CGSize) -> CGFloat)?

    private var globalMouseMonitor: Any?
    private var localMouseMonitor: Any?

    init(contentRect: NSRect) {
        super.init(
            contentRect: contentRect,
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        self.isFloatingPanel = true
        self.level = .floating
        self.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        self.isOpaque = false
        self.backgroundColor = .clear
        self.hasShadow = false
        self.isMovableByWindowBackground = false
        self.hidesOnDeactivate = false
        self.ignoresMouseEvents = true

        installAlphaClickThroughMonitors()
    }

    override var canBecomeKey: Bool {
        bubbleExpanded
    }

    override var canBecomeMain: Bool { false }

    private func installAlphaClickThroughMonitors() {
        globalMouseMonitor = NSEvent.addGlobalMonitorForEvents(
            matching: [.mouseMoved, .leftMouseDragged, .rightMouseDown]
        ) { [weak self] _ in
            self?.updateClickThroughForCurrentMouse()
        }
        localMouseMonitor = NSEvent.addLocalMonitorForEvents(
            matching: [.mouseMoved, .leftMouseDragged]
        ) { [weak self] event in
            self?.updateClickThroughForCurrentMouse()
            return event
        }
    }

    func updateClickThroughForCurrentMouse() {
        if bubbleExpanded {
            if self.ignoresMouseEvents {
                self.ignoresMouseEvents = false
            }
            return
        }

        let screenPt = NSEvent.mouseLocation
        let frame = self.frame
        guard frame.contains(screenPt) else {
            if !self.ignoresMouseEvents {
                self.ignoresMouseEvents = true
            }
            return
        }

        let localPt = NSPoint(x: screenPt.x - frame.minX, y: screenPt.y - frame.minY)
        let alpha = alphaLookup?(localPt, frame.size) ?? 0.0
        let shouldPassThrough = alpha <= 0.05
        if self.ignoresMouseEvents != shouldPassThrough {
            self.ignoresMouseEvents = shouldPassThrough
        }
    }

    deinit {
        if let g = globalMouseMonitor { NSEvent.removeMonitor(g) }
        if let l = localMouseMonitor { NSEvent.removeMonitor(l) }
    }
}
