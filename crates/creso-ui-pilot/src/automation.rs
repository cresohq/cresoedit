//! Agent services required by the Pilot and Routines runners.

use std::collections::BTreeMap;
use std::path::Path;

use creso_agents::ProviderId;
pub use creso_chats_client::protocol::{Env, TurnEnd, UnattendedChat};
use creso_chats_client::words::ChatError;
use creso_kit::{App, Global};
use creso_pilot::{FailureKind, classify_failure};

/// Hears whether something could be done, never inside the call that asked for it.
pub type Done<T> = Box<dyn FnOnce(Result<T, ChatError>, &mut App)>;
pub type TurnCallback = Box<dyn FnOnce(TurnEnd, &mut App)>;

/// Whether the project is ready for an unattended run.
#[derive(Debug)]
pub enum Readiness {
    Ready,
    /// The chat store or agent CLI check is still loading.
    Loading,
    /// The project is neither open in a window nor pinned for the Remote Companion.
    Closed,
}

/// The next prompt of an unattended chat.
#[derive(Debug, Clone)]
pub struct NextPrompt {
    pub chat_id: String,
    pub provider: ProviderId,
    pub profile_id: Option<String>,
    pub model: Option<String>,
    pub initial_config: Option<BTreeMap<String, String>>,
    pub prompt: String,
    pub env: Env,
}

/// Application services used by unattended runs and their chat navigation.
pub trait AutomationHost: Sync {
    fn for_each_project(&self, cx: &App, visit: &mut dyn FnMut(&Path));
    fn readiness(&self, project: &Path, cx: &App) -> Readiness;
    fn ensure_cli_detection(&self, cx: &mut App);
    fn wait_for_cli_detection(&self, cx: &mut App) -> Option<async_channel::Receiver<()>>;
    fn is_installed(&self, provider: ProviderId, cx: &App) -> bool;
    fn preferred_config(
        &self,
        project: &Path,
        provider: ProviderId,
        cx: &App,
    ) -> BTreeMap<String, String>;
    /// Starts an unattended chat. `started` gets its chat id, or why the chat cannot be created
    /// or its provider cannot start.
    fn start_chat(&self, chat: UnattendedChat, started: Done<String>, cx: &mut App);
    /// Sends the next prompt to an existing unattended chat. `sent` hears when the chat is not
    /// there or cannot accept the prompt.
    fn continue_chat(&self, project: &Path, next: NextPrompt, sent: Done<()>, cx: &mut App);
    /// Whether the agent of a chat works, also when it went on while the editor was closed.
    fn is_working_chat(&self, project: &Path, chat_id: &str, cx: &App) -> bool;
    fn is_open_chat(&self, project: &Path, chat_id: &str, cx: &App) -> bool;
    /// `true` when `chat_id` is open and has no messages yet (for example, startup failed before
    /// its opening prompt was dispatched).
    fn chat_is_empty(&self, project: &Path, chat_id: &str, cx: &App) -> bool;
    /// Provider currently bound to `chat_id` when the chat is open.
    fn chat_provider(&self, project: &Path, chat_id: &str, cx: &App) -> Option<ProviderId>;
    fn is_archived_chat(&self, project: &Path, chat_id: &str, cx: &App) -> bool;
    fn newest_chat(&self, project: &Path, cwd: &Path, title: &str, cx: &App) -> Option<String>;
    fn restore_chat(&self, project: &Path, chat_id: &str, done: Done<String>, cx: &mut App);
    /// Calls `callback` once when the turn of `project`'s chat `chat_id` ends.
    fn watch_turn(&self, project: &Path, chat_id: String, callback: TurnCallback, cx: &mut App);
    /// Drops the turn callback of `project`'s chat `chat_id`.
    fn unwatch_turn(&self, project: &Path, chat_id: &str, cx: &mut App);
    fn stop_chat(&self, project: &Path, chat_id: &str, cx: &mut App);
}

#[cfg(test)]
pub(crate) mod fake;

struct Host(&'static dyn AutomationHost);

impl Global for Host {}

/// Installs the application services before the runners are opened.
pub fn install(host: &'static dyn AutomationHost, cx: &mut App) {
    cx.set_global(Host(host));
}

pub(crate) fn host(cx: &App) -> Option<&'static dyn AutomationHost> {
    cx.try_global::<Host>().map(|host| host.0)
}

/// Why [`AutomationHost::start_chat`] failed with `err`.
pub(crate) fn start_failure(err: &ChatError) -> FailureKind {
    if err.is_provider_unavailable() {
        FailureKind::Unavailable
    } else {
        classify_failure(&err.to_string())
    }
}

/// Whether `err` from [`AutomationHost::continue_chat`] means the picked provider or its CLI
/// could not run (rather than the existing chat being gone or unusable).
pub(crate) const fn is_provider_error(err: &ChatError) -> bool {
    matches!(
        err,
        ChatError::AutomationProviderDisabled(_)
            | ChatError::AutomationCliMissing(_)
            | ChatError::ProviderDisabled(_)
            | ChatError::CliNotFound(_)
            | ChatError::CliNotInstalled(_)
            | ChatError::ProviderUnavailable(_)
            | ChatError::StartFailed { .. }
            | ChatError::ReconnectFailed { .. }
            | ChatError::AccountReconnectFailed { .. }
            | ChatError::AccountGone
            | ChatError::ServerLacksApi { .. }
    )
}
