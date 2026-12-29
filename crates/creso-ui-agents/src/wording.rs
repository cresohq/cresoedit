//! What the core of the chats says, in the language of the interface.

use creso_chats_client::store::StoreError;
use creso_chats_client::words::{ChatError, ChatText, Wording, set_wording};

/// Words errors and notices of the chats in the language of the interface.
pub fn install() {
    set_wording(Wording {
        error: error_text,
        text: notice_text,
    });
}

#[expect(clippy::too_many_lines, reason = "one arm per error")]
fn error_text(error: &ChatError) -> String {
    match error {
        ChatError::Message(message) => message.clone(),
        ChatError::RegistryUnavailable => {
            String::from(tr!("agents.shared.agent_registry_unavailable"))
        }
        ChatError::ManagerUnavailable => String::from(tr!("agents.manager.not_running")),
        ChatError::ManagerLost => String::from(tr!("agents.manager.lost")),
        ChatError::ComputerNotReachable => String::from(tr!("computers.errors.not_reachable")),
        ChatError::ComputerLost => String::from(tr!("computers.errors.lost")),
        ChatError::NotAvailable => String::from(tr!("computers.errors.not_available")),
        ChatError::TooLarge => String::from(tr!("computers.errors.too_large")),
        ChatError::ApprovalsOff => String::from(tr!("computers.errors.approvals_off")),
        ChatError::NeedsEditor => String::from(tr!("computers.errors.needs_editor")),
        ChatError::OnlyThere => String::from(tr!("computers.errors.only_there")),
        ChatError::PathNotText => String::from(tr!("agents.manager.path_not_text")),
        ChatError::ProfilesUnavailable => {
            String::from(tr!("agents.shared.agent_profiles_unavailable"))
        }
        ChatError::CliServiceUnavailable => {
            String::from(tr!("agents.cli_cache.cli_service_unavailable"))
        }
        ChatError::NotSaved(reason) => {
            tr!(
                "agents.saved.message_not_saved",
                reason = store_error(reason)
            )
        }
        ChatError::ProjectNotFound => String::from(tr!("agents.remote_ops.workspace_not_found")),
        ChatError::ProjectMoving => {
            String::from(tr!("agents.shared.project_folder_is_being_renamed"))
        }
        ChatError::ProjectBusy => String::from(tr!("app.project_rename.project_is_busy")),
        ChatError::ChatNotOpen => String::from(tr!("agents.shared.this_chat_is_no_longer_open")),
        ChatError::ChatGone => String::from(tr!("agents.provider_switch.chat_is_no_longer_open")),
        ChatError::ChatClosed => String::from(tr!("agents.archive.the_chat_was_closed")),
        ChatError::ProviderDisabled(provider) => tr!(
            "agents.shared.is_disabled_enable_it_in_settings",
            provider = provider.display_name()
        ),
        ChatError::CliNotFound(provider) => tr!(
            "agents.shared.cli_is_not_installed_yet_install",
            provider = provider.display_name()
        ),
        ChatError::CliNotInstalled(provider) => tr!(
            "agents.shared.cli_is_not_installed_yet",
            provider = provider.display_name()
        ),
        ChatError::AutomationProviderDisabled(provider) => tr!(
            "agents.unattended.is_disabled_in_settings_providers",
            provider = provider.display_name()
        ),
        ChatError::AutomationCliMissing(provider) => tr!(
            "agents.unattended.cli_is_not_installed",
            provider = provider.display_name()
        ),
        ChatError::ProviderUnavailable(provider) => tr!(
            "agents.provider_switch.is_unavailable",
            provider = provider.display_name()
        ),
        ChatError::StartFailed { provider, reason } => tr!(
            "agents.shared.failed_to_start",
            provider = provider.display_name(),
            err = reason
        ),
        ChatError::ReconnectFailed { provider, reason } => tr!(
            "agents.reconnect.failed_to_reconnect",
            provider = provider.display_name(),
            err = reason
        ),
        ChatError::AccountReconnectFailed { profile, reason } => tr!(
            "agents.general.failed_to_reconnect_under",
            profile,
            err = reason
        ),
        ChatError::SwitchFailed(reason) => tr!(
            "agents.account_switch.failed_to_switch_account",
            err = error_text(reason)
        ),
        ChatError::NoAccounts(provider) => tr!(
            "agents.account_switch.has_no_accounts_to_switch_between",
            provider = provider.display_name()
        ),
        ChatError::AccountNotFound(id) => tr!(
            "agents.account_switch.account_profile_was_not_found",
            profile_id = id
        ),
        ChatError::AccountOfOtherProvider { profile, provider } => tr!(
            "agents.account_switch.account_does_not_belong_to",
            profile,
            provider = provider.display_name()
        ),
        ChatError::TurnRunning => {
            String::from(tr!("agents.shared.wait_until_the_current_turn_finishes"))
        }
        ChatError::TurnRunningProvider => {
            String::from(tr!("agents.shared.finish_the_current_turn_before"))
        }
        ChatError::NoApiKey => String::from(tr!("agents.account_switch.no_api_key_is_stored_set")),
        ChatError::ApiKeyUnreadable => {
            String::from(tr!("agents.account_switch.the_stored_api_key_could_not"))
        }
        ChatError::ArchivedChatNotFound => {
            String::from(tr!("agents.shared.archived_chat_not_found"))
        }
        ChatError::ArchivedChatGone => {
            String::from(tr!("agents.archive.archived_chat_is_no_longer_available"))
        }
        ChatError::AlreadyRestoring => {
            String::from(tr!("agents.archive.this_chat_is_already_being_restored"))
        }
        ChatError::ArchiveUnreadable(reason) => {
            tr!("agents.archive.failed_to_load_archived_chat", err = reason)
        }
        ChatError::ArchiveStartFailed(reason) => tr!(
            "agents.archive.failed_to_resume_archived_chat",
            err = reason
        ),
        ChatError::RestoreCancelled => String::from(tr!(
            "agents.archive_restore.restoring_the_archived_chat_was"
        )),
        ChatError::CliExited => String::from(tr!("agents.events.the_agent_cli_exited")),
        ChatError::ToolRefused => String::from(tr!("agents.events.the_agent_asked_to_use_a")),
        ChatError::AlreadyAnswered => {
            String::from(tr!("agents.shared.this_request_was_already_answered"))
        }
        ChatError::SetupNeedsEditor => String::from(tr!("agents.dialog.needs_the_editor")),
        ChatError::SetupOnComputer => String::from(tr!("agents.dialog.only_on_the_computer")),
        ChatError::ImagesUnsupported => {
            String::from(tr!("agents.shared.this_agent_does_not_accept_image"))
        }
        ChatError::NotConnected => {
            String::from(tr!("agents.remote_prompt.the_agent_is_not_connected_open"))
        }
        ChatError::EmptyPrompt => {
            String::from(tr!("agents.unattended.the_automatic_prompt_is_empty"))
        }
        ChatError::RunChatInactive => {
            String::from(tr!("agents.unattended.the_chat_of_the_earlier_run"))
        }
        ChatError::RunChatProvider(provider) => tr!(
            "agents.unattended.the_earlier_chat_runs",
            chat_provider = provider.display_name()
        ),
        ChatError::RunChatBusy => {
            String::from(tr!("agents.unattended.the_earlier_chat_still_works"))
        }
        ChatError::RunChatQueue => {
            String::from(tr!("agents.unattended.messages_wait_in_the_earlier_chat"))
        }
        ChatError::PromptNotSent => {
            String::from(tr!("agents.unattended.the_prompt_could_not_be_sent"))
        }
        ChatError::TargetInsideProject => {
            String::from(tr!("agents.targets.target_must_be_separate_from_the"))
        }
        ChatError::TargetInvalid => String::from(tr!("agents.targets.invalid_target_location")),
        ChatError::TargetNeedsCommit => {
            String::from(tr!("agents.targets.commit_the_project_before_using_a"))
        }
        ChatError::TargetUnavailable => String::from(tr!("agents.targets.target_not_available")),
        ChatError::AccountGone => {
            pick_an_account(tr!("agents.reconnect.the_account_profile_this_chat_used"))
        }
        ChatError::ServerLacksApi { server, provider } => pick_an_account(&tr!(
            "agents.reconnect.does_not_have_the_api_needs",
            server,
            provider = provider.display_name()
        )),
        ChatError::RestoreExited(None) => String::from(tr!(
            "agents.archive_restore.agent_exited_before_restoring_the_chat"
        )),
        ChatError::RestoreExited(Some(code)) => {
            tr!("agents.archive_restore.agent_exited_with_code_before", code)
        }
    }
}

/// Why chats could not be read or saved, as a part of a sentence.
/// Why chats could not be read or saved.
#[must_use]
pub fn store_error(error: &StoreError) -> String {
    match error {
        StoreError::InUse => String::from(tr!("agents.saved.in_use")),
        StoreError::NewerVersion => String::from(tr!("agents.saved.newer_version")),
        StoreError::DiskFull => String::from(tr!("agents.saved.disk_full")),
        StoreError::NoAccess(path) => tr!("agents.saved.no_access", path = path.display()),
        StoreError::Damaged(path) => tr!("agents.saved.damaged", path = path.display()),
        StoreError::Other(reason) => reason.clone(),
    }
}

fn pick_an_account(reason: &str) -> String {
    tr!("agents.reconnect.pick_an_account_in_the_account", reason)
}

fn notice_text(text: &ChatText) -> String {
    match text {
        ChatText::AnswerInterrupted => String::from(tr!("agents.events.answer_interrupted")),
        ChatText::StartedWithoutEditor => String::from(tr!("agents.events.started_without_editor")),
        ChatText::StoppedByUser => String::from(tr!("agents.events.stopped_by_user")),
        ChatText::ResumeFailed(provider) => tr!(
            "agents.session_switch.could_not_continue_the_earlier",
            provider = provider.display_name()
        ),
        ChatText::ProviderSwitched { from, to } => tr!(
            "agents.session_switch.switched_from_to",
            previous_provider = from.display_name(),
            provider = to.display_name()
        ),
        ChatText::AccountSwitched { from, to } => tr!(
            "agents.session_switch.switched_account_from_to",
            from = from,
            to = to
        ),
        ChatText::UnsentRewindPrompt => {
            String::from(tr!("agents.rewind.unsent_replacement_prompt"))
        }
        ChatText::Tasks => String::from(tr!("agents.events.tasks")),
        ChatText::Screenshot(number) => tr!("agents.image_paste.screenshot", next = number),
        ChatText::Image(number) => tr!("agents.remote_prompt.image", index = number),
        ChatText::Skill { name, lines } => tr_n!("agents.skills.lines", *lines, name),
        ChatText::TargetUnavailable => String::from(tr!("agents.targets.target_not_available")),
        ChatText::TargetDisconnected => String::from(tr!("agents.targets.target_disconnected")),
        ChatText::ApiKey => String::from(tr!("agents.shared.api_key")),
        ChatText::ApiKeyMissing => String::from(tr!("agents.account_menu.api_key_none_stored")),
        ChatText::Account => String::from(tr!("agents.shared.account")),
        ChatText::Installing(provider) => tr!(
            "agents.cli_cache.installing",
            provider = provider.display_name()
        ),
        ChatText::Updating(provider) => tr!(
            "agents.cli_cache.updating",
            provider = provider.display_name()
        ),
        ChatText::SigningIn(provider) => tr!(
            "agents.cli_cache.signing_into",
            provider = provider.display_name()
        ),
        ChatText::RunsOnApiKey => tr!(
            "agents.reconnect.this_chat_now_runs_on",
            mode = tr!("agents.reconnect.the_stored_api_key")
        ),
        ChatText::RunsOnSignIn => tr!(
            "agents.reconnect.this_chat_now_runs_on",
            mode = tr!("agents.reconnect.the_accounts_sign_in")
        ),
    }
}

#[cfg(test)]
mod tests;
