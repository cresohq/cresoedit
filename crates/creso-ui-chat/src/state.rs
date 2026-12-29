/// Why a dictation is cancelled. The message field keeps its text either way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SpeechCancelMode {
    /// The user discarded it: show a status message.
    #[default]
    Discard,
    /// Prompt text was already taken for send/queue; just release the microphone.
    KeepForSend,
}
