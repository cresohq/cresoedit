import Foundation

/// The folder where shared content waits until the app takes it over (`SharedInbox.kt`):
/// `Waiting/<time>-<ID>/` with `share.json` and the images `0`, `1`, … One that is missing could not be read.
struct ShareFolder {
    /// What `share.json` says.
    struct Content: Codable, Equatable {
        var text: String
        var images: Int
    }

    let root: URL

    /// `nil` when the app group is missing, for example because the signature does not name it.
    init?(appGroup: String) {
        guard let shared = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: appGroup) else { return nil }
        self.init(root: shared.appendingPathComponent("NotInBackups", isDirectory: true))
    }

    init(root: URL) {
        self.root = root
    }

    /// Starts one share. The app does not see it before `Draft.finish`.
    func begin(now: Date = Date()) throws -> Draft {
        try create(root)
        var folder = root
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try folder.setResourceValues(values)
        // The time gives the order, and tells the app which ones were left behind.
        let name = "\(Int(now.timeIntervalSince1970 * 1000))-\(UUID().uuidString)"
        let draft = Draft(
            folder: root.appendingPathComponent("Writing", isDirectory: true).appendingPathComponent(name, isDirectory: true),
            target: root.appendingPathComponent("Waiting", isDirectory: true).appendingPathComponent(name, isDirectory: true)
        )
        try create(draft.folder)
        try create(draft.target.deletingLastPathComponent())
        return draft
    }

    private func create(_ folder: URL) throws {
        var attributes: [FileAttributeKey: Any] = [:]
        #if os(iOS)
        // Unreadable while the phone is locked; a file that is being written then can still be finished.
        attributes[.protectionKey] = FileProtectionType.completeUnlessOpen
        #endif
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true, attributes: attributes)
    }

    struct Draft {
        let folder: URL
        let target: URL

        func image(_ index: Int) -> URL {
            folder.appendingPathComponent(String(index))
        }

        /// Hands the content to the app, all of it at once.
        func finish(_ content: Content) throws {
            try JSONEncoder().encode(content).write(to: folder.appendingPathComponent("share.json"))
            try FileManager.default.moveItem(at: folder, to: target)
        }

        /// Nothing stays behind. What the app missed of this, it deletes later.
        func discard() {
            try? FileManager.default.removeItem(at: folder)
        }
    }
}
