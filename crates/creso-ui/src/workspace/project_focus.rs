//! Which project the window shows, and what its navigation shows of it.
//!
//! Choosing a project or a chat in the overview changes the window only once the project is really
//! open. Until then the window stays as it is, and the last choice counts. What belongs to the
//! window itself (its panels and their sizes) does not change with the project.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use creso_core::{Document, FolderMove, WindowSession, WindowView};
use creso_kit::{App, Context, Entity, Task, UniformListScrollHandle, Window};

use super::CresoWorkspace;
use crate::overview::Overview;

type WorkspaceCx<'a> = Context<'a, CresoWorkspace>;

/// What the window shows besides the code, and how it got there.
pub(crate) struct WindowNavigation {
    pub(crate) overview: Entity<Overview>,
    pub(crate) overview_open: bool,
    /// It was open when the user hid the navigation.
    pub(crate) overview_hidden: bool,
    /// The user wants the conversation in the middle. A file or a terminal covers it for the time
    /// being.
    pub(super) prefers_agent: bool,
    /// How a local project looked before the window went to another computer.
    before_away: Option<BeforeAway>,
    /// The local project that is being opened.
    pub(super) opening: Option<Task<()>>,
    wanted: Option<Wanted>,
    /// The Markdown previews of the projects this window left.
    left_previews: HashMap<PathBuf, Vec<LeftPreview>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BeforeAway {
    agent: bool,
    terminal: bool,
}

/// What to show once a project is open.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wanted {
    project: PathBuf,
    show: Show,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Show {
    /// The project itself, with the chat it showed last.
    Project,
    /// This chat. In an agent window the overview stays.
    Chat(String),
}

/// An open Markdown preview of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LeftPreview {
    source: PathBuf,
    is_active: bool,
}

/// What a window begins with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Start {
    pub(super) agent: bool,
    pub(super) overview: bool,
}

/// What a window with `session` begins with. A session saved before windows had a view, and a new
/// window, take the one that `prefers_agent` says, in the project. Without a project there is
/// nothing to show but all of them.
pub(super) fn start(
    session: Option<&WindowSession>,
    prefers_agent: bool,
    has_saved_projects: bool,
) -> Start {
    let view = session.and_then(|session| session.view);
    // Files of a launch come without a project.
    let has_content = session
        .is_some_and(|session| session.project_path.is_some() || !session.open_files.is_empty());
    Start {
        agent: view.map_or(prefers_agent, |view| view == WindowView::Agent),
        overview: session.is_some_and(|session| session.overview)
            || (!has_content && has_saved_projects),
    }
}

impl WindowNavigation {
    pub(super) fn new(
        start: Start,
        is_away: bool,
        window: &mut Window,
        cx: &mut WorkspaceCx<'_>,
    ) -> Self {
        let overview = Overview::create(window, cx);
        if start.overview {
            show_overview(&overview, true, cx);
        }
        Self {
            overview,
            overview_open: start.overview,
            overview_hidden: false,
            prefers_agent: start.agent,
            before_away: is_away.then_some(BeforeAway {
                agent: start.agent,
                terminal: false,
            }),
            opening: None,
            wanted: None,
            left_previews: HashMap::new(),
        }
    }

    /// The folder of a project was renamed: its previews come along.
    pub(super) fn follow_folder_move(&mut self, moved: &FolderMove) {
        let left = std::mem::take(&mut self.left_previews).into_iter();
        self.left_previews = left
            .map(|(project, mut previews)| {
                for preview in &mut previews {
                    moved.apply(&mut preview.source);
                }
                (moved.rebase(&project).unwrap_or(project), previews)
            })
            .collect();
    }

    pub(super) const fn saved_view(&self) -> WindowView {
        if self.prefers_agent {
            WindowView::Agent
        } else {
            WindowView::Editor
        }
    }
}

/// The overview reads the workspace, which is being updated now.
fn show_overview(overview: &Entity<Overview>, open: bool, cx: &mut App) {
    let overview = overview.clone();
    cx.defer(move |cx| overview.update(cx, |overview, cx| overview.set_shown(open, cx)));
}

impl CresoWorkspace {
    /// The project this window shows, on whichever computer it is.
    pub(crate) fn shown_project(&self) -> Option<&Path> {
        self.explorer.root_path().or(self.explorer.away.as_deref())
    }

    /// The sidebar has only tools for files.
    pub(crate) const fn shows_sidebar(&self) -> bool {
        self.config.sidebar_visible && !self.is_away()
    }

    pub(crate) fn set_overview_open(&mut self, open: bool, cx: &mut App) {
        self.navigation.overview_hidden = false;
        if self.navigation.overview_open != open {
            self.navigation.overview_open = open;
            show_overview(&self.navigation.overview, open, cx);
        }
    }

    /// Shows the overview, ready to search in it, or goes back to where the user was.
    pub(crate) fn toggle_overview(&mut self, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
        let open = !self.navigation.overview_open;
        self.set_overview_open(open, cx);
        self.mount_agent_panel(window.is_fullscreen(), cx);
        if open {
            let overview = self.navigation.overview.clone();
            overview.update(cx, |overview, cx| overview.focus(window, cx));
        } else if self.chat().places().has_chat() {
            self.focus_handle.focus(window, cx);
            self.focus_chat_prompt_if_visible(window, cx);
        } else {
            self.focus_active_editor(window, cx);
        }
        self.sync_window_session(window, cx);
        cx.notify();
    }

    /// The user hid or showed the navigation: moves the panel, and remembers it for a restart.
    pub(crate) fn keep_navigation(&mut self, window: &Window, cx: &mut WorkspaceCx<'_>) {
        self.mount_agent_panel(window.is_fullscreen(), cx);
        self.sync_window_session(window, cx);
    }

    /// Shows the overview to somebody who asked for the projects.
    pub(crate) fn open_overview(&mut self, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
        if self.navigation.overview_open {
            let overview = self.navigation.overview.clone();
            overview.update(cx, |overview, cx| overview.focus(window, cx));
        } else {
            self.toggle_overview(window, cx);
        }
    }

    /// Shows only the project at `project`, with the chat it showed last.
    pub(crate) fn focus_project(
        &mut self,
        project: &Path,
        window: &mut Window,
        cx: &mut WorkspaceCx<'_>,
    ) {
        self.want(project, Show::Project, window, cx);
    }

    /// Shows an open chat of the project at `project`. The rest of the window follows there.
    pub(crate) fn open_chat_of(
        &mut self,
        project: &Path,
        chat: &str,
        window: &mut Window,
        cx: &mut WorkspaceCx<'_>,
    ) {
        self.want(project, Show::Chat(chat.to_owned()), window, cx);
    }

    fn want(&mut self, project: &Path, show: Show, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
        let is_here = self.shown_project() == Some(project);
        // The user chose again before another project was open.
        self.stop_opening();
        self.navigation.wanted = Some(Wanted {
            project: project.to_path_buf(),
            show,
        });
        if is_here {
            self.show_wanted(window, cx);
        } else {
            self.open_chosen_project(project, window, cx);
        }
    }

    /// The project chosen as `chosen` is saved as `root`, which may be another way to write it.
    pub(super) fn want_at(&mut self, chosen: &Path, root: &Path) {
        if let Some(wanted) = &mut self.navigation.wanted
            && wanted.project == chosen
        {
            wanted.project = root.to_path_buf();
        }
    }

    /// Gives up opening a project. Its late result is dropped with the task.
    pub(super) fn stop_opening(&mut self) {
        self.navigation.wanted = None;
        if self.navigation.opening.take().is_some() {
            self.pending_project_path = None;
        }
    }

    pub(super) fn forget_wanted(&mut self) {
        self.navigation.wanted = None;
    }

    /// The window shows its project now: shows what was wanted of it.
    pub(super) fn show_wanted(&mut self, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
        let shown = self.explorer.root_path().or(self.explorer.away.as_deref());
        let wanted = &mut self.navigation.wanted;
        let Some(wanted) = wanted.take_if(|wanted| shown == Some(&*wanted.project)) else {
            return;
        };
        match wanted.show {
            Show::Project => {
                self.set_overview_open(false, cx);
                self.with_chat(cx, creso_ui_chat::Chat::make_chat_visible);
                self.mount_agent_panel(window.is_fullscreen(), cx);
                self.focus_handle.focus(window, cx);
                self.focus_chat_prompt_if_visible(window, cx);
            }
            Show::Chat(id) => self.with_chat(cx, |chat, cx| chat.open_chat(&id, window, cx)),
        }
        self.sync_window_session(window, cx);
        cx.notify();
    }

    /// The user chose what is in the middle of this window.
    pub(crate) fn choose_view(&mut self, agent: bool, window: &Window, cx: &mut WorkspaceCx<'_>) {
        self.navigation.prefers_agent = agent;
        // Otherwise the panel is drawn once for its old place.
        self.mount_agent_panel(window.is_fullscreen(), cx);
        self.sync_window_session(window, cx);
    }

    /// Shows a project of another computer. Nobody has to decide about the tabs of the
    /// one that is left any more.
    pub(crate) fn enter_away(
        &mut self,
        project: &Path,
        window: &mut Window,
        cx: &mut WorkspaceCx<'_>,
    ) {
        self.navigation.opening = None;
        self.pending_project_path = None;
        self.save_active_project_session(cx);
        self.pending_restore.tabs.clear();
        self.leave_previews();
        self.release_unsaved(cx);
        self.unsaved.project = None;
        self.unload_workspace_editor_tabs();
        self.clear_project_state();
        self.explorer.watcher = None;
        drop(self.explorer.watcher_task.take());
        drop(self.explorer.projectless_probe_task.take());
        self.explorer.history_recording = None;
        self.explorer.tree = None;
        self.explorer.remote = super::remote_project::RemoteProjectState::default();
        self.git.repo = None;
        self.git.untrusted = None;
        self.git.clear_repository();
        self.search.task = None;
        self.search.results = None;

        if !self.is_away() {
            self.navigation.before_away = Some(BeforeAway {
                agent: self.agent_fullscreen_open,
                terminal: self.terminal_open,
            });
        }
        if self.terminal_open {
            self.terminal_open = false;
            self.terminal
                .update(cx, creso_ui_terminal::TerminalView::hide);
        }
        self.agent_fullscreen_open = true;
        self.explorer.away = Some(project.to_path_buf());
        self.status.notice = None;
        self.with_chat(cx, |chat, cx| chat.show_project_chats(window, cx));
        self.show_wanted(window, cx);
        self.update_window_title(window, cx);
        self.finish_session_restore(window, cx);
        cx.notify();
    }

    /// The window shows a local project again: it looks as before.
    pub(super) fn leave_away(&mut self, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
        self.explorer.away = None;
        let Some(before) = self.navigation.before_away.take() else {
            return;
        };
        self.agent_fullscreen_open = before.agent;
        if before.terminal && !self.terminal_open {
            self.toggle_terminal(window, cx);
        }
    }

    /// Whether the window cannot go to another computer without losing sight of text: nothing
    /// brings back the unsaved tabs of a window without a project later.
    pub(super) fn has_homeless_text(&self) -> bool {
        self.shown_project().is_none() && self.tabs.documents().iter().any(Document::is_dirty)
    }

    /// Forgets what belongs to the files of the project that is left.
    pub(super) fn clear_project_state(&mut self) {
        let explorer = &mut self.explorer;
        explorer.visible_rows = super::explorer::ExplorerState::default();
        explorer.scroll = UniformListScrollHandle::new();
        explorer.expanded_dirs.clear();
        explorer.quick_open_files = std::sync::Arc::default();
        explorer.quick_open_unlisted = super::quick_open_index::UnlistedFiles::default();
        explorer.quick_open_index_task = None;
        explorer.selected_tree_paths.clear();
        explorer.selection_anchor = None;
        explorer.focused_tree_path = None;
        explorer.undo_stack.clear();
        explorer.redo_stack.clear();
        self.symbols = crate::symbol_navigation::SymbolIndexState::default();
        self.git.clear_active_diff();
        self.git.pending_discard = None;
    }

    /// Remembers the previews of files: they are no files themselves, so no session has them.
    pub(super) fn leave_previews(&mut self) {
        let Some(root) = self.explorer.root_path().map(Path::to_path_buf) else {
            return;
        };
        let panes = self.layout.all_pane_ids().into_iter();
        let panes = panes.filter_map(|pane| self.layout.pane(pane));
        let previews = panes.flat_map(|pane| {
            pane.tabs.iter().filter_map(|tab| {
                let preview = self.markdown_previews.get(tab)?;
                // A preview of its own text has no file.
                let source = self.tabs.document(preview.source_id)?.path()?;
                Some(LeftPreview {
                    source: source.to_path_buf(),
                    is_active: pane.active_doc == Some(*tab),
                })
            })
        });
        let previews: Vec<_> = previews.collect();
        if previews.is_empty() {
            self.navigation.left_previews.remove(&root);
        } else {
            self.navigation.left_previews.insert(root, previews);
        }
    }

    /// Opens the previews the window had when it left its project, once their files are open.
    pub(super) fn restore_previews(&mut self, window: &mut Window, cx: &mut WorkspaceCx<'_>) {
        let root = self.explorer.root_path();
        let Some(previews) = root.and_then(|root| self.navigation.left_previews.remove(root))
        else {
            return;
        };
        let focused = self.layout.focused_pane();
        for LeftPreview { source, is_active } in previews {
            let Some(source) = self.tabs.document_id_for_path(&source) else {
                continue;
            };
            let panes = self.layout.all_pane_ids().into_iter();
            let pane = panes.filter_map(|id| Some((id, self.layout.pane(id)?)));
            let Some((pane, shown)) = pane
                .filter(|(_, pane)| pane.contains(source))
                .map(|(id, pane)| (id, pane.active_doc))
                .next()
            else {
                continue;
            };
            let Some(preview) = self.markdown_preview_action(pane, source) else {
                continue;
            };
            self.on_open_markdown_preview(&preview, window, cx);
            if !is_active && let Some(shown) = shown {
                self.select_tab_in_pane(pane, shown, window, cx);
            }
        }
        let shown = self.layout.pane(focused).and_then(|pane| pane.active_doc);
        if let Some(shown) = shown {
            self.select_tab_in_pane(focused, shown, window, cx);
        }
    }

    /// Goes to another computer, unless the window has text it would lose sight of. Then another
    /// window does.
    pub(super) fn enter_away_soon(
        &mut self,
        project: &Path,
        window: &Window,
        cx: &mut WorkspaceCx<'_>,
    ) {
        let project = project.to_path_buf();
        if self.has_homeless_text() {
            self.navigation.wanted = None;
            cx.defer(move |cx| crate::app_state::open_project_in_new_window(project, cx));
            return;
        }
        // Until then the window shows neither project half.
        self.navigation.opening = None;
        self.pending_project_path = None;
        cx.defer_in(window, move |ws, window, cx| {
            ws.enter_away(&project, window, cx);
        });
    }
}

/// Whether tabs that were loaded for the project `loaded_for` still belong into a window that shows
/// `shown` by now. Without a project, they come along into the one that opens here. A project of
/// another computer has no place for them.
pub(super) fn still_wanted(loaded_for: Option<&Path>, shown: Option<&Path>) -> bool {
    loaded_for.map_or_else(
        || !shown.is_some_and(creso_chats_client::away::is_away),
        |project| shown == Some(project),
    )
}

#[cfg(test)]
mod tests;
