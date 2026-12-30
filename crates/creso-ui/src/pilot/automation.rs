//! Binds Pilot and Routines to the chats of the editor.

use std::collections::BTreeMap;
use std::path::Path;

use creso_agents::ProviderId;
use creso_chats_client::copy::ChatsCopy;
use creso_chats_client::project::StoreLoadState;
use creso_chats_client::protocol::{Answer, Command};
use creso_chats_client::words::ChatError;
use creso_core::canonicalize_project_path;
use creso_kit::App;
use creso_ui_agents::chats::{self, Answered};
use creso_ui_pilot::automation::{
    self, AutomationHost, Done, NextPrompt, Readiness, TurnCallback, UnattendedChat,
};

use crate::app_state::SharedAgentProfiles;

struct DesktopAutomation;

pub(crate) fn install(cx: &mut App) {
    automation::install(&DesktopAutomation, cx);
}

/// The id of the chat an answer names.
fn chat_id(answer: Answered) -> Result<String, ChatError> {
    match answer? {
        Answer::Chat(chat_id) => Ok(chat_id),
        _ => Err(ChatError::ChatNotOpen),
    }
}

impl AutomationHost for DesktopAutomation {
    fn for_each_project(&self, cx: &App, visit: &mut dyn FnMut(&Path)) {
        for (path, _) in chats::copy(cx).into_iter().flat_map(ChatsCopy::projects) {
            visit(path);
        }
    }

    fn readiness(&self, project: &Path, cx: &App) -> Readiness {
        let path = canonicalize_project_path(project);
        let Some(project) = chats::project(&path, cx) else {
            // Right after the launch the chat manager only starts.
            return if chats::is_wanted(&path, cx) {
                Readiness::Loading
            } else {
                Readiness::Closed
            };
        };
        let clis_checked = match (chats::clis(cx), cx.try_global::<SharedAgentProfiles>()) {
            (Some(clis), Some(profiles)) => clis.enabled_known(&profiles.config),
            _ => false,
        };
        if project.load_state == StoreLoadState::Loaded && clis_checked {
            Readiness::Ready
        } else {
            Readiness::Loading
        }
    }

    fn ensure_cli_detection(&self, cx: &mut App) {
        chats::detect_clis(false, cx);
    }

    fn wait_for_cli_detection(&self, cx: &mut App) -> Option<async_channel::Receiver<()>> {
        chats::wait_for_clis(cx)
    }

    fn is_installed(&self, provider: ProviderId, cx: &App) -> bool {
        chats::is_installed(provider, cx)
    }

    fn preferred_config(
        &self,
        project: &Path,
        provider: ProviderId,
        cx: &App,
    ) -> BTreeMap<String, String> {
        chats::preferred_config(project, provider, cx)
    }

    fn start_chat(&self, chat: UnattendedChat, started: Done<String>, cx: &mut App) {
        chats::ask(Command::StartUnattended(chat), cx, |answer, cx| {
            started(chat_id(answer), cx);
        });
    }

    fn continue_chat(&self, project: &Path, next: NextPrompt, sent: Done<()>, cx: &mut App) {
        let command = Command::ContinueUnattended {
            project: project.to_path_buf(),
            chat_id: next.chat_id,
            provider: next.provider,
            profile_id: next.profile_id,
            model: next.model,
            initial_config: next.initial_config,
            prompt: next.prompt,
            env: next.env,
        };
        chats::ask(command, cx, |answer, cx| sent(answer.map(|_| ()), cx));
    }

    fn is_working_chat(&self, project: &Path, chat_id: &str, cx: &App) -> bool {
        chats::project(&canonicalize_project_path(project), cx).is_some_and(|project| {
            let mut working = project.working_chats(std::time::SystemTime::now());
            working.any(|chat| chat.chat_id == chat_id)
        })
    }

    fn is_open_chat(&self, project: &Path, chat_id: &str, cx: &App) -> bool {
        chats::chat_by_id(&canonicalize_project_path(project), chat_id, cx).is_some()
    }

    fn chat_is_empty(&self, project: &Path, chat_id: &str, cx: &App) -> bool {
        chats::chat_by_id(&canonicalize_project_path(project), chat_id, cx)
            .is_some_and(|chat| chat.message_count() == 0)
    }

    fn chat_provider(&self, project: &Path, chat_id: &str, cx: &App) -> Option<ProviderId> {
        chats::chat_by_id(&canonicalize_project_path(project), chat_id, cx)
            .map(|chat| chat.provider)
    }

    fn is_archived_chat(&self, project: &Path, chat_id: &str, cx: &App) -> bool {
        let Some(profiles) = cx.try_global::<SharedAgentProfiles>() else {
            return false;
        };
        chats::project(&canonicalize_project_path(project), cx).is_some_and(|project| {
            let mut archive = project.visible_archived_chats(&profiles.config);
            archive.any(|chat| chat.id == chat_id)
        })
    }

    fn newest_chat(&self, project: &Path, cwd: &Path, title: &str, cx: &App) -> Option<String> {
        let profiles = cx.try_global::<SharedAgentProfiles>()?;
        chats::project(&canonicalize_project_path(project), cx)?.newest_chat_in(
            cwd,
            title,
            &profiles.config,
        )
    }

    fn restore_chat(&self, project: &Path, chat_id: &str, done: Done<String>, cx: &mut App) {
        let command = Command::Restore {
            project: project.to_path_buf(),
            chat_id: chat_id.to_owned(),
        };
        chats::ask(command, cx, |answer, cx| done(self::chat_id(answer), cx));
    }

    fn watch_turn(&self, project: &Path, chat_id: String, callback: TurnCallback, cx: &mut App) {
        chats::watch_turn(project, chat_id, true, cx, callback);
    }

    fn unwatch_turn(&self, project: &Path, chat_id: &str, cx: &mut App) {
        let command = Command::UnwatchTurn {
            project: project.to_path_buf(),
            chat_id: chat_id.to_owned(),
        };
        chats::tell(command, cx);
    }

    fn stop_chat(&self, project: &Path, chat_id: &str, cx: &mut App) {
        let command = Command::StopUnattended {
            project: project.to_path_buf(),
            chat_id: chat_id.to_owned(),
        };
        chats::tell(command, cx);
    }
}
