import AppKit
import CoreGraphics
import Foundation

/// Borderless, non-activating floating NSPanel with pixel-exact Alpha click-through (Section 3.1),
/// context-menu lock (prevents flickering), and floating speech-bubble hit-testing.
final class PetPanel: NSPanel {
    var inputBarVisible: Bool = false {
        didSet { updateClickThroughForCurrentMouse() }
    }
    var contextMenuOpen: Bool = false {
        didSet {
            if contextMenuOpen {
                self.ignoresMouseEvents = false
            } else {
                updateClickThroughForCurrentMouse()
            }
        }
    }
    var hasFloatingBubble: Bool = false
    var hasSignOffCard: Bool = false
    var petDisplaySize: CGFloat = 210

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
        inputBarVisible || hasSignOffCard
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
        if contextMenuOpen || hasSignOffCard {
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

        // Interactive input bar sits at the bottom when open
        if inputBarVisible && localPt.y <= 340 {
            if self.ignoresMouseEvents {
                self.ignoresMouseEvents = false
            }
            return
        }

        // Interactive floating speech/thought bubble sits above DaFeiYu's head
        let bubbleBaseY: CGFloat = (inputBarVisible ? 66 : 0) + petDisplaySize
        if hasFloatingBubble && localPt.y >= bubbleBaseY - 12 && localPt.x >= frame.width - 350 {
            if self.ignoresMouseEvents {
                self.ignoresMouseEvents = false
            }
            return
        }

        // Otherwise sample exact pixel alpha of DaFeiYu's current animation frame!
        let petOriginY: CGFloat = inputBarVisible ? 58 : 0
        let shiftedPt = NSPoint(x: localPt.x, y: localPt.y - petOriginY)
        let alpha = alphaLookup?(shiftedPt, frame.size) ?? 0.0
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
