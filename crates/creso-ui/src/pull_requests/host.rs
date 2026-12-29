use std::collections::HashSet;
use std::path::{Path, PathBuf};

use creso_agents::{ALL_PROVIDERS, ProviderId};
use creso_chats_client::copy::ChatsCopy;
use creso_chats_client::protocol::{
    Answer, ChatAction, Command, Env, SendMode, StartChat, UnattendedChat,
};
use creso_chats_client::words::ChatError;
use creso_core::canonicalize_project_path;
use creso_kit::{App, WeakEntity, Window};
use creso_ui_agents::chats;
use creso_ui_git::github_actions::GitHubHost;
use creso_ui_git::pull_requests::{
    ChatStarted, PullRequestChat, PullRequestHost, PullRequestPatch, ReviewTurnCallback,
    ReviewTurnEnd,
};

use crate::app_state::SharedAgentProfiles;
use crate::workspace::{CresoWorkspace, pull_requests};

pub(crate) struct WorkspaceGitHubHost(pub(crate) WeakEntity<CresoWorkspace>);

impl GitHubHost for WorkspaceGitHubHost {
    fn shows_actions(&self, cx: &App) -> bool {
        self.0.upgrade().is_some_and(|workspace| {
            let ws = workspace.read(cx);
            ws.agent_fullscreen_open && ws.agent_panel.read(cx).shows_actions()
        })
    }

    fn install_gh(&self, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |_, cx| pull_requests::install_gh_cli(window, cx));
    }

    fn sign_into_gh(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |ws, cx| {
            pull_requests::run_gh_auth_login(ws, window, cx);
        });
    }
}

impl PullRequestHost for WorkspaceGitHubHost {
    fn open_patch(&self, patch: PullRequestPatch, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |ws, cx| {
            pull_requests::open_patch_diff(
                ws,
                patch.project,
                patch.title,
                patch.revision,
                &patch.patch,
                window,
                cx,
            );
        });
    }

    fn checkout(
        &self,
        project: PathBuf,
        number: u64,
        head: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |ws, cx| {
            pull_requests::checkout_pull_request(ws, project, number, head, window, cx);
        });
    }

    fn review_providers(&self, cx: &App) -> Vec<ProviderId> {
        let (Some(profiles), Some(cli)) = (cx.try_global::<SharedAgentProfiles>(), chats::clis(cx))
        else {
            return Vec::new();
        };
        ALL_PROVIDERS
            .into_iter()
            .filter(|provider| {
                profiles.config.is_provider_enabled(*provider) && cli.is_installed(*provider)
            })
            .collect()
    }

    fn posts_reviews(&self, cx: &App) -> bool {
        self.0
            .read_with(cx, |ws, _| ws.config.github_post_agent_reviews)
            .unwrap_or(true)
    }

    fn show_chat(&self, chat_id: &str, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |ws, cx| {
            ws.with_chat(cx, |chat, cx| chat.show_agent_chat(chat_id, window, cx));
        });
    }

    fn start_chat(&self, chat: PullRequestChat<'_>, started: ChatStarted, cx: &mut App) {
        let project = chat.project.to_path_buf();
        let command = match chat.worktree {
            Some(run_cwd) => Command::StartUnattended(UnattendedChat {
                project,
                run_cwd,
                provider: chat.provider,
                profile_id: None,
                model: None,
                initial_config: None,
                prompt: chat.prompt,
                title: chat.title,
                full_auto: false,
                env: Env::default(),
            }),
            None => Command::Start {
                project,
                chat: StartChat {
                    prompt: Some(chat.prompt),
                    title: Some(chat.title),
                    ..StartChat::new(chat.provider)
                },
            },
        };
        chats::ask(command, cx, |answer, cx| {
            let chat_id = match answer {
                Ok(Answer::Chat(chat_id)) => Ok(chat_id),
                Ok(_) => Err(ChatError::ChatNotOpen.text()),
                Err(err) => Err(err.text()),
            };
            started(chat_id, cx);
        });
    }

    fn is_busy(&self, project: &Path, id: &str, cx: &App) -> Option<bool> {
        chats::chat_by_id(&canonicalize_project_path(project), id, cx)
            .map(|chat| chat.run_state.is_busy())
    }

    fn active_worktrees(&self, _project: &Path, cx: &App) -> HashSet<PathBuf> {
        let now = cx.background_executor().utc_now();
        let projects = chats::copy(cx).into_iter().flat_map(ChatsCopy::projects);
        projects
            .flat_map(|(_, project)| &project.chats)
            .filter(|chat| {
                chat.run_state.is_busy()
                    || chat.rewinding
                    || chat.background.keeps_alive(now)
                    // Agents it delegated to work in the same folder.
                    || chat.delegation.active > 0
            })
            .map(|chat| chat.cwd.clone())
            .collect()
    }

    fn send_prompt(&self, project: &Path, chat_id: &str, prompt: &str, cx: &mut App) {
        let project = canonicalize_project_path(project);
        let chat = chats::chat_by_id(&project, chat_id, cx).map(|chat| chat.chat_key);
        if let Some(chat) = chat {
            let send = ChatAction::Send {
                text: prompt.to_owned(),
                attachments: Vec::new(),
                mode: SendMode::Next,
                unasked: false,
            };
            chats::act(chat, send, cx);
        }
    }

    fn watch_turn_end(
        &self,
        project: &Path,
        chat_id: String,
        callback: ReviewTurnCallback,
        cx: &mut App,
    ) {
        chats::watch_turn(project, chat_id, false, cx, |end, cx| {
            let end = ReviewTurnEnd {
                ok: end.ok,
                cancelled: end.cancelled,
                error: end.error.map(|err| err.text()),
                final_text: end.final_text,
            };
            callback(end, cx);
        });
    }
}
