use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use creso_agents::{ALL_PROVIDERS, LocalSessionId, ProviderId};
use creso_kit::{App, WeakEntity, Window};
use creso_ui_agents::editor::{AppChats as _, with_app};
use creso_ui_git::github_actions::GitHubHost;
use creso_ui_git::pull_requests::{
    PullRequestChat, PullRequestHost, PullRequestPatch, ReviewTurnCallback, ReviewTurnEnd,
    StartedChat,
};

use crate::agent_registry::{AgentRegistry, ChatStart, SharedCliState, UnattendedChat};
use crate::app_state::SharedAgentProfiles;
use crate::workspace::{CresoWorkspace, pull_requests};
use creso_chats_client::protocol::Env;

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
        let (Some(profiles), Some(cli)) = (
            cx.try_global::<SharedAgentProfiles>(),
            cx.chat_state::<SharedCliState>(),
        ) else {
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

    fn show_chat(&self, id: LocalSessionId, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |ws, cx| {
            ws.with_chat(cx, |chat, cx| chat.show_agent_chat(id, window, cx));
        });
    }

    fn start_chat(&self, chat: PullRequestChat<'_>, cx: &mut App) -> Result<StartedChat, String> {
        let created = if let Some(run_cwd) = chat.worktree {
            AgentRegistry::create_unattended_chat(
                UnattendedChat {
                    project: chat.project.to_path_buf(),
                    run_cwd,
                    provider: chat.provider,
                    profile_id: None,
                    model: None,
                    initial_config: None,
                    prompt: chat.prompt,
                    title: chat.title,
                    full_auto: false,
                    env: Env::default(),
                },
                &mut cx.chats(),
            )
        } else {
            AgentRegistry::create_chat(
                chat.project,
                chat.provider,
                None,
                ChatStart::default(),
                Some(&chat.prompt),
                Some(chat.title),
                &mut cx.chats(),
            )
        }
        .map_err(|err| err.text())?;
        Ok(StartedChat {
            local_id: created.local_id,
            chat_id: created.chat_id,
        })
    }

    fn active_chat(&self, project: &Path, id: &str, cx: &App) -> Option<(LocalSessionId, bool)> {
        cx.chat_state::<AgentRegistry>()
            .and_then(|registry| registry.workspace(project))
            .and_then(|runtime| runtime.session_by_chat_id(id))
            .map(|session| (session.local_id, session.run_state.is_busy()))
    }

    fn active_worktrees(&self, _project: &Path, cx: &App) -> HashSet<PathBuf> {
        let now = SystemTime::now();
        cx.chat_state::<AgentRegistry>()
            .map_or_else(HashSet::new, |registry| {
                registry
                    .workspaces
                    .values()
                    .flat_map(|runtime| runtime.sessions.iter())
                    .filter(|session| {
                        session.run_state.is_busy()
                            || session.rewinding
                            || session.background.keeps_alive(now)
                    })
                    .map(|session| session.cwd.clone())
                    .collect()
            })
    }

    fn send_prompt(&self, project: &Path, chat_id: &str, prompt: &str, cx: &mut App) {
        AgentRegistry::handle_remote_send_prompt(project, chat_id, prompt, &mut cx.chats());
    }

    fn watch_turn_end(
        &self,
        project: &Path,
        chat_id: String,
        callback: ReviewTurnCallback,
        cx: &mut App,
    ) {
        AgentRegistry::watch_turn_end(
            project,
            chat_id,
            move |end, cx| {
                with_app(cx, |cx| {
                    callback(
                        ReviewTurnEnd {
                            ok: end.ok,
                            cancelled: end.cancelled,
                            error: end.error.map(|err| err.text()),
                            final_text: end.final_text,
                        },
                        cx,
                    );
                });
            },
            &mut cx.chats(),
        );
    }
}
