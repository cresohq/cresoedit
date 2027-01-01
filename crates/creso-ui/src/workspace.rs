//! Primary GPUI workspace: projects, tree, search, Git, splits, terminal, Quick Open, config.
mod actions;
mod autosave;
mod away;
mod bootstrap;
mod canonical_paths;
mod config;
pub(crate) mod documents;
mod editor;
mod editor_commands;
pub(crate) mod editor_context_menu;
pub(crate) mod editor_spacers;
pub(crate) mod editor_sync;
mod editorconfig;
mod encoding_menu;
mod keyboard;
pub(crate) mod language_prompt;
mod launch_files;
mod preferences;
pub(crate) mod render_cx;
mod session;
mod state;
mod status_bar;
pub(crate) use editor::EditorSlot;
pub(crate) use explorer::ExplorerListing;
mod explorer;
pub(crate) mod extensions;
pub(crate) use extensions::command_menus::matching_addon_commands;
pub(crate) use extensions::pages as extension_pages;
pub(crate) use extensions::settings_sync::{
    installed as installed_addons, page_entries as extension_settings_entries,
    project_key as extension_settings_root, push_extension as push_extension_settings,
};
pub(crate) use extensions::views::tree::render_extension_view_panel;
pub(crate) mod commit_message;
pub(crate) mod custom_editor;
mod external_probe;
mod external_terminal;
pub(crate) mod focus_fallback;
pub(crate) mod fold_commands;
pub(crate) mod folder_move;
pub(crate) mod formatting;
mod git_commit_history;
mod git_diff;
mod git_image_diff;
pub(crate) mod git_ops;
pub(crate) mod git_pending_commit;
pub(crate) mod git_profiles;
mod git_queue;
mod git_remote;
mod git_selection;
mod git_submodules;
mod git_worktree;
mod image_viewer;
pub(crate) mod input_history;
pub(crate) mod leaving_agents;
mod lifecycle;
mod listener;
pub(crate) use lifecycle::StartupNotice;
pub(crate) use listener::workspace_listener;
#[cfg(test)]
pub(crate) use session::editor_state;
pub(crate) mod markdown_preview;
pub(crate) mod merge_conflicts;
mod modals;
mod mono_width;
pub(crate) mod navigation;
mod path_clipboard;
mod project;
#[cfg(test)]
pub(crate) use project::watch::hooks as watch_hooks;
mod project_focus;
pub(crate) mod projectless_probe;
pub(crate) mod pull_requests;
pub(crate) mod quick_open_index;
mod read_failure;
pub(crate) mod remote_project;
mod render;
mod search;
pub(crate) mod search_history;
mod select_all_occurrences;
mod selection_occurrences;
pub(crate) mod sidebar;
pub(crate) mod support_file;
mod tab_selection;
mod toasts;
mod unsaved;
pub(crate) mod video_view;

pub(crate) use image_viewer::{ImageViewMode, ImageViewerState};
pub(crate) use tab_selection::TabBarUiState;
pub(crate) use unsaved::plan::LeaveReason;

use std::collections::HashMap;
use std::path::PathBuf;

use creso_core::{AppConfig, AppMetadata, DocumentId, SplitTree, TabManager};
use creso_kit::component::ActiveTheme;
use creso_kit::component::input::InputState;
use creso_kit::{
    App, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, WindowId,
};
use creso_projects::FsSnapshot;

use crate::chat_host::ChatWiring;
use crate::git_panel::SidebarTab;
use crate::icon_pack_registry::IconPackRegistry;
use crate::terminal_panel::TerminalView;
use creso_ui_chat::AgentPanelView;
pub(crate) use search::ProjectSearchInputs;
use state::{ExplorerWorkspaceState, GitWorkspaceState, ModalWorkspaceState, SearchWorkspaceState};

/// Keeps the retained views that render from pushed models (status bar, sidebar frame) in sync
/// with every workspace notification, starting after mount.
fn install_view_syncs(
    subscriptions: &mut Vec<creso_kit::Subscription>,
    window: &creso_kit::Window,
    cx: &mut creso_kit::Context<'_, CresoWorkspace>,
) {
    status_bar::WorkspaceStatus::install(subscriptions, window, cx);
    sidebar::SidebarView::install(subscriptions, window, cx);
    subscriptions.push(cx.observe_self(language_prompt::install_missing));
}

const MAX_PROJECT_SEARCH_HITS: usize = 200; // project search sidebar cap

/// Severity of transient feedback shown in the status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusLevel {
    Info,
    Error,
    Crash,
    /// The last run had to close because the connection to the display ended.
    DisplayLost,
    /// Part or all of `config.toml` was not used at launch; offers to open the file.
    Config,
    /// A binary file (or a PDF) could not open as text and no extension editor takes it; links
    /// to the extension that would open it.
    BinaryHint(custom_editor::binary::HintExtension),
    /// Format Document stopped because the language extension is missing; links to it in
    /// Settings → Languages.
    LanguageHint(creso_core::LanguageId),
}

/// Transient feedback banner rendered inside the bottom status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StatusNotice {
    level: StatusLevel,
    message: String,
}

/// Kind of inline filesystem prompt shown inside the Explorer sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExplorerPromptKind {
    NewFile,
    NewDirectory,
    Rename,
}

/// Inline Explorer input state for creating or renaming files and folders.
pub(crate) struct ExplorerPrompt {
    pub(crate) kind: ExplorerPromptKind,
    pub(crate) target_path: PathBuf,
    pub(crate) input: Entity<InputState>,
    _subscription: Subscription,
}
/// Maximum number of reversible sidebar filesystem operations kept in history.
const MAX_SIDEBAR_UNDO_HISTORY: usize = 50;

/// A reversible filesystem operation performed inside the Explorer sidebar.
#[derive(Debug, Clone)]
enum SidebarUndoOp {
    /// Files or folders renamed or moved from `.0` to `.1`.
    Moved(Vec<(PathBuf, PathBuf)>),
    /// Files or folders created, pasted, or duplicated at these paths.
    Created(Vec<PathBuf>),
    /// Files or folders deleted whose contents were captured before removal.
    Deleted(Vec<FsSnapshot>),
}
/// Root CresoEdit workspace view managing projects, search, Git, split editors, terminal, and settings.
pub(crate) struct CresoWorkspace {
    installed_languages: HashMap<&'static str, crate::language_addons::InstalledLanguage>,
    pub(crate) window_id: WindowId,
    pub(crate) metadata: AppMetadata,
    pub(crate) config: AppConfig,
    pub(crate) icon_packs: std::sync::Arc<IconPackRegistry>,
    _window_subscriptions: Vec<Subscription>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) tabs: TabManager,
    pub(crate) editors: HashMap<DocumentId, EditorSlot>,
    pub(crate) image_viewers: HashMap<DocumentId, ImageViewerState>,
    pub(crate) markdown_previews: HashMap<DocumentId, markdown_preview::MarkdownPreview>,
    preview_request: u64,
    /// Saves still writing to disk, and those that must run again after them.
    saves: autosave::SaveState,
    /// Backups of the unsaved tabs (quit, closed window, crash).
    unsaved: unsaved::UnsavedTracker,
    pub(crate) layout: SplitTree,
    pub(crate) sidebar_view: Entity<sidebar::SidebarView>,
    pub(crate) terminal_open: bool,
    pub(crate) terminal: Entity<TerminalView>,
    pub(crate) agent_fullscreen_open: bool,
    /// Which project the window shows, and what its navigation shows of it.
    pub(crate) navigation: project_focus::WindowNavigation,
    pub(crate) chat_wiring: ChatWiring,
    pub(crate) agent_panel: Entity<AgentPanelView>,
    pub(crate) status: status_bar::WorkspaceStatus,
    pub(crate) modal: ModalWorkspaceState,
    pub(crate) explorer: ExplorerWorkspaceState,
    pub(crate) search: SearchWorkspaceState,
    pub(crate) git: GitWorkspaceState,
    pub(crate) tab_bar: TabBarUiState,
    pending_project_path: Option<PathBuf>,
    /// Tabs of the last session while they are still opening, and launch files that wait for them.
    pending_restore: launch_files::PendingRestore,
    pub(crate) symbols: crate::symbol_navigation::SymbolIndexState,
    pub(crate) sidebar_tab: SidebarTab,
    pub(crate) extensions: extensions::ExtensionSidebar,
}

impl Focusable for CresoWorkspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CresoWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("CresoWorkspace");
        away::keep_chat_in_front(self);
        if self.terminal_open {
            cx.defer_in(window, |workspace, window, cx| {
                workspace.sync_terminal_grid_size(window, cx);
            });
        }
        self.flush_pending_ai_commit_message(window, cx);
        self.sync_pane_views(cx);
        video_view::release_retired(cx);
        if !cx.has_active_drag() && self.tab_bar.drag_hover.is_some() {
            self.tab_bar.drag_hover = None;
            // Panes are retained views: they only redraw (dropping the overlay) when notified.
            cx.notify();
        }

        let bg_canvas = cx.theme().background;
        let text_primary = cx.theme().foreground;

        let is_fullscreen = window.is_fullscreen();
        let mut root = self
            .render_workspace_root(cx)
            .flex()
            .flex_col()
            .size_full()
            .bg(bg_canvas)
            .text_color(text_primary)
            .child(self.render_main_horizontal_area(is_fullscreen, cx))
            .child(
                self.status.view.clone().cached(
                    creso_kit::StyleRefinement::default()
                        .h(creso_kit::rems(1.75))
                        .w_full()
                        .flex_shrink_0(),
                ),
            );

        if let Some(modal) = self.render_active_modal(window, cx) {
            root = root.child(modal);
        }

        root = root.children(
            self.chat()
                .render_agent_option_picker_overlay(&self.chat_render_cx(cx)),
        );

        root = root.children(self.render_buttons_above_modal(cx));

        if let Some(stack) = self.render_corner_toasts(cx) {
            root = root.child(stack);
        }

        root
    }
}
