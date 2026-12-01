import AppKit
import CoreGraphics
import Foundation

/// Switchable visual character skins — complete 10-sister AI娘 family (each with its own 100 expressions = 1,000 total!)
/// Ordered cleanly in the iconic 5x2 showcase layout.
enum PetSkin: String, CaseIterable, Identifiable, Codable {
    case deepseek
    case grok
    case kimi
    case doubao
    case minimax
    case glm
    case claude
    case chatgpt
    case gemini
    case qwen

    var id: String { rawValue }

    var icon: String {
        switch self {
        case .deepseek: return "🐳"
        case .grok: return "🖤"
        case .kimi: return "🌙"
        case .doubao: return "💜"
        case .minimax: return "🐚"
        case .glm: return "📓"
        case .claude: return "🧡"
        case .chatgpt: return "🐉"
        case .gemini: return "✦"
        case .qwen: return "🪭"
        }
    }

    var compactLabel: String {
        switch self {
        case .deepseek: return "DeepSeek娘"
        case .grok: return "Grok娘"
        case .kimi: return "Kimi娘"
        case .doubao: return "豆包娘"
        case .minimax: return "MiniMax娘"
        case .glm: return "GLM娘"
        case .claude: return "Claude娘"
        case .chatgpt: return "ChatGPT娘"
        case .gemini: return "Gemini娘"
        case .qwen: return "千问娘"
        }
    }

    var shortName: String {
        switch self {
        case .deepseek: return "DeepSeek娘 (蓝鲸大肥鱼)"
        case .grok: return "Grok娘 (黑金哥特双马尾)"
        case .kimi: return "Kimi娘 (银发月光萝莉)"
        case .doubao: return "豆包娘 (紫青赛博偶像)"
        case .minimax: return "MiniMax娘 (橘粉导演海螺)"
        case .glm: return "GLM娘 (黑发黑白女仆)"
        case .claude: return "Claude娘 (暖橘星芒大小姐)"
        case .chatgpt: return "ChatGPT娘 (纯白龙翼天使)"
        case .gemini: return "Gemini娘 (星穹异瞳狐耳)"
        case .qwen: return "千问娘 (青花瓷国风少女)"
        }
    }

    var subtitle: String {
        switch self {
        case .deepseek: return "蓝鲸女仆"
        case .grok: return "黑金战斧"
        case .kimi: return "银发弦月"
        case .doubao: return "紫青光环"
        case .minimax: return "导演海螺"
        case .glm: return "黑白书卷"
        case .claude: return "暖橘星芒"
        case .chatgpt: return "白龙公主"
        case .gemini: return "星穹狐耳"
        case .qwen: return "青花国风"
        }
    }

    /// Subdirectory under `Sprites/` holding the 100 `<expr_id>.png` files for this skin
    var resourceSubpath: String {
        switch self {
        case .deepseek: return "expressions"
        default: return "skins/\(rawValue)"
        }
    }
}

/// Legacy 8-mood enum kept for backwards compatibility with older callers & fallback assets.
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

    var defaultExpressionId: String {
        switch self {
        case .active_happy: return "joy_wave"
        case .drowsy_blinking: return "sleep_yawn"
        case .sleeping_nrem: return "sleep_curled"
        case .dreaming_rem: return "sleep_dream_float"
        case .surfing_idle: return "cur_browse_tablet"
        case .stressed_overtime: return "stress_overtime"
        case .grumpy_tired: return "grump_pout"
        case .eating_happy: return "food_rice_bowl"
        }
    }

    static func fromPoseHint(_ hint: String, isSurfing: Bool) -> PetEmotion {
        if isSurfing { return .surfing_idle }
        switch hint {
        case "sleeping_nrem": return .sleeping_nrem
        case "dreaming_rem": return .dreaming_rem
        case "surfing_idle": return .surfing_idle
        case "stressed_overtime", "fatigued_low_battery": return .stressed_overtime
        case "grumpy_tired", "hungry_craving": return .grumpy_tired
        case "drowsy_blinking", "discomfort_cozy": return .drowsy_blinking
        case "eating_happy": return .eating_happy
        default: return .active_happy
        }
    }
}

struct ExpressionCategory: Codable, Identifiable, Equatable {
    let id: String
    let name: String
    let icon: String
}

struct ExpressionDescriptor: Codable, Identifiable, Equatable {
    let id: String
    let category: String
    let display_name: String
    let motion_profile: String
    let prompt: String?
    let keywords: [String]?
}

struct ExpressionCatalogManifest: Codable {
    let version: Int
    let categories: [ExpressionCategory]
    let legacy_map: [String: String]
    let expressions: [ExpressionDescriptor]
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

/// Dynamic 100-Expression Sprite Engine with lightweight LRU lazy caching:
/// - Loads `expressions.json` (10 categories x 10 expressions = 100 unique razor-sharp PNG poses)
/// - Decodes PNGs lazily on demand and keeps up to 32 hot frames cached in RAM (~10 MB total!)
/// - Preserves 100% compatibility with legacy 8-mood hints and custom user sprites in `~/.pet/live/sprites/`
/// - ZERO APNG/GIF frame-swap ghosting: 60Hz GPU transforms + vector particles driven by `motion_profile`!
@MainActor
final class SpriteBank: ObservableObject {
    @Published private(set) var categories: [ExpressionCategory] = []
    @Published private(set) var catalog: [ExpressionDescriptor] = []
    @Published var activeSkin: PetSkin = .deepseek
    @Published var temporaryOverrideId: String?
    @Published var currentDisplayedExpressionId: String = "joy_wave"

    private var descriptorById: [String: ExpressionDescriptor] = [:]
    private var legacyMap: [String: String] = [:]
    private var lruCache: [String: SpriteFrame] = [:]
    private var lruOrder: [String] = []
    private let maxCachedFrames: Int = 32
    private var thumbnailCache: [String: NSImage] = [:]
    private var skinPortraitCache: [PetSkin: NSImage] = [:]

    private var overrideResetTask: DispatchWorkItem?
    private let customSpritesDir: URL

    init(customSpritesDir: URL, initialSkin: PetSkin = .deepseek) {
        self.customSpritesDir = customSpritesDir
        self.activeSkin = initialSkin
        reloadSprites()
    }

    func setSkin(_ skin: PetSkin) {
        guard activeSkin != skin else { return }
        activeSkin = skin
        lruCache.removeAll()
        lruOrder.removeAll()
        thumbnailCache.removeAll()
        _ = sprite(forId: currentDisplayedExpressionId)
        triggerTemporaryExpression("joy_wave", durationSecs: 3.5)
    }

    /// Loads a crisp preview portrait (`joy_wave.png`) for any skin card in Settings.
    func previewPortrait(for skin: PetSkin) -> NSImage? {
        if let hit = skinPortraitCache[skin] {
            return hit
        }
        if let url = locateSpriteFile(forId: "joy_wave", skin: skin),
           let img = NSImage(contentsOf: url) {
            skinPortraitCache[skin] = img
            return img
        }
        return nil
    }

    func reloadSprites() {
        lruCache.removeAll()
        lruOrder.removeAll()
        thumbnailCache.removeAll()
        skinPortraitCache.removeAll()
        loadCatalogManifest()
        // Pre-warm primary idle sprite so first frame renders with zero latency
        _ = sprite(forId: "joy_wave")
    }

    private func loadCatalogManifest() {
        if let url = locateManifest(),
           let data = try? Data(contentsOf: url),
           let manifest = try? JSONDecoder().decode(ExpressionCatalogManifest.self, from: data),
           !manifest.expressions.isEmpty {
            self.categories = manifest.categories
            self.catalog = manifest.expressions
            self.legacyMap = manifest.legacy_map
            var map: [String: ExpressionDescriptor] = [:]
            for item in manifest.expressions {
                map[item.id] = item
            }
            self.descriptorById = map
            return
        }

        // Fallback manifest from legacy 8 moods if expressions.json is somehow missing
        self.categories = [ExpressionCategory(id: "legacy", name: "基础表情", icon: "🐟")]
        self.catalog = PetEmotion.allCases.map { emo in
            ExpressionDescriptor(
                id: emo.rawValue,
                category: "legacy",
                display_name: emo.displayName,
                motion_profile: defaultMotionProfile(for: emo.rawValue),
                prompt: nil,
                keywords: nil
            )
        }
        self.legacyMap = [:]
        var map: [String: ExpressionDescriptor] = [:]
        for item in self.catalog { map[item.id] = item }
        self.descriptorById = map
    }

    func expressions(in categoryId: String) -> [ExpressionDescriptor] {
        if categoryId == "all" {
            return catalog
        }
        return catalog.filter { $0.category == categoryId }
    }

    func descriptor(for id: String) -> ExpressionDescriptor? {
        descriptorById[id]
    }

    func motionProfile(for id: String) -> String {
        if let desc = descriptorById[id] {
            return desc.motion_profile
        }
        return defaultMotionProfile(for: id)
    }

    func displayName(for id: String) -> String {
        descriptorById[id]?.display_name ?? id
    }

    func triggerTemporaryExpression(_ expressionId: String, durationSecs: Double = 8.0) {
        let resolved = resolveExpressionId(from: expressionId, isSurfing: false)
        overrideResetTask?.cancel()
        temporaryOverrideId = resolved
        let task = DispatchWorkItem { [weak self] in
            Task { @MainActor in
                self?.temporaryOverrideId = nil
            }
        }
        overrideResetTask = task
        DispatchQueue.main.asyncAfter(deadline: .now() + durationSecs, execute: task)
    }

    func triggerTemporaryEmotion(_ emotion: PetEmotion, durationSecs: Double = 6.0) {
        triggerTemporaryExpression(emotion.defaultExpressionId, durationSecs: durationSecs)
    }

    func triggerRandomExpression(durationSecs: Double = 8.0) {
        guard !catalog.isEmpty else { return }
        let candidates = catalog.filter { $0.id != currentDisplayedExpressionId }
        if let picked = (candidates.isEmpty ? catalog : candidates).randomElement() {
            triggerTemporaryExpression(picked.id, durationSecs: durationSecs)
        }
    }

    /// Resolves any expression ID, category name, or legacy 8-mood hint into a canonical expression ID.
    func resolveExpressionId(from rawHint: String, isSurfing: Bool) -> String {
        if isSurfing {
            return descriptorById["cur_browse_tablet"] != nil ? "cur_browse_tablet" : "surfing_idle"
        }
        let cleaned = rawHint.trimmingCharacters(in: .whitespacesAndNewlines)
        if descriptorById[cleaned] != nil {
            return cleaned
        }
        if let mapped = legacyMap[cleaned], descriptorById[mapped] != nil {
            return mapped
        }
        // If caller passed a category name (e.g. "science" or "grumpy"), pick first item in category
        if let firstInCat = catalog.first(where: { $0.category == cleaned }) {
            return firstInCat.id
        }
        // Legacy fallback map
        if let legacy = PetEmotion(rawValue: cleaned) {
            let defId = legacy.defaultExpressionId
            if descriptorById[defId] != nil {
                return defId
            }
            return legacy.rawValue
        }
        return descriptorById["joy_wave"] != nil ? "joy_wave" : "active_happy"
    }

    /// Returns a crisp cached SpriteFrame (with pixel alpha mask) for any of the 100 expressions!
    func sprite(forId rawId: String) -> SpriteFrame? {
        let id = resolveExpressionId(from: rawId, isSurfing: false)
        if let hit = lruCache[id] {
            touchLRU(id)
            return hit
        }
        if let loaded = loadSpriteFrameFromDisk(id: id) {
            insertLRU(id: id, frame: loaded)
            return loaded
        }
        // Fallback to joy_wave or active_happy
        if id != "joy_wave", let fallback = lruCache["joy_wave"] ?? loadSpriteFrameFromDisk(id: "joy_wave") {
            insertLRU(id: "joy_wave", frame: fallback)
            return fallback
        }
        if id != "active_happy", let legacy = loadSpriteFrameFromDisk(id: "active_happy") {
            insertLRU(id: "active_happy", frame: legacy)
            return legacy
        }
        return nil
    }

    /// Backwards-compatible accessor for PetEmotion callers (e.g., Settings header, Chat History avatar).
    func sprite(for emotion: PetEmotion) -> SpriteFrame? {
        sprite(forId: emotion.defaultExpressionId) ?? sprite(forId: emotion.rawValue)
    }

    /// Lightweight thumbnail loader for the 100-expression Settings gallery (avoids computing alpha masks for all 100).
    func thumbnailImage(forId id: String) -> NSImage? {
        if let hit = thumbnailCache[id] {
            return hit
        }
        if let frame = lruCache[id] {
            return frame.image
        }
        guard let url = locateSpriteFile(forId: id), let img = NSImage(contentsOf: url) else {
            return nil
        }
        if thumbnailCache.count >= 120 {
            thumbnailCache.removeAll()
        }
        thumbnailCache[id] = img
        return img
    }

    /// Exact pixel-level alpha sampling against DaFeiYu's currently displayed silhouette.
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

        if let frame = sprite(forId: currentDisplayedExpressionId) {
            return frame.alphaAt(nx: nx, nyBottomUp: ny)
        }
        let d = hypot((nx - 0.5) / 0.36, (ny - 0.5) / 0.42)
        return d <= 1.0 ? 1.0 : 0.0
    }

    // MARK: - LRU Cache & Resource Resolution

    private func touchLRU(_ id: String) {
        if let idx = lruOrder.firstIndex(of: id) {
            lruOrder.remove(at: idx)
        }
        lruOrder.append(id)
    }

    private func insertLRU(id: String, frame: SpriteFrame) {
        lruCache[id] = frame
        touchLRU(id)
        while lruOrder.count > maxCachedFrames {
            let oldest = lruOrder.removeFirst()
            if oldest != currentDisplayedExpressionId && oldest != "joy_wave" {
                lruCache.removeValue(forKey: oldest)
            }
        }
    }

    private func loadSpriteFrameFromDisk(id: String) -> SpriteFrame? {
        guard let url = locateSpriteFile(forId: id),
              let img = NSImage(contentsOf: url) else {
            return nil
        }
        return Self.makeSpriteFrame(img)
    }

    private func locateManifest() -> URL? {
        let customUrl = customSpritesDir.appendingPathComponent("expressions.json")
        if FileManager.default.fileExists(atPath: customUrl.path) {
            return customUrl
        }
        if let resUrl = Bundle.main.resourceURL?.appendingPathComponent("Sprites/expressions.json"),
           FileManager.default.fileExists(atPath: resUrl.path) {
            return resUrl
        }
        if let modRoot = Self.safeSwiftPMBundleResourceURL() {
            for rel in ["Resources/Sprites/expressions.json", "Sprites/expressions.json"] {
                let u = modRoot.appendingPathComponent(rel)
                if FileManager.default.fileExists(atPath: u.path) {
                    return u
                }
            }
        }
        return nil
    }

    private func locateSpriteFile(forId id: String, skin: PetSkin? = nil) -> URL? {
        let targetSkin = skin ?? activeSkin
        var relativeCandidates: [String] = [
            "\(targetSkin.resourceSubpath)/\(id).png"
        ]
        // Graceful fallback to DeepSeek base expressions if a custom/new skin frame is not present yet
        if targetSkin != .deepseek {
            relativeCandidates.append("expressions/\(id).png")
        }
        relativeCandidates.append(contentsOf: [
            "\(id).png",
            "\(id)_0.png",
            "\(id)_3.png",
            "\(id)_1.png",
            "\(id)_2.png"
        ])
        for rel in relativeCandidates {
            // 1. User override in ~/.pet/live/sprites/
            let customUrl = customSpritesDir.appendingPathComponent(rel)
            if FileManager.default.fileExists(atPath: customUrl.path) {
                return customUrl
            }
            // 2. App bundle Contents/Resources/Sprites/
            if let resUrl = Bundle.main.resourceURL?.appendingPathComponent("Sprites/\(rel)"),
               FileManager.default.fileExists(atPath: resUrl.path) {
                return resUrl
            }
            // 3. Safe SwiftPM dev bundle fallback (NEVER invokes crashing Bundle.module fatalError!)
            if let modRoot = Self.safeSwiftPMBundleResourceURL() {
                for prefix in ["Resources/Sprites/", "Sprites/"] {
                    let u = modRoot.appendingPathComponent("\(prefix)\(rel)")
                    if FileManager.default.fileExists(atPath: u.path) {
                        return u
                    }
                }
            }
        }
        return nil
    }

    private static func safeSwiftPMBundleResourceURL() -> URL? {
        let bundleName = "CyberPetShell_CyberPetShell.bundle"
        let exeDir = Bundle.main.executableURL?.deletingLastPathComponent()
        let probes: [URL?] = [
            Bundle.main.resourceURL?.appendingPathComponent(bundleName),
            Bundle.main.bundleURL.appendingPathComponent(bundleName),
            exeDir?.appendingPathComponent(bundleName)
        ]
        for p in probes.compactMap({ $0 }) {
            if let b = Bundle(url: p), let res = b.resourceURL {
                return res
            }
        }
        return nil
    }

    private func defaultMotionProfile(for id: String) -> String {
        if id.hasPrefix("aff_") { return "heart" }
        if id.hasPrefix("grump_") || id == "grumpy_tired" || id == "hungry_craving" { return "puff" }
        if id.hasPrefix("sci_") { return "glow" }
        if id.hasPrefix("cur_") || id == "surfing_idle" { return "idea" }
        if id.hasPrefix("sleep_dream") || id == "dreaming_rem" { return "float" }
        if id.hasPrefix("sleep_yawn") || id.hasPrefix("sleep_droopy") || id == "drowsy_blinking" { return "nod" }
        if id.hasPrefix("sleep_") || id == "sleeping_nrem" || id == "fatigued_low_battery" || id == "discomfort_cozy" { return "sleep" }
        if id.hasPrefix("shy_") || id.hasPrefix("stress_") || id == "stressed_overtime" { return "shiver" }
        if id.hasPrefix("play_") { return "sparkle" }
        return "bounce"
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
