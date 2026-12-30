import Foundation
import Security
import UserNotifications

/// Runs for a moment when a notification arrives, also while the app is closed, and says what it is
/// about. Without a key that fits it stays as it came: "CresoEdit has news."
final class NotificationService: UNNotificationServiceExtension {
    private var original: UNNotificationContent?
    private var done: ((UNNotificationContent) -> Void)?

    override func didReceive(_ request: UNNotificationRequest, withContentHandler done: @escaping (UNNotificationContent) -> Void) {
        original = request.content
        self.done = done
        guard let encrypted = request.content.userInfo["m"] as? String,
              let keys = storedKeys(),
              let read = keys.read(encrypted), !read.isMuted,
              let content = request.content.mutableCopy() as? UNMutableNotificationContent
        else { return finish(request.content) }
        content.userInfo = [
            "computer": read.computer,
            "workspace": read.message.workspaceId,
            "chat": read.message.chatId,
            "approval": read.message.kind == "approval",
        ]
        let showNames = keys.showNames == true
        content.categoryIdentifier = showNames ? "named" : "news"
        UNUserNotificationCenter.current().getNotificationSettings { settings in
            // A lock screen that always shows previews would show the names as well.
            if showNames || settings.showPreviewsSetting != .always {
                content.title = read.message.title
                content.subtitle = read.message.project
                content.body = read.message.text
            }
            self.finish(content)
        }
    }

    override func serviceExtensionTimeWillExpire() {
        if let original { finish(original) }
    }

    private func finish(_ content: UNNotificationContent) {
        done?(content)
        done = nil
    }

    /// The app stores them in the Keychain (`KeychainStore` in the shared code).
    private func storedKeys() -> NotificationKeys? {
        guard let group = Bundle.main.object(forInfoDictionaryKey: "CresoAppGroup") as? String else { return nil }
        let entry: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: "dev.creso.edit.notifications",
            kSecAttrAccount: "notifications",
            kSecAttrAccessGroup: group,
            kSecReturnData: true,
        ]
        var found: CFTypeRef?
        guard SecItemCopyMatching(entry as CFDictionary, &found) == errSecSuccess, let json = found as? Data else { return nil }
        return NotificationKeys.parse(json)
    }
}
