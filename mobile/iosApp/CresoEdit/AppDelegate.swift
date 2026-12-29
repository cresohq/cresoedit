import Shared
import UIKit

/// Holds the app's state, so it outlives the window. Everything else is shared code.
@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    lazy var app = PhoneApp()
}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    private var app: PhoneApp? { (UIApplication.shared.delegate as? AppDelegate)?.app }

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene, let app else { return }
        let window = UIWindow(windowScene: scene)
        window.backgroundColor = UIColor(named: "LaunchBackground")
        window.rootViewController = RootViewController(app: app)
        window.makeKeyAndVisible()
        self.window = window
    }

    func sceneWillEnterForeground(_ scene: UIScene) {
        app?.visibilityChanged(visible: true)
    }

    /// Also after the start. The share extension may have left something for the app.
    func sceneDidBecomeActive(_ scene: UIScene) {
        app?.receiveShares()
    }

    /// The share extension opens the app like this, also when the app is already on the screen.
    func scene(_ scene: UIScene, openURLContexts URLContexts: Set<UIOpenURLContext>) {
        app?.receiveShares()
    }

    func sceneDidEnterBackground(_ scene: UIScene) {
        app?.visibilityChanged(visible: false)
    }
}

/// Shows the shared screens, with a status bar that fits the theme of the app instead of the phone's.
final class RootViewController: UIViewController {
    private let app: PhoneApp
    private var isDark = false

    init(app: PhoneApp) {
        self.app = app
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        nil
    }

    override var preferredStatusBarStyle: UIStatusBarStyle { isDark ? .lightContent : .darkContent }

    override func viewDidLoad() {
        super.viewDidLoad()
        let content = app.viewController { [weak self] dark in
            self?.isDark = dark.boolValue
            self?.setNeedsStatusBarAppearanceUpdate()
        }
        addChild(content)
        content.view.frame = view.bounds
        content.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(content.view)
        content.didMove(toParent: self)
    }
}
