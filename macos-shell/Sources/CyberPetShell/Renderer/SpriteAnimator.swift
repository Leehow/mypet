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

/// Loads ONE razor-sharp transparent PNG per emotion (`<mood>_0.png`) with ZERO cross-fade/frame-swap ghosting!
/// Motion is driven purely by real-time 60Hz GPU transforms, damped spring physics, and vector particle Canvas
/// inside `PetAvatarView` for crisp, dizzy-free desktop animation.
@MainActor
final class SpriteBank: ObservableObject {
    @Published private(set) var primaryByEmotion: [PetEmotion: SpriteFrame] = [:]
    @Published var temporaryOverride: PetEmotion?
    @Published var currentDisplayedEmotion: PetEmotion = .active_happy

    private var overrideResetTask: DispatchWorkItem?
    private let customSpritesDir: URL

    init(customSpritesDir: URL) {
        self.customSpritesDir = customSpritesDir
        reloadSprites()
    }

    func reloadSprites() {
        var loaded: [PetEmotion: SpriteFrame] = [:]
        for emotion in PetEmotion.allCases {
            // Pick the cleanest single static PNG keyframe (`<mood>_0.png`, fallback `_3.png`, `_1.png`, `_2.png`)
            // NEVER load blended APNG/GIF frame loops so there is ZERO double-image ghosting!
            let candidates = [
                "\(emotion.rawValue)_0.png",
                "\(emotion.rawValue)_3.png",
                "\(emotion.rawValue)_1.png",
                "\(emotion.rawValue)_2.png",
                "\(emotion.rawValue).png"
            ]
            for filename in candidates {
                if let url = locateResource(named: filename),
                   let img = NSImage(contentsOf: url),
                   let frame = Self.makeSpriteFrame(img) {
                    loaded[emotion] = frame
                    break
                }
            }
        }
        self.primaryByEmotion = loaded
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

    func sprite(for emotion: PetEmotion) -> SpriteFrame? {
        primaryByEmotion[emotion] ?? primaryByEmotion[.active_happy]
    }

    /// Exact pixel-level alpha sampling against DaFeiYu's crisp static silhouette.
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

        if let frame = sprite(for: currentDisplayedEmotion) {
            return frame.alphaAt(nx: nx, nyBottomUp: ny)
        }
        let d = hypot((nx - 0.5) / 0.36, (ny - 0.5) / 0.42)
        return d <= 1.0 ? 1.0 : 0.0
    }

    private func locateResource(named filename: String) -> URL? {
        // 1. User-generated override in ~/.pet/live/sprites/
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

    private static func makeSpriteFrame(_ image: NSImage) -> SpriteFrame? {
        guard let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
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
        return SpriteFrame(image: image, width: w, height: h, alphaBytes: alphas)
    }
}
