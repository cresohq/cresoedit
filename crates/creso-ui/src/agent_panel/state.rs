pub(crate) use creso_ui_agents::agent_panel::state::{
    ARCHIVE_PREVIEW_ID, AgentSessionState, CliTaskProgress,
};

/// Controls side effects of `SpeechEvent::Cancelled`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SpeechCancelMode {
    /// Restore the pre-dictation prompt and show a status message (Discard button).
    #[default]
    RestorePrompt,
    /// Prompt text was already taken for send/queue; just release the microphone.
    KeepForSend,
}
