import CryptoKit
import Foundation

/// What the app keeps for the extension (`NotificationKeys` in the shared code).
struct NotificationKeys: Decodable {
    struct Key: Decodable {
        let key: String
        let muted: Bool?
    }

    let showNames: Bool?
    let computers: [String: Key]?
}

/// What a computer sent (`NotificationMessage` in the shared code).
struct NotificationMessage: Decodable {
    let v: Int
    let kind: String
    let workspaceId: String
    let chatId: String
    let title: String
    let project: String
    let text: String
}

struct ReadNotification {
    let computer: String
    let isMuted: Bool
    let message: NotificationMessage
}

extension NotificationKeys {
    static func parse(_ json: Data) -> NotificationKeys? { decode(json) }

    /// Decrypts a message. It does not say which computer sent it: only the key of the right one fits.
    /// The app for Android does the same in `ReadNotification.kt`.
    func read(_ encrypted: String) -> ReadNotification? {
        guard let bytes = Data(base64URL: encrypted), let box = try? AES.GCM.SealedBox(combined: bytes) else { return nil }
        for (computer, key) in computers ?? [:] {
            guard let secret = Data(base64URL: key.key), secret.count == 32,
                  let json = try? AES.GCM.open(box, using: SymmetricKey(data: secret), authenticating: Data("cresoedit push 1".utf8))
            else { continue }
            guard let message: NotificationMessage = decode(json), message.v == 1 else { return nil }
            return ReadNotification(computer: computer, isMuted: key.muted == true, message: message)
        }
        return nil
    }
}

private func decode<T: Decodable>(_ json: Data) -> T? {
    let decoder = JSONDecoder()
    decoder.keyDecodingStrategy = .convertFromSnakeCase
    return try? decoder.decode(T.self, from: json)
}

private extension Data {
    init?(base64URL text: String) {
        let plain = text.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        self.init(base64Encoded: plain + String(repeating: "=", count: (4 - plain.count % 4) % 4))
    }
}
