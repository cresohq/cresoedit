import ActivityKit
import SwiftUI
import WidgetKit

@main
struct CallWidgets: WidgetBundle {
    var body: some Widget {
        CallWidget()
    }
}

/// A Live call on the lock screen and in the Dynamic Island.
struct CallWidget: Widget {
    /// Tapping anything but the button opens the call.
    private static let callURL = (Bundle.main.object(forInfoDictionaryKey: "CresoAppScheme") as? String)
        .flatMap { URL(string: "\($0)://call") }

    var body: some WidgetConfiguration {
        ActivityConfiguration(for: CallAttributes.self) { context in
            LockScreenCall(look: CallLook(context)).widgetURL(Self.callURL)
        } dynamicIsland: { context in
            let look = CallLook(context)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    StateIcon(look: look).font(.title2).padding(.leading, 6)
                }
                DynamicIslandExpandedRegion(.center) {
                    CallText(look: look)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    Duration(look: look).font(.title3).frame(maxWidth: 72, alignment: .trailing).padding(.trailing, 6)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    HangUpButton(isWide: true)
                }
            } compactLeading: {
                StateIcon(look: look)
            } compactTrailing: {
                Duration(look: look).font(.caption).frame(maxWidth: 44, alignment: .trailing)
            } minimal: {
                StateIcon(look: look)
            }
            .widgetURL(Self.callURL)
            .keylineTint(look.color)
        }
    }
}

private struct LockScreenCall: View {
    let look: CallLook

    var body: some View {
        HStack(spacing: 12) {
            StateIcon(look: look).font(.title2).frame(width: 32)
            VStack(alignment: .leading, spacing: 2) {
                CallText(look: look)
                Duration(look: look, alignment: .leading).font(.subheadline).foregroundStyle(.secondary)
            }
            Spacer(minLength: 8)
            HangUpButton(isWide: false)
        }
        .padding(16)
    }
}

private struct CallText: View {
    let look: CallLook

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("CresoEdit Live").font(.headline).lineLimit(1)
            Text(look.label).font(.subheadline).lineLimit(2).minimumScaleFactor(0.8)
        }
    }
}

private struct StateIcon: View {
    let look: CallLook

    var body: some View {
        Image(systemName: look.icon).foregroundStyle(look.color).accessibilityLabel("CresoEdit Live, \(look.label)")
    }
}

/// How long the call has lasted. The system counts, so the app does not have to.
private struct Duration: View {
    let look: CallLook
    var alignment = TextAlignment.trailing

    var body: some View {
        if let since = look.since {
            Text(since, style: .timer).monospacedDigit().multilineTextAlignment(alignment).lineLimit(1).minimumScaleFactor(0.6)
        }
    }
}

private struct HangUpButton: View {
    let isWide: Bool

    var body: some View {
        // Before iOS 17, a button here can only open the app. A tap does that anyway.
        if #available(iOS 17.0, *) {
            Button(intent: HangUpIntent()) {
                Label("Hang Up", systemImage: "phone.down.fill").font(.subheadline.weight(.semibold))
                    .frame(maxWidth: isWide ? .infinity : nil)
            }
            .buttonStyle(.borderedProminent)
            .tint(.red)
        }
    }
}

/// How a state looks, with the colors of the call in the app.
private struct CallLook {
    let label: String
    let icon: String
    let color: Color
    let since: Date?

    init(_ context: ActivityViewContext<CallAttributes>) {
        let state = context.state
        if context.isStale {
            // The app stopped renewing this: the system ended or suspended it.
            (label, icon, color, since) = ("Interrupted. Tap to open.", "exclamationmark.triangle.fill", .orange, nil)
            return
        }
        label = state.label
        since = state.since
        (icon, color) = switch state.phase {
        case .connecting: ("ellipsis", .gray)
        case .reconnecting: ("wifi.exclamationmark", .orange)
        case .listening: ("mic.fill", .green)
        case .muted: ("mic.slash.fill", .gray)
        case .paused: ("pause.fill", .orange)
        case .working: ("gearshape.fill", .blue)
        case .speaking: ("waveform", .blue)
        }
    }
}
