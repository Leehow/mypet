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
    var isDraggingPet: Bool = false {
        didSet {
            if isDraggingPet {
                self.ignoresMouseEvents = false
            } else {
                updateClickThroughForCurrentMouse()
            }
        }
    }
    var hasFloatingBubble: Bool = false
    var hasSignOffCard: Bool = false
    var extrasDrawerOpen: Bool = false
    var petDisplaySize: CGFloat = 210

    var alphaLookup: ((NSPoint, CGSize) -> CGFloat)?
    var onDismissInputBar: (() -> Void)?
    var onClickedOutsideBubble: (() -> Void)?

    private var globalMouseMonitor: Any?
    private var globalClickMonitor: Any?
    private var localMouseMonitor: Any?
    private var localClickMonitor: Any?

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
        self.minSize = contentRect.size
        self.maxSize = contentRect.size

        installAlphaClickThroughMonitors()
    }

    override var canBecomeKey: Bool {
        inputBarVisible || hasSignOffCard
    }

    override var canBecomeMain: Bool { false }

    /// Allow the transparent 640px bubble headroom above DaFeiYu to extend past the top screen edge
    /// so DaFeiYu herself can be dragged freely anywhere on the display (instead of getting trapped near the bottom!).
    override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect {
        frameRect
    }

    override func cancelOperation(_ sender: Any?) {
        if inputBarVisible {
            onDismissInputBar?()
        }
    }

    private func installAlphaClickThroughMonitors() {
        globalMouseMonitor = NSEvent.addGlobalMonitorForEvents(
            matching: [.mouseMoved, .leftMouseDragged, .rightMouseDown]
        ) { [weak self] _ in
            self?.updateClickThroughForCurrentMouse()
        }
        // Dismiss input bar & arm reply-bubble countdown when user clicks anywhere outside Cyber-Pet (desktop / other apps)
        globalClickMonitor = NSEvent.addGlobalMonitorForEvents(
            matching: [.leftMouseDown, .rightMouseDown]
        ) { [weak self] _ in
            guard let self = self, !self.contextMenuOpen else { return }
            let screenPt = NSEvent.mouseLocation
            if !self.frame.contains(screenPt) {
                if self.hasFloatingBubble {
                    self.onClickedOutsideBubble?()
                }
                if self.inputBarVisible {
                    self.onDismissInputBar?()
                }
            }
        }
        localMouseMonitor = NSEvent.addLocalMonitorForEvents(
            matching: [.mouseMoved, .leftMouseDragged]
        ) { [weak self] event in
            self?.updateClickThroughForCurrentMouse()
            return event
        }
        // Also dismiss input bar or arm bubble countdown if user clicks outside the floating bubble inside panel, or presses Esc
        localClickMonitor = NSEvent.addLocalMonitorForEvents(
            matching: [.leftMouseDown, .keyDown]
        ) { [weak self] event in
            guard let self = self, !self.contextMenuOpen, !self.isDraggingPet else { return event }
            if event.type == .keyDown && event.keyCode == 53 && self.inputBarVisible { // Escape
                self.onDismissInputBar?()
                return nil
            }
            if event.type == .leftMouseDown {
                let screenPt = NSEvent.mouseLocation
                let localPt = NSPoint(x: screenPt.x - self.frame.minX, y: screenPt.y - self.frame.minY)
                let maxInputY: CGFloat = self.extrasDrawerOpen ? 260 : 60
                let inInputRegion = self.inputBarVisible && localPt.y <= maxInputY && localPt.x >= self.frame.width - 336
                let petOffsetY: CGFloat = self.inputBarVisible ? 58 : 0
                let petShifted = NSPoint(x: localPt.x, y: localPt.y - petOffsetY)
                let inPet = (self.alphaLookup?(petShifted, self.frame.size) ?? 0.0) > 0.05
                let bubbleBaseY: CGFloat = (self.inputBarVisible ? 66 : 0) + self.petDisplaySize
                let inBubble = self.hasFloatingBubble && localPt.y >= bubbleBaseY - 12 && localPt.x >= self.frame.width - 350
                if self.hasFloatingBubble && !inBubble && !inPet {
                    self.onClickedOutsideBubble?()
                }
                if self.inputBarVisible && !inInputRegion && !inPet && !inBubble {
                    self.onDismissInputBar?()
                }
            }
            return event
        }
    }

    func updateClickThroughForCurrentMouse() {
        if contextMenuOpen || hasSignOffCard || isDraggingPet {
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

        // Interactive input bar sits at the bottom when open (exact pill/drawer height — transparent rest stays click-through!)
        let maxInputY: CGFloat = extrasDrawerOpen ? 260 : 62
        if inputBarVisible && localPt.y <= maxInputY && localPt.x >= frame.width - 336 {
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
        if let gc = globalClickMonitor { NSEvent.removeMonitor(gc) }
        if let l = localMouseMonitor { NSEvent.removeMonitor(l) }
        if let lc = localClickMonitor { NSEvent.removeMonitor(lc) }
    }
}
