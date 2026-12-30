import AppIntents

/// The button of the display. The system runs it in the app, without opening it.
@available(iOS 17.0, *)
struct HangUpIntent: LiveActivityIntent {
    static let title: LocalizedStringResource = "Hang Up"
    static let isDiscoverable = false

    /// Set by the app when it starts. In the widget extension, which only draws the button, it stays empty.
    static var hangUp: @MainActor () async -> Void = {}

    @MainActor
    func perform() async throws -> some IntentResult {
        await Self.hangUp()
        return .result()
    }
}
