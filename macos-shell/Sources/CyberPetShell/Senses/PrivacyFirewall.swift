import AppKit
import ApplicationServices
import Foundation

/// Hardware-level upstream source privacy firewall (Section 3.2):
/// Immediately drops frames, OCR, AX inspection, and audio transcription when:
/// 1) Host engaged Privacy Pause ("闭眼捂耳"), OR
/// 2) Focused on password managers, banking/payment pages, private browsing, user-blocked apps, or `AXSecureTextField`.
enum PrivacyFirewall {
    private static let lock = NSLock()
    private static var _pausedUntilUnix: UInt64? = nil
    private static var _customBlockedApps: Set<String> = []

    private static let blockedBundlePrefixes: [String] = [
        "com.1password",
        "com.agilebits",
        "com.apple.keychainaccess",
        "com.bitwarden",
        "org.keepassxc",
        "com.dashlane",
        "com.lastpass"
    ]

    private static let sensitiveTitleKeywords: [String] = [
        "1password", "keychain", "钥匙串", "密码", "password", "bank", "网银",
        "支付", "checkout", "wallet", "private browsing", "无痕", "incognito", "隐私浏览"
    ]

    static func setUpstreamPausedUntil(_ unixTs: UInt64?) {
        lock.lock()
        _pausedUntilUnix = unixTs
        lock.unlock()
    }

    static func setCustomBlockedApps(_ apps: [String]) {
        lock.lock()
        _customBlockedApps = Set(apps.map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }.filter { !$0.isEmpty })
        lock.unlock()
    }

    static func isUpstreamPaused() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard let until = _pausedUntilUnix else { return false }
        if until == UInt64.max { return true }
        let now = UInt64(max(0, Date().timeIntervalSince1970))
        if now < until {
            return true
        }
        _pausedUntilUnix = nil
        return false
    }

    static func shouldRedact(bundleId: String, windowTitle: String) -> Bool {
        if isUpstreamPaused() {
            return true
        }
        let lowerBundle = bundleId.lowercased()
        if blockedBundlePrefixes.contains(where: { lowerBundle.hasPrefix($0) }) {
            return true
        }
        let lowerTitle = windowTitle.lowercased()
        if sensitiveTitleKeywords.contains(where: { lowerTitle.contains($0) }) {
            return true
        }
        lock.lock()
        let customHit = _customBlockedApps.contains(where: { lowerBundle.contains($0) || lowerTitle.contains($0) })
        lock.unlock()
        if customHit {
            return true
        }
        if isFocusedOnSecureTextField() {
            return true
        }
        return false
    }

    /// Static per-window check (no pause / focus logic): password managers, banking/checkout/private
    /// browsing titles, and apps the host blocked in Settings. Used to cut windows out of screen glances.
    static func isSensitive(bundleId: String, appName: String, windowTitle: String) -> Bool {
        let lowerBundle = bundleId.lowercased()
        if blockedBundlePrefixes.contains(where: { lowerBundle.hasPrefix($0) }) {
            return true
        }
        let lowerTitle = windowTitle.lowercased()
        let lowerApp = appName.lowercased()
        if sensitiveTitleKeywords.contains(where: { lowerTitle.contains($0) || lowerApp.contains($0) }) {
            return true
        }
        lock.lock()
        defer { lock.unlock() }
        return _customBlockedApps.contains(where: {
            lowerBundle.contains($0) || lowerApp.contains($0) || lowerTitle.contains($0)
        })
    }

    static func isFocusedOnSecureTextField() -> Bool {
        guard AXIsProcessTrusted() else { return false }
        let systemWide = AXUIElementCreateSystemWide()
        var focusedObj: CFTypeRef?
        let status = AXUIElementCopyAttributeValue(
            systemWide,
            kAXFocusedUIElementAttribute as CFString,
            &focusedObj
        )
        guard status == .success, let focused = focusedObj else { return false }
        let element = focused as! AXUIElement
        var subroleObj: CFTypeRef?
        let subStatus = AXUIElementCopyAttributeValue(
            element,
            kAXSubroleAttribute as CFString,
            &subroleObj
        )
        if subStatus == .success, let subrole = subroleObj as? String {
            if subrole == "AXSecureTextField" {
                return true
            }
        }
        return false
    }
}
