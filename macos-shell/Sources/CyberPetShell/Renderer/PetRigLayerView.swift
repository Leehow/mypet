import AppKit
import QuartzCore
import SwiftUI

/// Everything the avatar shows in one frame, computed by `PetAvatarView`.
/// Coordinates follow SwiftUI: origin top-left, y down, inside a `size` x `size` square.
struct PetRigFrame {
    var size: CGFloat
    var sprite: NSImage?
    var isRemDreaming: Bool
    /// 0..1 dream nebula pulse (REM only)
    var dreamPulse: Double
    var scaleX: CGFloat
    var scaleY: CGFloat
    var tiltDegrees: Double
    var offsetX: CGFloat
    var offsetY: CGFloat
    var shadowScale: CGFloat
    var shadowOpacity: Double
    var glowColor: Color
    var glowRadius: CGFloat
    var particles: [ParticlePrimitive]
}

/// Draws the avatar with Core Animation layers driven by the display link.
///
/// The previous SwiftUI `TimelineView` re-evaluated and diffed the whole avatar view
/// tree 60 times a second on the main thread (~22% CPU). Here each frame only sets
/// a handful of layer properties (transform, opacity, position); rasterizing,
/// shadows and compositing happen in the render server on the GPU.
struct PetRigLayerView: NSViewRepresentable {
    /// Called once per display refresh with the frame timestamp.
    var frameProvider: (TimeInterval) -> PetRigFrame

    func makeNSView(context: Context) -> PetRigNSView {
        let v = PetRigNSView()
        v.frameProvider = frameProvider
        return v
    }

    func updateNSView(_ nsView: PetRigNSView, context: Context) {
        nsView.frameProvider = frameProvider
    }

    static func dismantleNSView(_ nsView: PetRigNSView, coordinator: ()) {
        nsView.stopDisplayLink()
    }
}

@MainActor
final class PetRigNSView: NSView {
    var frameProvider: ((TimeInterval) -> PetRigFrame)?

    private var displayLink: CADisplayLink?

    // Back to front, matching the old SwiftUI ZStack order.
    private let dreamNebula = CAGradientLayer()
    private let dreamCloud = CALayer()
    private let dreamCloudGradient = CAGradientLayer()
    private let dreamCloudMask = CAShapeLayer()
    private let groundShadow = CALayer()
    private let groundShadowGradient = CAGradientLayer()
    private let groundShadowMask = CAShapeLayer()
    private let sprite = CALayer()
    private let fallbackBadge = CALayer()
    private let particleRoot = CALayer()

    private var glyphPool: [CALayer] = []
    private var shapePool: [CAShapeLayer] = []
    private var lastSprite: NSImage?
    private var lastShadowTint: Bool?
    private var lastLayoutSize: CGFloat = -1

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.backgroundColor = nil
        layer?.masksToBounds = false
        buildLayers()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    /// Purely visual: clicks, drags and drops go to the SwiftUI bridge on top.
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            startDisplayLink()
        } else {
            stopDisplayLink()
        }
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        let scale = window?.backingScaleFactor ?? 2
        sprite.contentsScale = scale
        lastSprite = nil
        GlyphImageCache.shared.removeAll()
    }

    private func startDisplayLink() {
        guard displayLink == nil else { return }
        let link = displayLink(target: self, selector: #selector(tick(_:)))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 60, preferred: 60)
        link.add(to: .main, forMode: .common)
        displayLink = link
    }

    func stopDisplayLink() {
        displayLink?.invalidate()
        displayLink = nil
    }

    @objc private func tick(_ link: CADisplayLink) {
        guard let provider = frameProvider else { return }
        // The old TimelineView keyed everything off the reference-date clock.
        let t = Date().timeIntervalSinceReferenceDate
        apply(provider(t))
    }

    // MARK: - Layer tree

    private func buildLayers() {
        guard let root = layer else { return }

        dreamNebula.type = .radial
        dreamNebula.startPoint = CGPoint(x: 0.5, y: 0.5)
        dreamNebula.endPoint = CGPoint(x: 1, y: 1)

        dreamCloudGradient.type = .radial
        dreamCloudGradient.startPoint = CGPoint(x: 0.5, y: 0.5)
        dreamCloudGradient.endPoint = CGPoint(x: 1, y: 1)
        dreamCloud.addSublayer(dreamCloudGradient)
        dreamCloud.mask = dreamCloudMask

        groundShadowGradient.type = .radial
        groundShadowGradient.startPoint = CGPoint(x: 0.5, y: 0.5)
        groundShadowGradient.endPoint = CGPoint(x: 1, y: 1)
        groundShadow.addSublayer(groundShadowGradient)
        groundShadow.mask = groundShadowMask

        sprite.contentsGravity = .resizeAspect
        sprite.minificationFilter = .trilinear
        sprite.magnificationFilter = .linear
        sprite.anchorPoint = CGPoint(x: 0.5, y: 0) // bottom center, as SwiftUI `anchor: .bottom`
        sprite.contentsScale = 2

        fallbackBadge.backgroundColor = NSColor.systemBlue.withAlphaComponent(0.75).cgColor
        let label = CATextLayer()
        label.string = "大肥鱼"
        label.font = NSFont.boldSystemFont(ofSize: 13)
        label.fontSize = 13
        label.foregroundColor = NSColor.white.cgColor
        label.alignmentMode = .center
        label.contentsScale = 2
        label.name = "label"
        fallbackBadge.addSublayer(label)
        fallbackBadge.isHidden = true

        for l in [dreamNebula, dreamCloud, groundShadow, sprite, fallbackBadge, particleRoot] as [CALayer] {
            root.addSublayer(l)
        }
    }

    /// Static geometry that only depends on the pet size.
    private func layoutIfSizeChanged(_ s: CGFloat) {
        guard s != lastLayoutSize else { return }
        lastLayoutSize = s

        // REM nebula: circle of diameter 0.96s, gradient 0.06s..0.48s
        dreamNebula.bounds = CGRect(x: 0, y: 0, width: s * 0.96, height: s * 0.96)
        dreamNebula.locations = [NSNumber(value: Double(0.06 / 0.48)), 0.5, 1.0]

        // Dream cloud: ellipse 0.72s x 0.16s clipping a circular gradient (radius 2..0.36s)
        let cloudR = s * 0.36
        dreamCloud.bounds = CGRect(x: 0, y: 0, width: s * 0.72, height: s * 0.16)
        dreamCloudMask.path = CGPath(ellipseIn: dreamCloud.bounds, transform: nil)
        dreamCloudGradient.bounds = CGRect(x: 0, y: 0, width: cloudR * 2, height: cloudR * 2)
        dreamCloudGradient.position = CGPoint(x: dreamCloud.bounds.midX, y: dreamCloud.bounds.midY)
        dreamCloudGradient.locations = [NSNumber(value: Double(2 / cloudR)), 0.5, 1.0]
        dreamCloudGradient.colors = [
            NSColor(red: 0.84, green: 0.80, blue: 1.0, alpha: 0.42).cgColor,
            NSColor(red: 0.58, green: 0.76, blue: 1.0, alpha: 0.18).cgColor,
            NSColor(red: 0.58, green: 0.76, blue: 1.0, alpha: 0).cgColor
        ]

        // Ground shadow gradient: circle radius 4..0.34s, clipped by the shadow ellipse
        let shadowR = s * 0.34
        groundShadowGradient.bounds = CGRect(x: 0, y: 0, width: shadowR * 2, height: shadowR * 2)
        groundShadowGradient.locations = [NSNumber(value: Double(4 / shadowR)), 1.0]

        sprite.bounds = CGRect(x: 0, y: 0, width: s, height: s)
        fallbackBadge.bounds = CGRect(x: 0, y: 0, width: s * 0.6, height: s * 0.6)
        fallbackBadge.cornerRadius = s * 0.3
        fallbackBadge.position = CGPoint(x: s / 2, y: s / 2)
        if let label = fallbackBadge.sublayers?.first {
            label.bounds = CGRect(x: 0, y: 0, width: s * 0.6, height: 18)
            label.position = CGPoint(x: s * 0.3, y: s * 0.3)
        }
        particleRoot.frame = CGRect(x: 0, y: 0, width: s, height: s)
    }

    private func apply(_ f: PetRigFrame) {
        let s = f.size
        guard s > 0 else { return }

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }

        layoutIfSizeChanged(s)
        // Layer space is y-up; SwiftUI offsets are y-down from the frame center.
        let cx = bounds.midX
        let cy = bounds.midY
        func up(_ swiftUIOffsetY: CGFloat) -> CGFloat { cy - swiftUIOffsetY }

        // Dream backdrop
        dreamNebula.isHidden = !f.isRemDreaming
        dreamCloud.isHidden = !f.isRemDreaming
        if f.isRemDreaming {
            let p = f.dreamPulse
            dreamNebula.colors = [
                NSColor(red: 0.62, green: 0.52, blue: 0.98, alpha: 0.26 + 0.08 * p).cgColor,
                NSColor(red: 0.36, green: 0.72, blue: 0.98, alpha: 0.14 + 0.05 * p).cgColor,
                NSColor(red: 0.36, green: 0.72, blue: 0.98, alpha: 0).cgColor
            ]
            dreamNebula.position = CGPoint(x: cx, y: up(f.offsetY * 0.65))
            let k = 0.96 + 0.05 * CGFloat(p)
            dreamNebula.transform = CATransform3DMakeScale(k, k, 1)
            dreamCloud.position = CGPoint(x: cx, y: up(s * 0.36 + f.offsetY * 0.35))
        }

        // Ground shadow: fixed circular gradient, ellipse clip narrows as she lifts off
        if lastShadowTint != f.isRemDreaming {
            lastShadowTint = f.isRemDreaming
            let tint = f.isRemDreaming
                ? NSColor(red: 0.44, green: 0.34, blue: 0.78, alpha: 1)
                : NSColor(red: 0.16, green: 0.32, blue: 0.62, alpha: 1)
            groundShadowGradient.colors = [tint.cgColor, tint.withAlphaComponent(0).cgColor]
        }
        let shadowW = s * 0.56 * f.shadowScale
        let shadowH = s * 0.12
        groundShadow.bounds = CGRect(x: 0, y: 0, width: shadowW, height: shadowH)
        groundShadow.position = CGPoint(x: cx, y: up(s * 0.43))
        groundShadowMask.path = CGPath(ellipseIn: groundShadow.bounds, transform: nil)
        groundShadowGradient.position = CGPoint(x: shadowW / 2, y: shadowH / 2)
        groundShadow.opacity = Float(f.shadowOpacity)

        // Sprite: scale, then rotate about the bottom center, then offset
        if let img = f.sprite {
            sprite.isHidden = false
            fallbackBadge.isHidden = true
            if img !== lastSprite {
                lastSprite = img
                sprite.contents = img.layerContents(forContentsScale: sprite.contentsScale)
            }
            sprite.position = CGPoint(x: cx + f.offsetX, y: (cy - s / 2) - f.offsetY)
            let scale = CATransform3DMakeScale(f.scaleX, f.scaleY, 1)
            // SwiftUI's positive degrees turn clockwise on screen; y-up needs the opposite sign.
            let rotate = CATransform3DMakeRotation(CGFloat(-f.tiltDegrees * .pi / 180), 0, 0, 1)
            sprite.transform = CATransform3DConcat(scale, rotate)
            let glow = NSColor(f.glowColor).usingColorSpace(.sRGB) ?? .clear
            sprite.shadowColor = glow.withAlphaComponent(1).cgColor
            sprite.shadowOpacity = Float(glow.alphaComponent)
            // SwiftUI's shadow radius is the blur extent; CA's is about half of that.
            sprite.shadowRadius = f.glowRadius / 2
            sprite.shadowOffset = CGSize(width: 0, height: -3)
        } else {
            sprite.isHidden = true
            fallbackBadge.isHidden = false
        }

        applyParticles(f.particles, size: s)
    }

    // MARK: - Particles

    private func applyParticles(_ prims: [ParticlePrimitive], size s: CGFloat) {
        var g = 0, sh = 0
        let scale = window?.backingScaleFactor ?? 2
        for p in prims {
            switch p {
            case let .glyph(text, size, weight, rounded, color, center):
                let (rgb, alpha) = Self.split(color)
                guard alpha > 0.004,
                      let entry = GlyphImageCache.shared.image(text: text, weight: weight, rounded: rounded, color: rgb, scale: scale)
                else { continue }
                let l = glyphLayer(g); g += 1
                let k = size / GlyphImageCache.baseSize
                l.contents = entry.image
                l.bounds = CGRect(x: 0, y: 0, width: entry.pointSize.width * k, height: entry.pointSize.height * k)
                l.position = CGPoint(x: center.x, y: s - center.y)
                l.opacity = Float(alpha)
                l.isHidden = false

            case let .ellipse(rect, fill):
                let l = shapeLayer(sh); sh += 1
                l.path = CGPath(ellipseIn: Self.flip(rect, s), transform: nil)
                l.fillColor = Self.cg(fill)
                l.strokeColor = nil
                l.lineWidth = 0
                l.isHidden = false

            case let .roundedRect(rect, radius, fill, stroke, lineWidth):
                let l = shapeLayer(sh); sh += 1
                l.path = CGPath(roundedRect: Self.flip(rect, s), cornerWidth: radius, cornerHeight: radius, transform: nil)
                l.fillColor = Self.cg(fill)
                l.strokeColor = Self.cg(stroke)
                l.lineWidth = lineWidth
                l.isHidden = false
            }
        }
        for i in g..<glyphPool.count where !glyphPool[i].isHidden { glyphPool[i].isHidden = true }
        for i in sh..<shapePool.count where !shapePool[i].isHidden { shapePool[i].isHidden = true }
    }

    private func glyphLayer(_ i: Int) -> CALayer {
        while glyphPool.count <= i {
            let l = CALayer()
            l.contentsGravity = .resize
            l.minificationFilter = .trilinear
            particleRoot.addSublayer(l)
            glyphPool.append(l)
        }
        return glyphPool[i]
    }

    private func shapeLayer(_ i: Int) -> CAShapeLayer {
        while shapePool.count <= i {
            let l = CAShapeLayer()
            // Shapes sit beneath glyphs, as in the old Canvas where they were drawn first.
            particleRoot.insertSublayer(l, at: 0)
            shapePool.append(l)
        }
        return shapePool[i]
    }

    private static func flip(_ r: CGRect, _ s: CGFloat) -> CGRect {
        CGRect(x: r.minX, y: s - r.maxY, width: r.width, height: r.height)
    }

    private static func split(_ c: Color) -> (NSColor, CGFloat) {
        let ns = NSColor(c).usingColorSpace(.sRGB) ?? .white
        return (ns.withAlphaComponent(1), ns.alphaComponent)
    }

    private static func cg(_ c: Color) -> CGColor {
        (NSColor(c).usingColorSpace(.sRGB) ?? .clear).cgColor
    }
}

/// Glyph bitmaps rendered once per (text, weight, design, color) and reused by every frame;
/// per-frame size changes are layer scaling, so no text is laid out at 60 Hz.
@MainActor
final class GlyphImageCache {
    static let shared = GlyphImageCache()
    static let baseSize: CGFloat = 32

    struct Entry {
        let image: CGImage
        let pointSize: CGSize
    }

    private var cache: [String: Entry] = [:]

    func removeAll() { cache.removeAll() }

    func image(text: String, weight: Font.Weight, rounded: Bool, color: NSColor, scale: CGFloat) -> Entry? {
        let r = Int((color.redComponent * 255).rounded())
        let gr = Int((color.greenComponent * 255).rounded())
        let b = Int((color.blueComponent * 255).rounded())
        let key = "\(text)|\(weight)|\(rounded)|\(r),\(gr),\(b)"
        if let e = cache[key] { return e }

        var font = NSFont.systemFont(ofSize: Self.baseSize, weight: Self.nsWeight(weight))
        if rounded, let d = font.fontDescriptor.withDesign(.rounded), let f = NSFont(descriptor: d, size: Self.baseSize) {
            font = f
        }
        let attr = NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: color])
        let sz = attr.size()
        let pw = max(1, Int(ceil(sz.width * scale))), ph = max(1, Int(ceil(sz.height * scale)))
        guard let ctx = CGContext(data: nil, width: pw, height: ph, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.scaleBy(x: scale, y: scale)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: false)
        attr.draw(at: .zero)
        NSGraphicsContext.restoreGraphicsState()
        guard let img = ctx.makeImage() else { return nil }
        let e = Entry(image: img, pointSize: CGSize(width: CGFloat(pw) / scale, height: CGFloat(ph) / scale))
        if cache.count > 256 { cache.removeAll() }
        cache[key] = e
        return e
    }

    private static func nsWeight(_ w: Font.Weight) -> NSFont.Weight {
        switch w {
        case .medium: return .medium
        case .bold: return .bold
        case .semibold: return .semibold
        case .heavy: return .heavy
        default: return .regular
        }
    }
}
