import AppKit
import CoreGraphics
import Foundation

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

    var badgeText: String? {
        switch self {
        case .sleeping_nrem: return "Zzz 浅睡整理记忆"
        case .dreaming_rem: return "✦ REM 梦境打铁中"
        case .surfing_idle: return "🌐 静默无头冲浪中"
        case .stressed_overtime: return "💧 在岗硬撑中"
        case .grumpy_tired: return "💢 没吃饱喵!"
        case .eating_happy: return "🍚 干饭真香~"
        case .drowsy_blinking: return "😪 眼皮打架中"
        case .active_happy: return nil
        }
    }

    /// Natural frame cycle timing & frame order per emotion.
    var frameSequence: [Int] {
        switch self {
        case .active_happy: return [0, 1, 0, 2, 1, 3, 2, 0]
        case .drowsy_blinking: return [0, 1, 2, 2, 3, 1]
        case .sleeping_nrem: return [0, 1, 2, 2, 1, 3]
        case .dreaming_rem: return [0, 1, 2, 3, 2, 1]
        case .surfing_idle: return [0, 1, 2, 1, 3, 0]
        case .stressed_overtime: return [0, 1, 2, 3, 0]
        case .grumpy_tired: return [0, 1, 2, 3, 0]
        case .eating_happy: return [0, 1, 0, 1, 2, 3]
        }
    }

    var frameIntervalSecs: Double {
        switch self {
        case .sleeping_nrem: return 0.72
        case .dreaming_rem: return 0.55
        case .drowsy_blinking: return 0.65
        case .active_happy: return 0.58
        case .surfing_idle: return 0.45
        case .stressed_overtime: return 0.52
        case .grumpy_tired: return 0.42
        case .eating_happy: return 0.36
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
    let width: Int
    let height: Int
    let alphaBytes: [UInt8]

    /// Samples exact pixel alpha in [0.0, 1.0] for normalized coordinates (nx, ny) in [0, 1],
    /// where ny = 0 is bottom (AppKit panel coordinates) and ny = 1 is top.
    func alphaAt(nx: CGFloat, nyBottomUp: CGFloat) -> CGFloat {
        guard width > 0, height > 0, nx >= 0, nx <= 1, nyBottomUp >= 0, nyBottomUp <= 1 else {
            return 0.0
        }
        let px = min(width - 1, max(0, Int(nx * CGFloat(width))))
        // Bitmap data is top-down while AppKit view coords are bottom-up
        let py = min(height - 1, max(0, Int((1.0 - nyBottomUp) * CGFloat(height))))
        let idx = py * width + px
        guard idx >= 0 && idx < alphaBytes.count else { return 0.0 }
        return CGFloat(alphaBytes[idx]) / 255.0
    }
}

/// Loads all multi-frame DaFeiYu emotion PNGs and provides exact pixel-level alpha hit-testing.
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
            var list: [SpriteFrame] = []
            for idx in 0..<4 {
                let filename = "\(emotion.rawValue)_\(idx).png"
                if let img = loadImage(named: filename), let frame = Self.makeSpriteFrame(img) {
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
        let seq = emotion.frameSequence
        let step = Int(floor(time / emotion.frameIntervalSecs)) % seq.count
        let frameIndex = seq[step] % list.count
        return (list[frameIndex], frameIndex)
    }

    /// Exact pixel-level alpha sampling against the currently displayed DaFeiYu sprite frame!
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
        // Fallback geometric circle if no sprite loaded
        let d = hypot((nx - 0.5) / 0.36, (ny - 0.5) / 0.42)
        return d <= 1.0 ? 1.0 : 0.0
    }

    private func loadImage(named filename: String) -> NSImage? {
        // 1. User-generated override in ~/.pet/live/sprites/
        let customUrl = customSpritesDir.appendingPathComponent(filename)
        if FileManager.default.fileExists(atPath: customUrl.path),
           let img = NSImage(contentsOf: customUrl) {
            return img
        }
        // 2. App bundle Resources/Sprites/
        if let resUrl = Bundle.main.resourceURL?.appendingPathComponent("Sprites/\(filename)"),
           FileManager.default.fileExists(atPath: resUrl.path),
           let img = NSImage(contentsOf: resUrl) {
            return img
        }
        // 3. SwiftPM Bundle.module Resources/Sprites/
        if let modUrl = Bundle.module.url(forResource: "Sprites/\(filename.replacingOccurrences(of: ".png", with: ""))", withExtension: "png", subdirectory: "Resources")
            ?? Bundle.module.resourceURL?.appendingPathComponent("Resources/Sprites/\(filename)"),
           FileManager.default.fileExists(atPath: modUrl.path),
           let img = NSImage(contentsOf: modUrl) {
            return img
        }
        return nil
    }

    private static func makeSpriteFrame(_ image: NSImage) -> SpriteFrame? {
        guard let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
            return nil
        }
        // Downsample hit-test mask to 120x120 for instant O(1) pixel alpha lookup
        let w = 120
        let h = 120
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
        return SpriteFrame(image: image, width: w, height: h, alphaBytes: alphas)
    }
}
