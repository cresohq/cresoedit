//! A window that shows a project of another computer.
//!
//! It has no project of its own as far as files are concerned: no file tree, no tabs, no terminal,
//! and no Git. The chat panel fills it, and commands that need local files say where the files are.
//! Its sidebar has only the project list: the way to every other project, also when this is the
//! only window.

use std::path::{Path, PathBuf};

use creso_chats_client::away;
use creso_chats_client::words::ChatError;
use creso_core::{StatusBarItems, WindowSession};
use creso_kit::{App, Context, Div, InteractiveElement as _, Subscription, Window};
use creso_ui_agents::away::{Computer, Computers, computer_of};

use super::CresoWorkspace;
use crate::actions::{
    ArchiveAgentChat, FocusProjectSearch, MinimizeWindow, ModalSelectNext, ModalSelectPrev, NewTab,
    OpenCresoPilot, OpenFile, OpenFolder, OpenThemePicker, QuickOpen, RenameAgentChat, ReportBug,
    ToggleAgentChatMark, ToggleAgentDock, ToggleAgentFullscreen, ToggleFullscreen, ToggleGitPanel,
    ToggleTerminal, ZoomWindow,
};
use crate::git_panel::SidebarTab;
use crate::user_error::{ErrorDomain, user_message};

/// The project of another computer that `session` shows.
pub(super) fn project_of(session: Option<&WindowSession>) -> Option<PathBuf> {
    let project = session?.project_path.as_ref();
    project.filter(|project| away::is_away(project)).cloned()
}

/// What the project is called: as its computer tells, and until then like its folder there, which
/// may be a path of another system.
fn project_name(project: &Path, computer: Option<&Computer>) -> String {
    let about = computer.and_then(|computer| computer.about.as_deref());
    let mut told = about.into_iter().flat_map(|about| &about.projects);
    if let Some(told) = told.find(|told| told.path == project) {
        return told.name.clone();
    }
    let path = project.to_string_lossy();
    let folder = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']);
    folder.map(str::to_owned).next().unwrap_or_default()
}

/// The status bar without what tells about a file.
const fn status_items(items: StatusBarItems) -> StatusBarItems {
    StatusBarItems {
        git_branch: false,
        git_identity: false,
        environment: false,
        cursor_position: false,
        encoding: false,
        line_ending: false,
        language: false,
        autosave: false,
        soft_wrap: false,
        file_display: false,
        ..items
    }
}

/// The other computer in the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AwayStatus {
    pub(super) name: String,
    /// What is wrong with the connection, if anything is.
    pub(super) trouble: Option<String>,
}

/// The other computer of the window, for its status bar.
pub(super) fn status(ws: &CresoWorkspace, cx: &App) -> Option<AwayStatus> {
    let computer = computer_of(ws.explorer.away.as_deref()?, cx)?;
    Some(AwayStatus {
        name: computer.name.clone(),
        trouble: crate::computers_panel::trouble(computer),
    })
}

/// What the status bar of the window shows.
pub(super) const fn items(ws: &CresoWorkspace) -> StatusBarItems {
    if ws.is_away() {
        status_items(ws.config.status_bar)
    } else {
        ws.config.status_bar
    }
}

/// The name of the project on the other computer.
pub(super) fn name(ws: &CresoWorkspace, cx: &App) -> Option<String> {
    let project = ws.explorer.away.as_deref()?;
    Some(project_name(project, computer_of(project, cx)))
}

/// The project and its computer, for the title of the window.
pub(super) fn title(ws: &CresoWorkspace, cx: &App) -> Option<String> {
    let project = name(ws, cx)?;
    let computer = computer_of(ws.explorer.away.as_deref()?, cx);
    Some(computer.map_or_else(
        || project.clone(),
        |computer| tr!("computers.window.title", project, name = computer.name),
    ))
}

/// Says that the window has no files, if that is so. Returns whether it is.
pub(super) fn refuse_files(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) -> bool {
    let Some(project) = &ws.explorer.away else {
        return false;
    };
    let name = computer_of(project, cx).map_or("", |computer| &computer.name);
    ws.set_info(tr!("computers.window.only_chats", name));
    cx.notify();
    true
}

/// [`refuse_files`] for a caller that cannot change the window.
pub(super) fn refuse_files_soon(cx: &Context<'_, CresoWorkspace>) {
    cx.spawn(async move |this, cx| {
        // The window may be closed by now.
        let _ = this.update(cx, refuse_files);
    })
    .detach();
}

/// The chat always fills this window, whatever closed it for a file or a terminal.
pub(super) const fn keep_chat_in_front(ws: &mut CresoWorkspace) {
    if ws.is_away() {
        ws.agent_fullscreen_open = true;
        ws.terminal_open = false;
    }
}

/// Draws the window again when something changes about the other computers.
pub(super) fn follow_computers(window: &Window, cx: &mut Context<'_, CresoWorkspace>) {
    cx.observe_global_in::<Computers>(window, |ws, window, cx| {
        // A computer that was removed takes its chats along.
        ws.agent_panel
            .update(cx, |panel, cx| panel.reconcile_visible_chats(cx));
        if status(ws, cx).is_some_and(|status| status.trouble.is_none()) {
            let refused = ChatError::ComputerNotReachable.text();
            ws.take_back_error(&user_message(ErrorDomain::Agent, refused));
        }
        ws.update_window_title(window, cx);
        cx.notify();
    })
    .detach();
    cx.defer_in(window, |ws, window, cx| ws.update_window_title(window, cx));
}

/// Draws a window with files again when its project list shows the computers that changed.
pub(super) fn follow_listed_computers(cx: &mut Context<'_, CresoWorkspace>) -> Subscription {
    cx.observe_global::<Computers>(|ws, cx| {
        if ws.config.sidebar_visible && ws.sidebar_tab == SidebarTab::Projects {
            cx.notify();
        }
    })
}

/// The commands of a window without files. The others are not registered, so their menu
/// entries are disabled.
pub(super) fn with_actions(root: Div, cx: &Context<'_, CresoWorkspace>) -> Div {
    macro_rules! refuse {
        ($root:expr, $($action:ty),+ $(,)?) => {
            $root$(.on_action(cx.listener(|this, _: &$action, _, cx| {
                refuse_files(this, cx);
            })))+
        };
    }
    let root = root
        .on_action(cx.listener(|_, _: &OpenFolder, window, cx| {
            CresoWorkspace::open_folder_dialog(window, cx);
        }))
        .on_action(cx.listener(CresoWorkspace::on_toggle_theme))
        .on_action(cx.listener(CresoWorkspace::on_toggle_sidebar))
        .on_action(cx.listener(CresoWorkspace::on_toggle_sidebar_position))
        .on_action(cx.listener(CresoWorkspace::on_toggle_project_manager))
        .on_action(cx.listener(|this, _: &OpenThemePicker, window, cx| {
            this.open_theme_picker(window, cx);
        }))
        .on_action(cx.listener(|this, _: &OpenCresoPilot, window, cx| {
            this.with_chat(cx, |chat, cx| chat.toggle_pilot_view(window, cx));
        }))
        .on_action(cx.listener(|this, _: &RenameAgentChat, window, cx| {
            this.with_chat(cx, |chat, cx| chat.begin_rename_agent_chat(window, cx));
        }))
        .on_action(cx.listener(|this, _: &ArchiveAgentChat, _, cx| {
            this.with_chat(cx, creso_ui_chat::Chat::archive_context_menu_agent_chat);
        }))
        .on_action(cx.listener(|this, _: &ToggleAgentChatMark, _, cx| {
            this.with_chat(cx, |chat, cx| chat.toggle_context_menu_agent_chat_mark(cx));
        }))
        .on_action(cx.listener(|_, _: &ToggleFullscreen, window, _| window.toggle_fullscreen()))
        .on_action(cx.listener(|_, _: &MinimizeWindow, window, _| window.minimize_window()))
        .on_action(cx.listener(|_, _: &ZoomWindow, window, _| window.zoom_window()))
        .on_action(cx.listener(CresoWorkspace::on_close_window))
        .on_action(cx.listener(CresoWorkspace::on_zoom_in))
        .on_action(cx.listener(CresoWorkspace::on_zoom_out))
        .on_action(cx.listener(CresoWorkspace::on_zoom_reset))
        .on_action(cx.listener(CresoWorkspace::on_open_settings))
        .on_action(cx.listener(CresoWorkspace::on_dismiss_modal))
        .on_action(cx.listener(|_, _: &ReportBug, window, cx| {
            crate::bug_report::open(false, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ModalSelectPrev, window, cx| {
            this.move_modal_selection(-1, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ModalSelectNext, window, cx| {
            this.move_modal_selection(1, window, cx);
        }));
    let root = refuse!(
        root,
        FocusProjectSearch,
        NewTab,
        OpenFile,
        QuickOpen,
        ToggleAgentDock,
        ToggleAgentFullscreen,
        ToggleGitPanel,
        ToggleTerminal,
    );
    CresoWorkspace::attach_status_bar_actions(root, cx)
}

#[cfg(test)]
mod tests;
