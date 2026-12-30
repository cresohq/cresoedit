import UIKit

/// CresoEdit in the share sheet of other apps. It only keeps the content for the app and opens it:
/// the computer and the chat are chosen there. It has no access tokens and connects to nothing.
final class ShareViewController: UIViewController {
    private let titleLabel = UILabel()
    private let detailLabel = UILabel()
    private let spinner = UIActivityIndicatorView(style: .medium)
    private let button = UIButton(type: .system)
    private var work: Task<Void, Never>?
    private var draft: ShareFolder.Draft?

    override func viewDidLoad() {
        super.viewDidLoad()
        buildView()
        // Swiping the sheet away would end this halfway without a word; Cancel is there for that.
        isModalInPresentation = true
        spinner.startAnimating()
        titleLabel.text = "Sharing to CresoEdit…"
        button.setTitle("Cancel", for: .normal)
        work = Task { [weak self] in await self?.share() }
    }

    private func share() async {
        let items = (extensionContext?.inputItems ?? []).compactMap { $0 as? NSExtensionItem }
        guard let folder = ShareFolder(appGroup: Self.info("CresoAppGroup")), let draft = try? folder.begin() else {
            show("Not shared", Self.notSaved)
            return
        }
        self.draft = draft
        let found = await SharedItems.read(items, into: draft)
        if Task.isCancelled { return }
        if found.isEmpty {
            draft.discard()
            show("Not shared", found.content.images > 0 ? Self.unreadable : Self.nothing)
            return
        }
        do {
            try draft.finish(found.content)
        } catch {
            draft.discard()
            show("Not shared", Self.notSaved)
            return
        }
        // The app has it now, so there is nothing left to cancel.
        button.isEnabled = false
        isModalInPresentation = false
        if await openApp() {
            close()
        } else {
            show("Waiting in CresoEdit", "Open CresoEdit to choose the chat.")
        }
    }

    /// iOS has no promise that this works from a share sheet, so the answer counts.
    private func openApp() async -> Bool {
        guard let url = URL(string: "\(Self.info("CresoAppScheme"))://shared") else { return false }
        var responder: UIResponder? = self
        while let current = responder {
            if let application = current as? UIApplication { return await application.open(url, options: [:]) }
            responder = current.next
        }
        return false
    }

    private func show(_ title: String, _ detail: String) {
        spinner.stopAnimating()
        titleLabel.text = title
        detailLabel.text = detail
        button.setTitle("Done", for: .normal)
        button.isEnabled = true
        isModalInPresentation = false
        work = nil
        UIAccessibility.post(notification: .screenChanged, argument: titleLabel)
    }

    @objc private func buttonTapped() {
        if work == nil {
            close()
        } else {
            // Here, because an image that is still loading would hold up the end of the work.
            work?.cancel()
            draft?.discard()
            extensionContext?.cancelRequest(withError: CocoaError(.userCancelled))
        }
    }

    private func close() {
        extensionContext?.completeRequest(returningItems: nil)
    }

    private func buildView() {
        view.backgroundColor = .systemBackground
        for (label, style, color) in [(titleLabel, UIFont.TextStyle.headline, UIColor.label), (detailLabel, .body, .secondaryLabel)] {
            label.font = .preferredFont(forTextStyle: style)
            label.adjustsFontForContentSizeCategory = true
            label.textColor = color
            label.textAlignment = .center
            label.numberOfLines = 0
        }
        button.titleLabel?.font = .preferredFont(forTextStyle: .headline)
        button.titleLabel?.adjustsFontForContentSizeCategory = true
        button.addTarget(self, action: #selector(buttonTapped), for: .touchUpInside)
        let stack = UIStackView(arrangedSubviews: [spinner, titleLabel, detailLabel, button])
        stack.axis = .vertical
        stack.spacing = 12
        stack.setCustomSpacing(24, after: detailLabel)
        stack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerYAnchor.constraint(equalTo: view.safeAreaLayoutGuide.centerYAnchor),
            stack.leadingAnchor.constraint(equalTo: view.layoutMarginsGuide.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: view.layoutMarginsGuide.trailingAnchor),
            button.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
        ])
    }

    private static func info(_ key: String) -> String {
        Bundle.main.object(forInfoDictionaryKey: key) as? String ?? ""
    }

    // The first two are the words of the app (`IncomingShares.kt`, `Images.kt`).
    private static let nothing = "CresoEdit can only take text and images from other apps."
    private static let unreadable = "An image could not be read."
    private static var notSaved: String {
        let device = UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"
        return "The content could not be kept for CresoEdit. Check whether the \(device) has free storage and try again."
    }
}
