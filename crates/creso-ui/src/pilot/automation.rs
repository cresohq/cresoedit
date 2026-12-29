//! Binds Pilot and Routines to the desktop application's agent registry.

use creso_ui_agents::words::ChatError;
use std::collections::BTreeMap;
use std::path::Path;

use creso_agents::{LocalSessionId, ProviderId};
use creso_kit::App;
use creso_ui_agents::editor::{AppChats as _, with_app};
use creso_ui_pilot::automation::{
    self, AutomationHost, Readiness, RestoreCallback, TurnCallback, UnattendedChat,
};

use crate::agent_registry::runtime::StoreLoadState;
use crate::agent_registry::{AgentRegistry, SharedCliState};
use crate::app_state::SharedAgentProfiles;

struct DesktopAutomation;

pub(crate) fn install(cx: &mut App) {
    automation::install(&DesktopAutomation, cx);
}

impl AutomationHost for DesktopAutomation {
    fn for_each_project(&self, cx: &App, visit: &mut dyn FnMut(&Path)) {
        if let Some(registry) = cx.chat_state::<AgentRegistry>() {
            for path in registry.workspaces.keys() {
                visit(path);
            }
        }
    }

    fn readiness(&self, project: &Path, cx: &App) -> Readiness {
        let Some(runtime) = cx
            .chat_state::<AgentRegistry>()
            .and_then(|registry| registry.workspace(project))
        else {
            return Readiness::Closed;
        };
        let clis_checked = match (
            cx.chat_state::<SharedCliState>(),
            cx.try_global::<SharedAgentProfiles>(),
        ) {
            (Some(cli), Some(profiles)) => cli.enabled_known(&profiles.config),
            _ => false,
        };
        if runtime.load_state == StoreLoadState::Loaded && clis_checked {
            Readiness::Ready
        } else {
            Readiness::Loading
        }
    }

    fn ensure_cli_detection(&self, cx: &mut App) {
        SharedCliState::ensure_detected(&mut cx.chats());
    }

    fn wait_for_cli_detection(&self, cx: &mut App) -> Option<async_channel::Receiver<()>> {
        SharedCliState::wait_for_detection(&mut cx.chats())
    }

    fn is_installed(&self, provider: ProviderId, cx: &App) -> bool {
        cx.chat_state::<SharedCliState>()
            .is_some_and(|cli| cli.is_installed(provider))
    }

    fn preferred_config(
        &self,
        project: &Path,
        provider: ProviderId,
        cx: &App,
    ) -> BTreeMap<String, String> {
        AgentRegistry::preferred_config(project, provider, &cx.chats_ref())
    }

    fn start_chat(&self, chat: UnattendedChat<'_>, cx: &mut App) -> Result<String, ChatError> {
        AgentRegistry::create_unattended_chat(chat, &mut cx.chats()).map(|created| created.chat_id)
    }

    fn continue_chat(
        &self,
        project: &Path,
        chat_id: &str,
        provider: ProviderId,
        prompt: &str,
        env: Vec<(String, String)>,
        cx: &mut App,
    ) -> Result<(), ChatError> {
        AgentRegistry::continue_unattended_chat(
            project,
            chat_id,
            provider,
            prompt,
            env,
            &mut cx.chats(),
        )
    }

    fn active_chat(&self, project: &Path, chat_id: &str, cx: &App) -> Option<LocalSessionId> {
        cx.chat_state::<AgentRegistry>()
            .and_then(|registry| registry.workspace(project))
            .and_then(|runtime| runtime.session_by_chat_id(chat_id))
            .map(|session| session.local_id)
    }

    fn is_archived_chat(&self, project: &Path, chat_id: &str, cx: &App) -> bool {
        AgentRegistry::is_archived_chat(project, chat_id, &cx.chats_ref())
    }

    fn newest_chat(&self, project: &Path, cwd: &Path, title: &str, cx: &App) -> Option<String> {
        AgentRegistry::newest_chat_in(project, cwd, title, &cx.chats_ref())
    }

    fn restore_chat(&self, project: &Path, chat_id: &str, done: RestoreCallback, cx: &mut App) {
        AgentRegistry::restore_archived_chat(
            project,
            chat_id,
            &mut cx.chats(),
            move |result, cx| {
                with_app(cx, |cx| done(result, cx));
            },
        );
    }

    fn watch_turn(&self, project: &Path, chat_id: String, callback: TurnCallback, cx: &mut App) {
        AgentRegistry::watch_pilot_turn_end(
            project,
            chat_id,
            move |end, cx| with_app(cx, |cx| callback(end, cx)),
            &mut cx.chats(),
        );
    }

    fn unwatch_turn(&self, project: &Path, chat_id: &str, cx: &mut App) {
        AgentRegistry::unwatch_turn_end(project, chat_id, &mut cx.chats());
    }

    fn stop_chat(&self, project: &Path, chat_id: &str, cx: &mut App) {
        AgentRegistry::stop_automation(project, chat_id, &mut cx.chats());
    }
}
