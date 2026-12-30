import ActivityKit
import Shared
import UIKit

/// Shows a running call on the lock screen and in the Dynamic Island (`CresoEditCall` draws it). Without the
/// permission of the user, the call goes on without it. Used on the main thread.
@available(iOS 16.2, *)
final class CallActivity: CallDisplay {
    /// The system cannot take the display away when it ends the app. It says that the call was interrupted when the
    /// app did not renew it for this long.
    private static let trusted: TimeInterval = 5 * 60
    private static let renewed: TimeInterval = 3 * 60
    /// Saying goodbye to the computer takes at most two seconds (`CallLink`). Without the sound of the call, the
    /// system would suspend the app before that.
    private static let goodbye: TimeInterval = 3

    private var activity: Activity<CallAttributes>?
    private var onHangUp: (() -> Void)?
    /// The system takes updates in any order, so each one waits for the one before.
    private var updates: Task<Void, Never>?
    private var renewal: Timer?

    /// Removes what an app that was ended left behind. Call it before the first call.
    func removeOld() {
        let old = Activity<CallAttributes>.activities
        if !old.isEmpty { Task { await Self.end(old) } }
    }

    func start(onHangUp: @escaping () -> Void) {
        self.onHangUp = onHangUp
    }

    func show(status: CallStatus, since: Date?) {
        guard let phase = Self.phase(of: status) else { return }
        show(CallAttributes.ContentState(phase: phase, label: status.label, since: since))
    }

    private func show(_ state: CallAttributes.ContentState) {
        renewal?.invalidate()
        let content = ActivityContent(state: state, staleDate: Date(timeIntervalSinceNow: Self.trusted))
        if let activity {
            updates = Task { [updates] in
                await updates?.value
                await activity.update(content)
            }
        } else if ActivityAuthorizationInfo().areActivitiesEnabled {
            // Refused while the app is not on the screen. The next state tries again.
            activity = try? Activity.request(attributes: CallAttributes(), content: content)
        }
        guard activity != nil else { return }
        renewal = .scheduledTimer(withTimeInterval: Self.renewed, repeats: false) { [weak self] _ in self?.show(state) }
    }

    func end() {
        onHangUp = nil
        renewal?.invalidate()
        renewal = nil
        guard let activity else { return }
        self.activity = nil
        let application = UIApplication.shared
        var time = UIBackgroundTaskIdentifier.invalid
        let release = {
            application.endBackgroundTask(time)
            time = .invalid
        }
        time = application.beginBackgroundTask(expirationHandler: release)
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.goodbye, execute: release)
        updates = Task { [updates] in
            await updates?.value
            await Self.end([activity])
        }
    }

    /// The button of the display. It may belong to a call that ended with an earlier run of the app.
    @MainActor
    func hangUp() async {
        onHangUp?()
        await updates?.value
        await Self.end(Activity<CallAttributes>.activities)
    }

    /// The user closes the app. It is gone when this returns, so this waits for the system.
    func endNow() {
        let done = DispatchSemaphore(value: 0)
        Task.detached {
            await Self.end(Activity<CallAttributes>.activities)
            done.signal()
        }
        _ = done.wait(timeout: .now() + 2)
    }

    private static func end(_ activities: [Activity<CallAttributes>]) async {
        for activity in activities { await activity.end(nil, dismissalPolicy: .immediate) }
    }

    private static func phase(of status: CallStatus) -> CallAttributes.Phase? {
        switch status {
        case .connecting: .connecting
        case .reconnecting: .reconnecting
        case .listening: .listening
        case .muted: .muted
        case .onhold: .paused
        case .working: .working
        case .speaking: .speaking
        default: nil
        }
    }
}
