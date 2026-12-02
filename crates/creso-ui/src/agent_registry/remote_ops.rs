//! Remote Companion command dispatch and headless Git status probing on [`AgentRegistry`].

use std::path::{Path, PathBuf};

use creso_agents::LocalSessionId;
use creso_remote::{GitOverviewDto, RemoteCommand, git_overview_from_summary};
use gpui_kit::{App, BorrowAppContext};
use tracing::warn;

use super::AgentRegistry;
use super::runtime::normalize_workspace_path;
use crate::app_state::AppState;

impl AgentRegistry {
    /// Executes a command originating from a paired mobile Remote Companion client directly
    /// against the global registry without requiring an open desktop window.
    pub(crate) fn handle_remote_command(cmd: RemoteCommand, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let ws_id = remote_command_workspace_id(&cmd).to_owned();
        let Some(cwd) = cx.global::<Self>().workspace_path_by_id(&ws_id) else {
            warn!(workspace_id = %ws_id, "Remote command targeted unknown workspace");
            return;
        };

        match cmd {
            RemoteCommand::SendPrompt {
                chat_id, prompt, ..
            } => Self::handle_remote_send_prompt(&cwd, &chat_id, &prompt, cx),
            RemoteCommand::SendQueuedPromptNow {
                chat_id,
                prompt_id,
                allow_plan_rejection,
                ..
            } => {
                if let Some(local_id) = Self::find_local_id_by_chat_id(&cwd, &chat_id, cx)
                    && let Err(err) = Self::send_queued_prompt_now(
                        &cwd,
                        local_id,
                        prompt_id,
                        allow_plan_rejection,
                        cx,
                    )
                {
                    warn!(%err, local_id, "Remote send of queued prompt failed");
                }
            }
            RemoteCommand::CancelTurn { chat_id, .. } => {
                if let Some(local_id) = Self::find_local_id_by_chat_id(&cwd, &chat_id, cx) {
                    let _ = Self::cancel_turn(&cwd, local_id, cx);
                }
            }
            RemoteCommand::RespondPermission {
                chat_id,
                request_id,
                option_id,
                ..
            } => {
                if let Some(local_id) = Self::find_local_id_by_chat_id(&cwd, &chat_id, cx) {
                    let _ = Self::respond_permission(&cwd, local_id, request_id, option_id, cx);
                }
            }
            RemoteCommand::RespondPlan {
                chat_id,
                accepted,
                reason,
                ..
            } => {
                if let Some(local_id) = Self::find_local_id_by_chat_id(&cwd, &chat_id, cx) {
                    let _ = Self::respond_plan(&cwd, local_id, accepted, reason, cx);
                }
            }
            RemoteCommand::SetConfigOption {
                chat_id,
                option_id,
                value,
                ..
            } => {
                if let Some(local_id) = Self::find_local_id_by_chat_id(&cwd, &chat_id, cx) {
                    let live_id = Self::ensure_session_connected(&cwd, local_id, cx);
                    let _ = Self::set_config_option(&cwd, live_id, option_id, value, cx);
                }
            }
            RemoteCommand::CreateChat {
                provider,
                profile_id,
                model_id,
                initial_prompt,
                ..
            } => match Self::create_chat(
                &cwd,
                provider,
                profile_id.as_deref(),
                model_id,
                initial_prompt.as_deref(),
                None,
                cx,
            ) {
                Ok(created) => Self::select_chat_in_attached_windows(&cwd, &created.chat_id, cx),
                Err(err) => warn!(%err, cwd = %cwd.display(), "Remote create_chat failed"),
            },
            RemoteCommand::RestoreArchivedChat { chat_id, .. } => {
                if let Ok((_, restored_id)) = Self::restore_archived_chat(&cwd, &chat_id, cx) {
                    Self::select_chat_in_attached_windows(&cwd, &restored_id, cx);
                }
            }
            RemoteCommand::ArchiveChat { chat_id, .. } => {
                if let Some(local_id) = Self::find_local_id_by_chat_id(&cwd, &chat_id, cx) {
                    let _ = Self::archive_session(&cwd, local_id, cx);
                }
            }
            RemoteCommand::RefreshGit { .. } => Self::refresh_git_for_workspace(&cwd, cx),
        }
    }

    fn handle_remote_send_prompt(cwd: &Path, chat_id: &str, prompt: &str, cx: &mut App) {
        let trimmed = prompt.trim();
        if trimmed.is_empty() {
            return;
        }
        let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) else {
            return;
        };
        let live_id = Self::ensure_session_connected(cwd, local_id, cx);
        let (connected, is_busy, has_plan) = cx
            .global::<Self>()
            .workspaces
            .get(cwd)
            .and_then(|rt| rt.session(live_id))
            .map_or((false, false, false), |s| {
                (
                    s.hub_connected,
                    s.run_state.is_busy(),
                    s.pending_plan.is_some(),
                )
            });
        if has_plan {
            let _ = Self::respond_plan(cwd, live_id, false, None, cx);
        }
        if !connected {
            return;
        }
        if is_busy {
            cx.update_global::<Self, _>(|reg, _| {
                if let Some(rt) = reg.workspaces.get_mut(cwd)
                    && let Some(s) = rt.session_mut(live_id)
                {
                    s.prompt_queue.enqueue(trimmed.to_owned(), Vec::new());
                }
            });
            Self::notify_workspace_windows(cwd, cx);
        } else {
            let _ = Self::dispatch_prompt_now(cwd, live_id, trimmed, &[], cx);
        }
    }

    /// Triggers a Git status refresh: delegates to an open window when one exists, otherwise runs
    /// a lightweight background `creso_git` summary for headless Remote Companion access.
    pub(crate) fn refresh_git_for_workspace(cwd: &Path, cx: &mut App) {
        let canonical_cwd = normalize_workspace_path(cwd);
        if Self::refresh_git_in_open_window(&canonical_cwd, cx) {
            return;
        }
        Self::refresh_headless_git_async(canonical_cwd, cx);
    }

    fn refresh_git_in_open_window(canonical_cwd: &Path, cx: &mut App) -> bool {
        if !cx.has_global::<AppState>() || !cx.has_global::<Self>() {
            return false;
        }
        let attached = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .map_or_default(|rt| rt.attached_windows.clone());
        if attached.is_empty() {
            return false;
        }
        let target = cx
            .global::<AppState>()
            .windows
            .iter()
            .find(|w| attached.contains(&w.window_id.as_u64()))
            .map(|w| (w.handle, w.workspace.clone()));
        let Some((handle, weak_ws)) = target else {
            return false;
        };
        let _ = handle.update(cx, |_, window, cx| {
            if let Some(ws) = weak_ws.upgrade() {
                ws.update(cx, |this, cx| {
                    this.refresh_git_async(window, cx);
                });
            }
        });
        true
    }

    /// Runs a lightweight background Git status probe for a headless workspace.
    pub(crate) fn refresh_headless_git_async(canonical_cwd: PathBuf, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let should_start = cx.update_global::<Self, _>(|reg, _| {
            let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) else {
                return false;
            };
            if rt.git_refreshing || !rt.root_path.is_dir() {
                return false;
            }
            rt.git_refreshing = true;
            true
        });
        if !should_start {
            return;
        }

        let probe_path = canonical_cwd.clone();
        cx.spawn(async move |cx| {
            let overview = cx
                .background_executor()
                .spawn(async move { probe_git_overview(&probe_path) })
                .await;

            cx.update(|cx| {
                if !cx.has_global::<Self>() {
                    return;
                }
                cx.update_global::<Self, _>(|reg, _| {
                    if let Some(rt) = reg.workspaces.get_mut(&canonical_cwd) {
                        rt.git_refreshing = false;
                        if let Some(dto) = overview {
                            rt.git_cache = Some(dto);
                        }
                    }
                });
            });
        })
        .detach();
    }

    fn find_local_id_by_chat_id(
        canonical_cwd: &Path,
        chat_id: &str,
        cx: &App,
    ) -> Option<LocalSessionId> {
        cx.global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .and_then(|rt| rt.session_by_chat_id(chat_id))
            .map(|s| s.local_id)
    }

    pub(super) fn select_chat_in_attached_windows(
        canonical_cwd: &Path,
        chat_id: &str,
        cx: &mut App,
    ) {
        if !cx.has_global::<AppState>() || !cx.has_global::<Self>() {
            return;
        }
        let attached = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .map_or_default(|rt| rt.attached_windows.clone());
        if attached.is_empty() {
            return;
        }
        let targets: Vec<_> = cx
            .global::<AppState>()
            .windows
            .iter()
            .filter(|w| attached.contains(&w.window_id.as_u64()))
            .map(|w| (w.handle, w.workspace.clone()))
            .collect();
        for (handle, weak_ws) in targets {
            let chat_id = chat_id.to_owned();
            let _ = handle.update(cx, |_, _, cx| {
                if let Some(ws) = weak_ws.upgrade() {
                    ws.update(cx, |this, cx| {
                        this.agents.active_chat_id = Some(chat_id);
                        this.agents.show_archive_drawer = false;
                        cx.notify();
                    });
                }
            });
        }
    }

    pub(super) fn pin_windows_timeline_to_bottom(
        canonical_cwd: &Path,
        chat_id: &str,
        cx: &mut App,
    ) {
        if !cx.has_global::<AppState>() || !cx.has_global::<Self>() {
            return;
        }
        let attached = cx
            .global::<Self>()
            .workspaces
            .get(canonical_cwd)
            .map_or_default(|rt| rt.attached_windows.clone());
        if attached.is_empty() {
            return;
        }
        let targets: Vec<_> = cx
            .global::<AppState>()
            .windows
            .iter()
            .filter(|w| attached.contains(&w.window_id.as_u64()))
            .map(|w| (w.handle, w.workspace.clone()))
            .collect();
        for (handle, weak_ws) in targets {
            let chat_id = chat_id.to_owned();
            let _ = handle.update(cx, |_, _, cx| {
                if let Some(ws) = weak_ws.upgrade() {
                    ws.update(cx, |this, _| {
                        if let Some(ui) = this.agents.ui_by_chat.get(&chat_id) {
                            ui.pin_timeline_to_bottom();
                        }
                    });
                }
            });
        }
    }
}

fn probe_git_overview(probe_path: &Path) -> Option<GitOverviewDto> {
    creso_git::GitRepo::discover(probe_path).map_or_else(
        |_| {
            Some(GitOverviewDto {
                is_repo: false,
                branch: String::new(),
                detached: false,
                upstream: None,
                ahead: 0,
                behind: 0,
                in_merge: false,
                in_rebase: false,
                staged: Vec::new(),
                unstaged: Vec::new(),
                untracked: Vec::new(),
                conflicted: Vec::new(),
            })
        },
        |repo| repo.status().ok().map(|s| git_overview_from_summary(&s)),
    )
}

fn remote_command_workspace_id(cmd: &RemoteCommand) -> &str {
    match cmd {
        RemoteCommand::SendPrompt { workspace_id, .. }
        | RemoteCommand::SendQueuedPromptNow { workspace_id, .. }
        | RemoteCommand::CancelTurn { workspace_id, .. }
        | RemoteCommand::RespondPermission { workspace_id, .. }
        | RemoteCommand::RespondPlan { workspace_id, .. }
        | RemoteCommand::SetConfigOption { workspace_id, .. }
        | RemoteCommand::CreateChat { workspace_id, .. }
        | RemoteCommand::RestoreArchivedChat { workspace_id, .. }
        | RemoteCommand::ArchiveChat { workspace_id, .. }
        | RemoteCommand::RefreshGit { workspace_id } => workspace_id,
    }
}
