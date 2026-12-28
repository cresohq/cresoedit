//! Agent services required by the Pilot and Routines runners.

use std::collections::BTreeMap;
use std::path::Path;

use creso_agents::{LocalSessionId, ProviderId};
use creso_kit::{App, Global};
use creso_pilot::{FailureKind, classify_failure};
use creso_ui_agents::agent_registry::is_provider_unavailable;

pub use creso_ui_agents::agent_registry::{TurnEnd, UnattendedChat};

pub type RestoreCallback = Box<dyn FnOnce(Result<String, String>, &mut App)>;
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
    /// Starts an unattended chat and returns its chat ID.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat cannot be created or its provider cannot start.
    fn start_chat(&self, chat: UnattendedChat<'_>, cx: &mut App) -> Result<String, String>;
    /// Sends the next prompt to an existing unattended chat.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unavailable or cannot accept the prompt.
    fn continue_chat(
        &self,
        project: &Path,
        chat_id: &str,
        provider: ProviderId,
        prompt: &str,
        env: Vec<(String, String)>,
        cx: &mut App,
    ) -> Result<(), String>;
    fn active_chat(&self, project: &Path, chat_id: &str, cx: &App) -> Option<LocalSessionId>;
    fn is_archived_chat(&self, project: &Path, chat_id: &str, cx: &App) -> bool;
    fn newest_chat(&self, project: &Path, cwd: &Path, title: &str, cx: &App) -> Option<String>;
    fn restore_chat(&self, project: &Path, chat_id: &str, done: RestoreCallback, cx: &mut App);
    /// Calls `callback` once when the turn of `project`'s chat `chat_id` ends.
    fn watch_turn(&self, project: &Path, chat_id: String, callback: TurnCallback, cx: &mut App);
    /// Drops the turn callback of `project`'s chat `chat_id`.
    fn unwatch_turn(&self, project: &Path, chat_id: &str, cx: &mut App);
    fn stop_chat(&self, project: &Path, chat_id: &str, cx: &mut App);
}

struct Host(&'static dyn AutomationHost);

impl Global for Host {}

/// Installs the application services before the runners are opened.
pub fn install(host: &'static dyn AutomationHost, cx: &mut App) {
    cx.set_global(Host(host));
}

pub(crate) fn host(cx: &App) -> Option<&'static dyn AutomationHost> {
    cx.try_global::<Host>().map(|host| host.0)
}

pub(crate) fn required(cx: &App) -> Result<&'static dyn AutomationHost, String> {
    host(cx).ok_or_else(|| String::from(tr!("pilot.automation.agent_registry_unavailable")))
}

/// Why [`AutomationHost::start_chat`] failed for `provider` with `err`. Its own errors are in the
/// interface language, the agent CLI's are not.
pub(crate) fn start_failure(provider: ProviderId, err: &str) -> FailureKind {
    if is_provider_unavailable(provider, err) {
        FailureKind::Unavailable
    } else {
        classify_failure(err)
    }
}
