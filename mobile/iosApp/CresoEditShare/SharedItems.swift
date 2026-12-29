import Foundation
import ImageIO
import UniformTypeIdentifiers
#if canImport(UIKit)
import UIKit
#endif

/// Reads what another app shares. Images go from file to file, one after the other, and are never
/// decoded here: the system gives an extension little memory. The app scales them.
enum SharedItems {
    /// The app takes six and says when there were more; one more is enough for that.
    static let maxImages = 7
    /// As on Android.
    static let maxImageBytes = 64 * 1024 * 1024
    /// More than any text of 100,000 characters needs. The app refuses longer ones and says so.
    static let maxTextBytes = 400_001

    struct Found {
        var content = ShareFolder.Content(text: "", images: 0)
        /// How many of the images are really there.
        var readable = 0

        var isEmpty: Bool { content.text.isEmpty && readable == 0 }
    }

    /// Writes the images of `items` into `draft` and returns what there is.
    static func read(_ items: [NSExtensionItem], into draft: ShareFolder.Draft) async -> Found {
        var found = Found()
        var texts: [String] = []
        var links: [String] = []
        for provider in items.flatMap({ $0.attachments ?? [] }) {
            if Task.isCancelled { break }
            if provider.offers(.image) {
                guard found.content.images < maxImages else { continue }
                if await copyImage(provider, to: draft.image(found.content.images)) { found.readable += 1 }
                found.content.images += 1
                continue
            }
            let text = provider.offers(.text) ? await text(provider) : nil
            if let text { texts.append(text) }
            guard provider.offers(.url), !provider.offers(.fileURL), let link = await link(provider) else { continue }
            // iOS also offers a text as an address when it looks like one: "https://example.com is nice".
            if let text, !link.hasPrefix("http") || link.removingPercentEncoding == text { continue }
            links.append(link)
        }
        // Some apps put the words next to a link only here.
        if texts.isEmpty { texts = items.compactMap { $0.attributedContentText?.string } }
        texts = texts.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
        for link in links where !texts.contains(where: { $0.contains(link) }) { texts.append(link) }
        found.content.text = texts.joined(separator: "\n")
        return found
    }

    private static func copyImage(_ provider: NSItemProvider, to target: URL) async -> Bool {
        let (copied, isTooLarge) = await withCheckedContinuation { (done: CheckedContinuation<(Bool, Bool), Never>) in
            _ = provider.loadFileRepresentation(forTypeIdentifier: UTType.image.identifier) { file, _ in
                // The file is gone when this returns.
                done.resume(returning: file.map { (copy($0, to: target), size($0) > maxImageBytes) } ?? (false, false))
            }
        }
        // Nothing below may load an image that is too large.
        if copied || isTooLarge { return copied }
        // Older ways to share give the image itself or an address of its file. What came first is then no image.
        switch await item(provider, .image) {
        case let file as URL: return copy(file, to: target)
        case let data as Data: return data.count <= maxImageBytes && (try? data.write(to: target)) != nil && isImage(target)
        #if canImport(UIKit)
        case let image as UIImage: return (try? image.pngData()?.write(to: target)) != nil
        #endif
        default: return false
        }
    }

    private static func copy(_ file: URL, to target: URL) -> Bool {
        guard file.isFileURL else { return false }
        let isOpen = file.startAccessingSecurityScopedResource()
        defer { if isOpen { file.stopAccessingSecurityScopedResource() } }
        guard size(file) <= maxImageBytes else { return false }
        try? FileManager.default.removeItem(at: target)
        return (try? FileManager.default.copyItem(at: file, to: target)) != nil && isImage(target)
    }

    private static func size(_ file: URL) -> Int {
        (try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
    }

    /// Reads only the start of the file.
    private static func isImage(_ file: URL) -> Bool {
        CGImageSourceCreateWithURL(file as CFURL, nil).flatMap(CGImageSourceGetType) != nil
    }

    private static func link(_ provider: NSItemProvider) async -> String? {
        switch await item(provider, .url) {
        case let url as URL: return url.isFileURL ? nil : url.absoluteString
        case let data as Data: return URL(dataRepresentation: data, relativeTo: nil)?.absoluteString
        case let text as String: return text
        default: return nil
        }
    }

    private static func text(_ provider: NSItemProvider) async -> String? {
        // From a file, so that a long text is only read as far as it can be used.
        let type = [UTType.utf8PlainText, .plainText].first(where: provider.offers) ?? .text
        let text = await withCheckedContinuation { (done: CheckedContinuation<String?, Never>) in
            _ = provider.loadFileRepresentation(forTypeIdentifier: type.identifier) { file, _ in
                done.resume(returning: type == .text ? nil : file.flatMap(readText))
            }
        }
        if let text { return text }
        if let text = await string(provider) { return text }
        switch await item(provider, type) {
        case let text as String: return text
        case let text as NSAttributedString: return text.string
        case let data as Data: return type == .text ? nil : decode(data.prefix(maxTextBytes))
        case let file as URL: return readText(file)
        default: return nil
        }
    }

    private static func string(_ provider: NSItemProvider) async -> String? {
        guard provider.canLoadObject(ofClass: NSString.self) else { return nil }
        return await withCheckedContinuation { done in
            _ = provider.loadObject(ofClass: NSString.self) { text, _ in done.resume(returning: text as? String) }
        }
    }

    private static func readText(_ file: URL) -> String? {
        guard file.isFileURL else { return nil }
        let isOpen = file.startAccessingSecurityScopedResource()
        defer { if isOpen { file.stopAccessingSecurityScopedResource() } }
        guard let handle = try? FileHandle(forReadingFrom: file) else { return nil }
        defer { try? handle.close() }
        guard let data = try? handle.read(upToCount: maxTextBytes) else { return nil }
        // An item that an older way to share packed for the transport.
        return data.starts(with: Data("bplist00".utf8)) ? nil : decode(data)
    }

    private static func decode(_ data: Data) -> String {
        String(decoding: data, as: UTF8.self)
    }

    private static func item(_ provider: NSItemProvider, _ type: UTType) async -> NSSecureCoding? {
        await withCheckedContinuation { done in
            provider.loadItem(forTypeIdentifier: type.identifier, options: nil) { item, _ in done.resume(returning: item) }
        }
    }
}

private extension NSItemProvider {
    func offers(_ type: UTType) -> Bool { hasItemConformingToTypeIdentifier(type.identifier) }
}
