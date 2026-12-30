import ActivityKit
import Foundation

/// What the app tells the display of a Live call on the lock screen and in the Dynamic Island. Anybody can read it
/// there, so it never says what the call is about.
struct CallAttributes: ActivityAttributes {
    struct ContentState: Codable, Hashable {
        var phase: Phase
        /// The state in words, those of the app.
        var label: String
        /// When the computer took the call. The system counts the time from it.
        var since: Date?
    }

    enum Phase: String, Codable {
        case connecting, reconnecting, listening, muted, paused, working, speaking
    }
}
