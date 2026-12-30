import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// Tests of the share extension without its view. scripts/test-share-extension.sh runs them on the Mac.
/// `SharedInboxTest.kt` checks how the app reads what is written here.
@main
enum ShareTests {
    static var failures = 0

    static func expect<T: Equatable>(_ found: T, _ wanted: T, _ what: String) {
        guard found != wanted else { return }
        failures += 1
        print("FAILED: \(what): expected \(wanted), found \(found)")
    }

    static func main() async throws {
        try await run()
        if failures > 0 { exit(1) }
        print("The share extension passes its tests.")
    }

    static func run() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        defer { try? FileManager.default.removeItem(at: root) }
        try await textAndLinks(ShareFolder(root: root.appendingPathComponent("texts")))
        try await images(ShareFolder(root: root.appendingPathComponent("images")), files: root)
        try handover(ShareFolder(root: root.appendingPathComponent("handover")))
    }

    static func item(_ providers: [NSItemProvider], words: String? = nil) -> NSExtensionItem {
        let item = NSExtensionItem()
        item.attachments = providers
        item.attributedContentText = words.map { NSAttributedString(string: $0) }
        return item
    }

    static func text(_ text: String) -> NSItemProvider { NSItemProvider(object: text as NSString) }

    static func link(_ address: String) -> NSItemProvider {
        guard let url = NSURL(string: address) else { fatalError("no address: \(address)") }
        return NSItemProvider(object: url)
    }

    static func data(_ data: Data, _ type: UTType) -> NSItemProvider {
        NSItemProvider(item: data as NSData, typeIdentifier: type.identifier)
    }

    static func textAndLinks(_ folder: ShareFolder) async throws {
        let page = "https://example.com/a?b=c"
        let cases: [(String, NSExtensionItem, String)] = [
            ("a text", item([text(" Grüße 👋\n")]), "Grüße 👋"),
            ("a link", item([link(page)]), page),
            ("a link with words", item([text("Look"), link(page)]), "Look\n\(page)"),
            ("words outside of the attachments", item([link(page)], words: "Look"), "Look\n\(page)"),
            ("words that are there twice", item([text("Look")], words: "Look"), "Look"),
            ("a link that the text has", item([text("Look: \(page)"), link(page)]), "Look: \(page)"),
            ("a text that begins with a link", item([text("\(page) is nice")]), "\(page) is nice"),
            ("bytes", item([data(Data("Look".utf8), .utf8PlainText)]), "Look"),
            ("an old item", item([NSItemProvider(item: "Look: a" as NSString, typeIdentifier: UTType.plainText.identifier)]), "Look: a"),
            ("a file of this phone", item([link("file:///etc/hosts")]), ""),
            ("something else", item([data(Data([1, 2, 3]), .mpeg4Movie)]), ""),
        ]
        for (what, item, wanted) in cases {
            let found = await SharedItems.read([item], into: try folder.begin())
            expect(found.content, .init(text: wanted, images: 0), what)
            expect(found.isEmpty, wanted.isEmpty, "\(what) is empty")
        }
        let long = Data(String(repeating: "ä", count: SharedItems.maxTextBytes).utf8)
        let cut = await SharedItems.read([item([data(long, .utf8PlainText)])], into: try folder.begin())
        expect((100_001...SharedItems.maxTextBytes).contains(cut.content.text.utf16.count), true, "a long text stays too long")
    }

    static func png() -> Data {
        let context = CGContext(
            data: nil, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        )
        let data = NSMutableData()
        guard let image = context?.makeImage(),
              let target = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil)
        else { fatalError("no image") }
        CGImageDestinationAddImage(target, image, nil)
        CGImageDestinationFinalize(target)
        return data as Data
    }

    static func images(_ folder: ShareFolder, files: URL) async throws {
        let png = png()
        let file = files.appendingPathComponent("photo.png")
        try png.write(to: file)
        guard let fromFile = NSItemProvider(contentsOf: file) else { fatalError("no provider") }
        let modern = NSItemProvider()
        modern.registerDataRepresentation(forTypeIdentifier: UTType.png.identifier, visibility: .all) { done in
            done(png, nil)
            return nil
        }
        // An address of a file, as apps give it that do not know the newer ways.
        let old = NSItemProvider(item: file as NSURL, typeIdentifier: UTType.image.identifier)

        let packed = NSItemProvider(item: png as NSData, typeIdentifier: UTType.png.identifier)

        let draft = try folder.begin()
        let found = await SharedItems.read([item([fromFile, modern, old, packed, text("Look")])], into: draft)
        expect(found.content, .init(text: "Look", images: 4), "four images and a text")
        expect(found.readable, 4, "readable images")
        for index in 0..<4 { expect(try? Data(contentsOf: draft.image(index)), png, "image \(index)") }

        let large = files.appendingPathComponent("large.png")
        FileManager.default.createFile(atPath: large.path, contents: nil)
        let handle = try FileHandle(forWritingTo: large)
        try handle.truncate(atOffset: UInt64(SharedItems.maxImageBytes + 1))
        try handle.close()
        guard let tooLarge = NSItemProvider(contentsOf: large) else { fatalError("no provider") }
        let broken = NSItemProvider()
        broken.registerDataRepresentation(forTypeIdentifier: UTType.png.identifier, visibility: .all) { done in
            done(nil, CocoaError(.fileReadUnknown))
            return nil
        }
        let wrong = data(Data("no image".utf8), .png)
        let bad = await SharedItems.read([item([tooLarge, broken, wrong])], into: try folder.begin())
        expect(bad.content, .init(text: "", images: 3), "unreadable images are counted")
        expect(bad.isEmpty, true, "unreadable images alone are nothing")

        let many = await SharedItems.read([item((0..<30).map { _ in data(png, .png) })], into: try folder.begin())
        expect(many.content.images, SharedItems.maxImages, "many images")
    }

    static func handover(_ folder: ShareFolder) throws {
        func names(_ state: String) -> [String] {
            ((try? FileManager.default.contentsOfDirectory(atPath: folder.root.appendingPathComponent(state).path)) ?? []).sorted()
        }
        let first = try folder.begin(now: Date(timeIntervalSince1970: 1_800_000_000))
        try Data([1]).write(to: first.image(0))
        expect(names("Waiting"), [], "the app sees nothing unfinished")
        try first.finish(.init(text: "Look", images: 1))
        let second = try folder.begin(now: Date(timeIntervalSince1970: 1_800_000_001))
        try second.finish(.init(text: "", images: 0))
        let cancelled = try folder.begin()
        cancelled.discard()
        expect(names("Writing"), [], "nothing stays behind")
        expect(names("Waiting"), [first, second].map { $0.target.lastPathComponent }, "the order")
        expect(first.target.lastPathComponent.hasPrefix("1800000000000-"), true, "the name starts with the time")
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: first.target.appendingPathComponent("share.json")))
        expect(json as? NSDictionary, ["text": "Look", "images": 1], "share.json")
        expect(try? Data(contentsOf: first.target.appendingPathComponent("0")), Data([1]), "the image")
        expect(try folder.root.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true, "not in backups")
    }
}
