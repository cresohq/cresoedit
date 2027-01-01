//! A window that shows a project of another computer.
//!
//! The chat panel is the same one. What it knows about accounts, agent CLIs, and models then comes
//! from that computer, and what needs its files or its programs says so instead of touching the
//! ones of this computer.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use creso_agents::{AgentProfilesConfig, ProviderId};
use creso_chats_client::away;
use creso_chats_client::computers::ComputerState;
use creso_core::agent_delegation::AgentDelegationSettings;
use creso_core::canonicalize_project_path;
use creso_kit::{App, Window};
use creso_ui_agents::away::{Computer, computer_of};
use creso_ui_agents::chats::{self, Place};

use crate::{AgentPanelState, Chat, ChatContext};

/// The accounts of a computer that did not tell any yet.
static NO_PROFILES: LazyLock<AgentProfilesConfig> = LazyLock::new(AgentProfilesConfig::default);

/// The path by which the chat logic knows the project at `path`.
pub(crate) fn project_key(path: &Path) -> PathBuf {
    if away::is_away(path) {
        path.to_path_buf()
    } else {
        canonicalize_project_path(path)
    }
}

impl AgentPanelState {
    /// Whether the shown project is on another computer.
    pub(crate) fn is_away(&self) -> bool {
        self.attached_cwd.as_deref().is_some_and(away::is_away)
    }

    /// The other computer the shown project is on.
    pub(crate) fn computer<'a>(&self, cx: &'a App) -> Option<&'a Computer> {
        computer_of(self.attached_cwd.as_deref()?, cx)
    }

    /// What is known about the computer the shown project is on.
    pub(crate) fn place<'a>(&self, cx: &'a App) -> Place<'a> {
        chats::at(
            self.attached_cwd
                .as_deref()
                .unwrap_or_else(|| Path::new("")),
            cx,
        )
    }

    /// The accounts and preferences the chats of the shown project use. [`Self::profiles`] are
    /// always the ones of this computer, which the settings show.
    pub(crate) fn chat_profiles<'a>(&'a self, cx: &'a App) -> &'a AgentProfilesConfig {
        if self.is_away() {
            self.place(cx).profiles().unwrap_or(&NO_PROFILES)
        } else {
            &self.profiles
        }
    }

    /// Whether messages can be planned for a later time: `here` on this computer.
    pub(crate) fn plans_messages(&self, here: bool, cx: &App) -> bool {
        if !self.is_away() {
            return here;
        }
        let about = self.computer(cx).and_then(|there| there.about.as_ref());
        about.is_some_and(|about| about.planned_messages)
    }

    /// Which agents a chat may delegate to, if it can delegate at all: `here` on this computer.
    pub(crate) fn delegation<'a>(
        &'a self,
        here: Option<&'a AgentDelegationSettings>,
        cx: &'a App,
    ) -> Option<&'a AgentDelegationSettings> {
        if !self.is_away() {
            return here;
        }
        let about = self.computer(cx)?.about.as_ref()?;
        Some(&about.delegation).filter(|settings| settings.enabled)
    }
}

impl Chat {
    /// Whether this window shows a project of another computer.
    pub fn is_away(&self, cx: &App) -> bool {
        self.agent_state(cx).is_away()
    }

    /// Whether `provider` is installed on the computer of the shown project.
    pub(crate) fn is_installed_there(&self, provider: ProviderId, cx: &App) -> bool {
        let state = self.agent_state(cx);
        if state.is_away() {
            state.place(cx).is_installed(provider)
        } else {
            self.resolve_provider_binary(provider, cx).is_some()
        }
    }

    /// Says that accounts and agent CLIs are set up on the other computer, if the project is on
    /// one. Returns whether it is.
    pub(crate) fn says_set_up_there(&mut self, cx: &mut ChatContext<'_>) -> bool {
        self.says_if_away(|name| tr!("computers.window.set_there", name), cx)
    }

    /// Says that the file at `path` is on the other computer, if the project is on one. Returns
    /// whether it is.
    pub(crate) fn says_file_is_there(&mut self, path: &Path, cx: &mut ChatContext<'_>) -> bool {
        let path = path.display();
        self.says_if_away(|name| tr!("computers.window.file_there", path, name), cx)
    }

    fn says_if_away(
        &mut self,
        message: impl FnOnce(&str) -> String,
        cx: &mut ChatContext<'_>,
    ) -> bool {
        let state = self.agent_state(cx);
        if !state.is_away() {
            return false;
        }
        let name = state.computer(cx).map_or("", |computer| &computer.name);
        let message = message(name);
        self.set_info(message);
        cx.notify();
        true
    }

    /// Whether messages can be planned for a later time.
    pub(crate) fn plans_messages(&self, cx: &App) -> bool {
        self.agent_state(cx)
            .plans_messages(self.config().planned_messages_enabled, cx)
    }

    /// Shows the accounts and CLIs of `provider` in the settings. Those of another computer are
    /// only set up there.
    pub(crate) fn open_provider_setup(
        &mut self,
        provider: ProviderId,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        if !self.says_set_up_there(cx) {
            self.open_provider_settings(window, cx);
            self.expand_provider(provider, window, cx);
        }
    }
}

/// What the user has to know about the connection to the computer of the shown project, and
/// whether only pairing again helps.
pub(crate) fn connection_text(computer: &Computer) -> Option<(String, bool)> {
    let name = computer.name.as_str();
    Some(match &computer.state {
        ComputerState::Connected => return None,
        ComputerState::Connecting => (tr!("computers.window.connecting", name), false),
        ComputerState::NotReachable(reason) => {
            (tr!("computers.window.not_reachable", name, reason), false)
        }
        ComputerState::NeedsUpdate { this, release } => {
            let unknown = || tr!("computers.window.unknown_release");
            let release = release.as_deref().unwrap_or_else(unknown);
            let text = if *this {
                tr!("computers.window.needs_update_here", name, release)
            } else {
                tr!("computers.window.needs_update_there", name, release)
            };
            (text, false)
        }
        ComputerState::Revoked => (tr!("computers.window.revoked", name), true),
        ComputerState::SmartOff => (tr!("computers.window.smart_off", name), false),
    })
}
