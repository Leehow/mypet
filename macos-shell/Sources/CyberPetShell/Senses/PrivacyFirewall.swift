import AppKit
import ApplicationServices
import Foundation

/// Hardware-level source privacy firewall (Section 3.2):
/// Immediately drops frames and emits `[隐私遮蔽]` when focused on password managers,
/// banking/payment pages, or macOS `AXSecureTextField` password inputs.
enum PrivacyFirewall {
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
        "支付", "checkout", "wallet", "private browsing", "无痕", "incognito"
    ]

    static func shouldRedact(bundleId: String, windowTitle: String) -> Bool {
        let lowerBundle = bundleId.lowercased()
        if blockedBundlePrefixes.contains(where: { lowerBundle.hasPrefix($0) }) {
            return true
        }
        let lowerTitle = windowTitle.lowercased()
        if sensitiveTitleKeywords.contains(where: { lowerTitle.contains($0) }) {
            return true
        }
        if isFocusedOnSecureTextField() {
            return true
        }
        return false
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
