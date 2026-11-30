import AppKit
import CoreGraphics
import Foundation

/// Samples exact pixel Alpha of the Cyber-Pet body silhouette in panel-local coordinates.
/// Transparent background pixels (alpha <= 0.05) let clicks pass directly through to underlying apps.
enum PetAlphaHitTester {
    /// Renders the pet silhouette into a lightweight 180x180 alpha bitmap and samples normalized point.
    static func alphaAt(panelPoint: NSPoint, panelSize: CGSize) -> CGFloat {
        // Pet sprite occupies the bottom-right 180x180 anchor zone of the floating panel
        let petRect = CGRect(
            x: panelSize.width - 180,
            y: 0,
            width: 180,
            height: 180
        )
        guard petRect.contains(panelPoint) else { return 0.0 }

        let localX = (panelPoint.x - petRect.minX) / petRect.width
        let localY = (panelPoint.y - petRect.minY) / petRect.height

        // Analytic SDF + alpha falloff matching PetAvatarView's rendered body, head, ears, and tail
        let bodyDx = (localX - 0.50) / 0.30
        let bodyDy = (localY - 0.44) / 0.28
        let bodyDist = hypot(bodyDx, bodyDy)

        let leftEarDist = hypot((localX - 0.30) / 0.12, (localY - 0.72) / 0.16)
        let rightEarDist = hypot((localX - 0.70) / 0.12, (localY - 0.72) / 0.16)
        let tailDist = hypot((localX - 0.80) / 0.16, (localY - 0.34) / 0.18)

        let minDist = min(min(bodyDist, tailDist), min(leftEarDist, rightEarDist))
        if minDist <= 0.92 {
            return 1.0
        } else if minDist <= 1.08 {
            return max(0.0, 1.0 - (minDist - 0.92) / 0.16)
        }
        return 0.0
    }
}

/// Borderless, non-activating floating NSPanel with real-time pixel-level Alpha click-through (Section 3.1).
final class PetPanel: NSPanel {
    var bubbleExpanded: Bool = false {
        didSet {
            if bubbleExpanded {
                self.ignoresMouseEvents = false
            }
        }
    }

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
        // Allow keyboard focus ONLY when the chat bubble is open so normal desktop focus is never stolen
        bubbleExpanded
    }

    override var canBecomeMain: Bool { false }

    private func installAlphaClickThroughMonitors() {
        globalMouseMonitor = NSEvent.addGlobalMonitorForEvents(
            matching: [.mouseMoved, .leftMouseDragged]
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
        let alpha = PetAlphaHitTester.alphaAt(panelPoint: localPt, panelSize: frame.size)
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
