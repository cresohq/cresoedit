use creso_agents::ProviderId;

use super::{error_text, notice_text};
use creso_chats::words::{ChatError, ChatText};
use creso_chats_client::store::StoreError;

/// Without an editor the core speaks English: the same words the editor shows in English.
#[test]
fn the_english_words_of_the_core_are_those_of_the_editor() {
    let errors = [
        ChatError::RegistryUnavailable,
        ChatError::ManagerUnavailable,
        ChatError::ManagerLost,
        ChatError::PathNotText,
        ChatError::ProfilesUnavailable,
        ChatError::CliServiceUnavailable,
        ChatError::ProjectNotFound,
        ChatError::ProjectMoving,
        ChatError::ProjectBusy,
        ChatError::ChatNotOpen,
        ChatError::ChatGone,
        ChatError::ChatClosed,
        ChatError::ProviderDisabled(ProviderId::Codex),
        ChatError::CliNotFound(ProviderId::Codex),
        ChatError::CliNotInstalled(ProviderId::Codex),
        ChatError::AutomationProviderDisabled(ProviderId::Codex),
        ChatError::AutomationCliMissing(ProviderId::Codex),
        ChatError::ProviderUnavailable(ProviderId::Codex),
        ChatError::StartFailed {
            provider: ProviderId::Codex,
            reason: String::from("reason"),
        },
        ChatError::ReconnectFailed {
            provider: ProviderId::Codex,
            reason: String::from("reason"),
        },
        ChatError::AccountReconnectFailed {
            profile: String::from("profile"),
            reason: String::from("reason"),
        },
        ChatError::SwitchFailed(Box::new(ChatError::NoApiKey)),
        ChatError::NoAccounts(ProviderId::Codex),
        ChatError::AccountNotFound(String::from("details")),
        ChatError::AccountOfOtherProvider {
            profile: String::from("profile"),
            provider: ProviderId::Codex,
        },
        ChatError::TurnRunning,
        ChatError::TurnRunningProvider,
        ChatError::NoApiKey,
        ChatError::ApiKeyUnreadable,
        ChatError::AccountGone,
        ChatError::ServerLacksApi {
            server: String::from("server"),
            provider: ProviderId::Codex,
        },
        ChatError::ArchivedChatNotFound,
        ChatError::ArchivedChatGone,
        ChatError::AlreadyRestoring,
        ChatError::ArchiveUnreadable(String::from("details")),
        ChatError::ArchiveStartFailed(String::from("details")),
        ChatError::RestoreCancelled,
        ChatError::RestoreExited(None),
        ChatError::RestoreExited(Some(3)),
        ChatError::CliExited,
        ChatError::ToolRefused,
        ChatError::AlreadyAnswered,
        ChatError::ImagesUnsupported,
        ChatError::NotConnected,
        ChatError::EmptyPrompt,
        ChatError::RunChatInactive,
        ChatError::RunChatProvider(ProviderId::Codex),
        ChatError::RunChatBusy,
        ChatError::RunChatQueue,
        ChatError::PromptNotSent,
        ChatError::TargetInsideProject,
        ChatError::TargetInvalid,
        ChatError::TargetNeedsCommit,
        ChatError::TargetUnavailable,
    ];
    for error in errors {
        assert_eq!(error.to_string(), error_text(&error), "{error:?}");
    }
    let reasons = [
        StoreError::InUse,
        StoreError::NewerVersion,
        StoreError::DiskFull,
        StoreError::NoAccess("/chats".into()),
        StoreError::Damaged("/chats/a.json".into()),
        StoreError::Other(String::from("reason")),
    ];
    for error in reasons.map(ChatError::NotSaved) {
        assert_eq!(error.to_string(), error_text(&error), "{error:?}");
    }
}

#[test]
fn the_english_notices_of_the_core_are_those_of_the_editor() {
    let texts = [
        ChatText::StoppedByUser,
        ChatText::AnswerInterrupted,
        ChatText::StartedWithoutEditor,
        ChatText::ResumeFailed(ProviderId::Codex),
        ChatText::ProviderSwitched {
            from: ProviderId::Claude,
            to: ProviderId::Codex,
        },
        ChatText::AccountSwitched {
            from: String::from("Personal"),
            to: String::from("Work"),
        },
        ChatText::RunsOnApiKey,
        ChatText::RunsOnSignIn,
        ChatText::UnsentRewindPrompt,
        ChatText::Tasks,
        ChatText::Screenshot(2),
        ChatText::Image(2),
        ChatText::Skill {
            name: "review".into(),
            lines: 1,
        },
        ChatText::Skill {
            name: "review".into(),
            lines: 2,
        },
        ChatText::TargetUnavailable,
        ChatText::TargetDisconnected,
        ChatText::ApiKey,
        ChatText::ApiKeyMissing,
        ChatText::Account,
        ChatText::Installing(ProviderId::Codex),
        ChatText::Updating(ProviderId::Codex),
        ChatText::SigningIn(ProviderId::Codex),
    ];
    for text in texts {
        assert_eq!(text.to_string(), notice_text(&text), "{text:?}");
    }
}
