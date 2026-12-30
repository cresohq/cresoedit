import Shared
import UIKit
import UserNotifications

/// Holds the app's state, so it outlives the window. Everything else is shared code.
@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    lazy var app = PhoneApp(callDisplay: callDisplay)
    private var callDisplay: CallDisplay?

    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        if #available(iOS 16.2, *) {
            let display = CallActivity()
            display.removeOld()
            if #available(iOS 17.0, *) { HangUpIntent.hangUp = display.hangUp }
            callDisplay = display
        }
        // Before the start ends: the tap on a notification may be what starts the app.
        UNUserNotificationCenter.current().delegate = self
        return true
    }

    /// The user closed the app while a call kept it running.
    func applicationWillTerminate(_ application: UIApplication) {
        if #available(iOS 16.2, *) { (callDisplay as? CallActivity)?.endNow() }
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data) {
        app.registered(address: token)
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        app.registered(address: nil)
    }
}

extension AppDelegate: UNUserNotificationCenterDelegate {
    func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler done: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        done(app.shouldShow(notification: notification) ? [.banner, .list, .sound] : [])
    }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse, withCompletionHandler done: @escaping () -> Void
    ) {
        app.tapped(notification: response.notification)
        done()
    }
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

    /// The share extension and the display of a call open the app like this, also when the app is already on the screen.
    func scene(_ scene: UIScene, openURLContexts URLContexts: Set<UIOpenURLContext>) {
        app?.receiveShares()
        if URLContexts.contains(where: { $0.url.host == "call" }) { app?.returnToCall() }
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

    /// Enter on a real keyboard, while the message field takes it. With Shift it is another key.
    override var keyCommands: [UIKeyCommand]? {
        guard app.takesEnter else { return super.keyCommands }
        let enter = UIKeyCommand(input: "\r", modifierFlags: [], action: #selector(pressEnter))
        enter.wantsPriorityOverSystemBehavior = true
        return [enter]
    }

    @objc private func pressEnter() {
        app.pressEnter()
    }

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
