import AppKit
import CoreGraphics
import Foundation
import ImageIO

enum PetEmotion: String, CaseIterable, Identifiable {
    case active_happy
    case drowsy_blinking
    case sleeping_nrem
    case dreaming_rem
    case surfing_idle
    case stressed_overtime
    case grumpy_tired
    case eating_happy

    var id: String { rawValue }

    var displayName: String {
        switch self {
        case .active_happy: return "元气待机"
        case .drowsy_blinking: return "犯困打哈欠"
        case .sleeping_nrem: return "浅睡蜷尾巴"
        case .dreaming_rem: return "REM梦境打铁"
        case .surfing_idle: return "静默冲浪"
        case .stressed_overtime: return "加班黑眼圈"
        case .grumpy_tired: return "鼓脸没吃饱喵"
        case .eating_happy: return "炫白米饭开心"
        }
    }

    var defaultFrameIntervalSecs: Double {
        switch self {
        case .sleeping_nrem: return 0.080
        case .dreaming_rem: return 0.068
        case .drowsy_blinking: return 0.075
        case .active_happy: return 0.062
        case .surfing_idle: return 0.062
        case .stressed_overtime: return 0.068
        case .grumpy_tired: return 0.056
        case .eating_happy: return 0.056
        }
    }

    static func fromPoseHint(_ hint: String, isSurfing: Bool) -> PetEmotion {
        if isSurfing { return .surfing_idle }
        switch hint {
        case "sleeping_nrem": return .sleeping_nrem
        case "dreaming_rem": return .dreaming_rem
        case "surfing_idle": return .surfing_idle
        case "stressed_overtime": return .stressed_overtime
        case "grumpy_tired": return .grumpy_tired
        case "drowsy_blinking": return .drowsy_blinking
        case "eating_happy": return .eating_happy
        default: return .active_happy
        }
    }
}

struct SpriteFrame {
    let image: NSImage
    let duration: Double
    let width: Int
    let height: Int
    let alphaBytes: [UInt8]

    /// Exact pixel alpha in [0.0, 1.0] for normalized panel coordinates (nyBottomUp = 0 at bottom).
    func alphaAt(nx: CGFloat, nyBottomUp: CGFloat) -> CGFloat {
        guard width > 0, height > 0, nx >= 0, nx <= 1, nyBottomUp >= 0, nyBottomUp <= 1 else {
            return 0.0
        }
        let px = min(width - 1, max(0, Int(nx * CGFloat(width))))
        let py = min(height - 1, max(0, Int((1.0 - nyBottomUp) * CGFloat(height))))
        let idx = py * width + px
        guard idx >= 0 && idx < alphaBytes.count else { return 0.0 }
        return CGFloat(alphaBytes[idx]) / 255.0
    }
}

/// Loads high-FPS smooth animated APNG / GIF files (via native macOS ImageIO) OR fallback numbered PNGs,
/// providing buttery 16fps playback and pixel-exact Alpha click-through!
@MainActor
final class SpriteBank: ObservableObject {
    @Published private(set) var framesByEmotion: [PetEmotion: [SpriteFrame]] = [:]
    @Published var temporaryOverride: PetEmotion?
    @Published var currentDisplayedEmotion: PetEmotion = .active_happy
    @Published var currentDisplayedFrameIdx: Int = 0

    private var overrideResetTask: DispatchWorkItem?
    private let customSpritesDir: URL

    init(customSpritesDir: URL) {
        self.customSpritesDir = customSpritesDir
        reloadSprites()
    }

    func reloadSprites() {
        var loaded: [PetEmotion: [SpriteFrame]] = [:]
        for emotion in PetEmotion.allCases {
            // 1. Prefer high-FPS smooth APNG or GIF (`<mood>.apng` / `<mood>.gif`)!
            if let animUrl = locateResource(named: "\(emotion.rawValue).apng")
                ?? locateResource(named: "\(emotion.rawValue).gif"),
               let animFrames = Self.loadAnimatedFrames(from: animUrl, fallbackDuration: emotion.defaultFrameIntervalSecs),
               !animFrames.isEmpty {
                loaded[emotion] = animFrames
                continue
            }

            // 2. Fallback to numbered PNG frames (`<mood>_0.png` .. `_3.png`)
            var list: [SpriteFrame] = []
            for idx in 0..<4 {
                let filename = "\(emotion.rawValue)_\(idx).png"
                if let url = locateResource(named: filename),
                   let img = NSImage(contentsOf: url),
                   let frame = Self.makeSpriteFrame(img, duration: 0.48) {
                    list.append(frame)
                }
            }
            if !list.isEmpty {
                loaded[emotion] = list
            }
        }
        self.framesByEmotion = loaded
    }

    func triggerTemporaryEmotion(_ emotion: PetEmotion, durationSecs: Double = 6.0) {
        overrideResetTask?.cancel()
        temporaryOverride = emotion
        let task = DispatchWorkItem { [weak self] in
            Task { @MainActor in
                self?.temporaryOverride = nil
            }
        }
        overrideResetTask = task
        DispatchQueue.main.asyncAfter(deadline: .now() + durationSecs, execute: task)
    }

    func frames(for emotion: PetEmotion) -> [SpriteFrame] {
        if let exact = framesByEmotion[emotion], !exact.isEmpty {
            return exact
        }
        return framesByEmotion[.active_happy] ?? []
    }

    func currentFrame(for emotion: PetEmotion, at time: TimeInterval) -> (SpriteFrame?, Int) {
        let list = frames(for: emotion)
        guard !list.isEmpty else { return (nil, 0) }
        let frameDur = list.first?.duration ?? emotion.defaultFrameIntervalSecs
        let totalDur = max(0.1, frameDur * Double(list.count))
        let localT = time.truncatingRemainder(dividingBy: totalDur)
        let idx = min(list.count - 1, max(0, Int(localT / max(0.016, frameDur))))
        return (list[idx], idx)
    }

    /// Exact pixel-level alpha sampling against the currently displayed DaFeiYu animation frame!
    func alphaAt(panelPoint: NSPoint, panelSize: CGSize, petSize: CGFloat) -> CGFloat {
        let petRect = CGRect(
            x: panelSize.width - petSize,
            y: 0,
            width: petSize,
            height: petSize
        )
        guard petRect.contains(panelPoint) else { return 0.0 }
        let nx = (panelPoint.x - petRect.minX) / petRect.width
        let ny = (panelPoint.y - petRect.minY) / petRect.height

        let list = frames(for: currentDisplayedEmotion)
        if !list.isEmpty {
            let idx = min(max(0, currentDisplayedFrameIdx), list.count - 1)
            return list[idx].alphaAt(nx: nx, nyBottomUp: ny)
        }
        let d = hypot((nx - 0.5) / 0.36, (ny - 0.5) / 0.42)
        return d <= 1.0 ? 1.0 : 0.0
    }

    private func locateResource(named filename: String) -> URL? {
        // 1. User-generated / Grok video override in ~/.pet/live/sprites/
        let customUrl = customSpritesDir.appendingPathComponent(filename)
        if FileManager.default.fileExists(atPath: customUrl.path) {
            return customUrl
        }
        // 2. App bundle Contents/Resources/Sprites/
        if let resUrl = Bundle.main.resourceURL?.appendingPathComponent("Sprites/\(filename)"),
           FileManager.default.fileExists(atPath: resUrl.path) {
            return resUrl
        }
        // 3. SwiftPM Bundle.module Resources/Sprites/
        if let modUrl = Bundle.module.resourceURL?.appendingPathComponent("Resources/Sprites/\(filename)"),
           FileManager.default.fileExists(atPath: modUrl.path) {
            return modUrl
        }
        return nil
    }

    private static func loadAnimatedFrames(from url: URL, fallbackDuration: Double) -> [SpriteFrame]? {
        guard let src = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        let count = CGImageSourceGetCount(src)
        guard count > 0 else { return nil }

        var frames: [SpriteFrame] = []
        frames.reserveCapacity(count)
        for i in 0..<count {
            guard let cg = CGImageSourceCreateImageAtIndex(src, i, nil) else { continue }
            var dur = fallbackDuration
            if let props = CGImageSourceCopyPropertiesAtIndex(src, i, nil) as? [CFString: Any] {
                if let png = props[kCGImagePropertyPNGDictionary] as? [CFString: Any],
                   let d = (png[kCGImagePropertyAPNGUnclampedDelayTime] as? Double)
                    ?? (png[kCGImagePropertyAPNGDelayTime] as? Double), d > 0.01 {
                    dur = d
                } else if let gif = props[kCGImagePropertyGIFDictionary] as? [CFString: Any],
                          let d = (gif[kCGImagePropertyGIFUnclampedDelayTime] as? Double)
                            ?? (gif[kCGImagePropertyGIFDelayTime] as? Double), d > 0.01 {
                    dur = d
                }
            }
            let nsImg = NSImage(cgImage: cg, size: NSSize(width: cg.width, height: cg.height))
            if let sf = makeSpriteFrame(nsImg, cgImage: cg, duration: dur) {
                frames.append(sf)
            }
        }
        return frames
    }

    private static func makeSpriteFrame(_ image: NSImage, cgImage: CGImage? = nil, duration: Double) -> SpriteFrame? {
        guard let cg = cgImage ?? image.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
            return nil
        }
        let w = 96
        let h = 96
        var rgba = [UInt8](repeating: 0, count: w * h * 4)
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        guard let ctx = CGContext(
            data: &rgba,
            width: w,
            height: h,
            bitsPerComponent: 8,
            bytesPerRow: w * 4,
            space: colorSpace,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else {
            return nil
        }
        ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
        var alphas = [UInt8](repeating: 0, count: w * h)
        for i in 0..<(w * h) {
            alphas[i] = rgba[i * 4 + 3]
        }
        return SpriteFrame(image: image, duration: duration, width: w, height: h, alphaBytes: alphas)
    }
}
