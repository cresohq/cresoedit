//! Draws what changed in the chats in the windows that show them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use creso_chats_client::copy::{Applied, News, Touched};
use creso_chats_client::words::ChatError;
use creso_kit::{App, AppContext as _, Global, Task};
use creso_projects::ProjectFile;
use creso_ui_agents::chats;
use creso_ui_chat::{AgentPanelView, ChatHost as _};

use crate::app_state::{OpenWindow, notify_open_windows, open_windows, open_windows_with_ids};

/// The open windows that show the project at `project`.
fn windows_showing(project: &Path, cx: &App) -> Vec<OpenWindow> {
    open_windows_with_ids(cx, &chats::windows_showing(project, cx))
}

/// The copy of the chats changed. Nothing else runs meanwhile, so every window can be updated.
pub(crate) fn chats_applied(applied: &Applied, cx: &mut App) {
    if applied.accounts {
        notify_open_windows(cx);
    }
    for (project, touched) in &applied.projects {
        for window in windows_showing(project, cx) {
            show_changes(&window, touched, cx);
        }
    }
    if applied
        .projects
        .iter()
        .any(|(_, touched)| touched.chats || touched.loaded)
    {
        crate::overview::chats_changed(cx);
    }
    for news in &applied.news {
        match news {
            News::Cli { success, message } => show_notice(open_windows(cx), *success, message, cx),
            News::Select { project, chat_id } => select_chat(project, chat_id, cx),
            News::ShowEnd { project, chat } => {
                for window in windows_showing(project, cx) {
                    window.update(cx, |ws, _, cx| ws.chat().show_end(*chat, cx));
                }
            }
            // These have their own ways to whoever shows them.
            News::LimitLifted { .. } | News::NewVersion(_) | News::Phone(_) => {}
        }
    }
    start_clock(cx);
}

fn show_changes(window: &OpenWindow, touched: &Touched, cx: &mut App) {
    let Some(workspace) = window.workspace.upgrade() else {
        return;
    };
    let panel = workspace.read(cx).agent_panel.clone();
    if touched.chats || touched.loaded {
        panel.update(cx, |panel, cx| panel.reconcile_visible_chats(cx));
    }
    if touched.archive {
        AgentPanelView::refresh_chat_search(&panel, cx);
        // The archived chat may have been scrolled: do not keep what it was drawn from.
        if cx
            .update_window(window.handle, |_, window, _| window.drop_scroll_layers())
            .is_err()
        {
            return;
        }
        crate::memory::release_soon(cx);
    }
    if touched.loaded {
        window.update(cx, |ws, window, cx| {
            ws.with_chat(cx, |chat, cx| chat.show_loaded_chats(window, cx));
        });
    }
    if panel.read(cx).is_visible() {
        cx.notify(panel.entity_id());
    }
    let badge = panel.read(cx).status_badge(cx);
    let refresh_badge = workspace.read(cx).status.badge != badge;
    let turn_ended = !touched.ended.is_empty();
    if refresh_badge || turn_ended || touched.chats || touched.tools {
        window.update(cx, |ws, window, cx| {
            if refresh_badge {
                ws.status.badge = badge;
                cx.notify();
            }
            ws.with_chat(cx, |chat, cx| {
                if turn_ended {
                    chat.bump_chat_changed_files_stats(window, cx);
                } else if touched.chats || touched.tools {
                    chat.refresh_active_chat_changed_files_stats(false, window, cx);
                }
            });
        });
    }
}

fn show_notice(windows: Vec<OpenWindow>, success: bool, message: &str, cx: &mut App) {
    for window in windows {
        window.update(cx, |ws, _, cx| {
            if success {
                ws.set_info(message.to_owned());
            } else {
                ws.set_error(message.to_owned());
            }
            cx.notify();
        });
    }
}

/// Shows in the windows of `project` why something the user did was refused.
pub(crate) fn show_refusal(project: &Path, error: &ChatError, cx: &mut App) {
    show_notice(windows_showing(project, cx), false, &error.text(), cx);
}

/// The files with edits that are not saved in any window: undoing a turn does not touch them.
pub(crate) fn unsaved_files(cx: &App) -> BTreeSet<PathBuf> {
    let workspaces = open_windows(cx).into_iter();
    let workspaces = workspaces.filter_map(|window| window.workspace.upgrade());
    workspaces
        .flat_map(|workspace| workspace.read(cx).rewind_protected_paths())
        .collect()
}

/// Whether the user looks at a chat: its window is the active one and shows it.
pub(crate) fn is_chat_watched(project: &Path, chat_id: &str, cx: &mut App) -> bool {
    windows_showing(project, cx).iter().any(|window| {
        window
            .update(cx, |ws, window, cx| {
                window.is_window_active() && ws.agent_panel.read(cx).shows_chat(project, chat_id)
            })
            .unwrap_or_default()
    })
}

/// Lets a window that shows `project` read its Git state again. `false` without one.
pub(crate) fn refresh_git(project: &Path, cx: &mut App) -> bool {
    let windows = windows_showing(project, cx);
    let Some(window) = windows.first() else {
        return false;
    };
    window.update(cx, |ws, window, cx| ws.refresh_git_async(window, cx));
    true
}

/// What a window knows about the files of its project.
pub(crate) struct ProjectFiles {
    pub(crate) root: PathBuf,
    /// `None` while the project is read for the first time.
    pub(crate) files: Option<Arc<Vec<ProjectFile>>>,
    /// Recently used ones, possibly of other folders.
    pub(crate) recent: Vec<PathBuf>,
}

/// The files of a window that shows `project`.
pub(crate) fn project_files(project: &Path, cx: &App) -> Option<ProjectFiles> {
    windows_showing(project, cx).iter().find_map(|window| {
        let workspace = window.workspace.upgrade()?;
        let workspace = workspace.read(cx);
        let root = workspace.explorer.root_path()?.to_path_buf();
        Some(ProjectFiles {
            root,
            files: workspace.explorer.listed_files(),
            recent: workspace.recent_paths(),
        })
    })
}

fn select_chat(project: &Path, chat_id: &str, cx: &mut App) {
    for window in windows_showing(project, cx) {
        window.update(cx, |ws, _, cx| {
            ws.chat().update_agent_state(cx, |agents| {
                agents.active_chat_id = Some(chat_id.to_owned());
                agents.show_archive_drawer = false;
            });
            ws.agent_panel
                .update(cx, AgentPanelView::close_archive_preview);
            cx.notify();
        });
    }
}

/// Moves the clocks of the windows once a second while a turn runs or a message is planned.
struct Clock {
    _task: Task<()>,
}

impl Global for Clock {}

/// Whether a project a window shows has anything that counts time.
fn needs_clock(cx: &App) -> bool {
    chats::shown_projects(cx).any(|project| {
        project.has_active_work()
            || (project.chats.iter()).any(|chat| !chat.scheduled_prompts.is_empty())
    })
}

fn start_clock(cx: &mut App) {
    if cx.has_global::<Clock>() || !needs_clock(cx) {
        return;
    }
    let task = cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            if !cx.update(tick) {
                break;
            }
        }
    });
    cx.set_global(Clock { _task: task });
}

/// Returns whether the clock goes on.
fn tick(cx: &mut App) -> bool {
    if !needs_clock(cx) {
        cx.remove_global::<Clock>();
        return false;
    }
    // Only the panels' clocks: notifying a panel would rebuild its chat timeline every second.
    let clocks: Vec<_> = open_windows(cx)
        .into_iter()
        .filter_map(|window| {
            let panel = window.workspace.upgrade()?.read(cx).agent_panel.read(cx);
            (panel.shows_live_elapsed(cx) || panel.shows_scheduled_prompts(cx))
                .then(|| panel.clock_id())
        })
        .collect();
    for clock in clocks {
        cx.notify(clock);
    }
    true
}
