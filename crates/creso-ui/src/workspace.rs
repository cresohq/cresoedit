//! Primary GPUI workspace view: projects, file tree, full-text search, Git, multi-pane split
//! editors, integrated PTY terminal, Spotlight Quick Open, and live configuration.
mod actions;
mod documents;
mod extensions;
mod formatting;
mod git_diff;
mod git_ops;
mod git_profiles;
mod git_selection;
mod git_worktree;
mod lifecycle;
pub(crate) mod markdown_preview;
mod modals;
mod project;
mod render;
mod search;
mod sidebar;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use creso_core::language_addons::AddonSpec;
use creso_core::{
    AppConfig, AppMetadata, Document, DocumentId, ImageToolbarPosition, LanguageId, MoveDirection,
    SplitTree, TabManager, UI_SCALE_STEP, WindowSession, compute_minimal_edit, cut_line,
    duplicate_lines, move_lines,
};
use creso_git::{BranchInfo, CommitNode, GitIdentity, GitRepo, RepoSummary, StashEntry};
use creso_projects::{FsSnapshot, ProjectIndex, ProjectWatcher, TextSearchResult};
use gpui_kit::component::diff::DiffMode;
use gpui_kit::component::input::{
    EditorState, GutterDecorationCollection, InputEvent, InputState, Redo, Undo,
};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::{ActiveTheme, Theme};
use gpui_kit::{
    App, AppContext, ClipboardItem, Context, Entity, EntityInputHandler as _, FocusHandle,
    Focusable, IntoElement, KeyDownEvent, ParentElement, Pixels, Point, Render, ScrollHandle,
    Styled, Subscription, Task, Window, WindowId, px,
};
use tracing::warn;

use crate::actions::{
    CloseTab, DismissModal, DuplicateLineDown, DuplicateLineUp, FocusProjectSearch,
    ImageToolbarBottom, ImageToolbarTop, MoveLineDown, MoveLineUp, NewTab, NextTab,
    OpenBranchSwitcher, OpenSettings, PrevTab, QuickOpen, SHORTCUT_SPECS, SaveFile, SaveFileAs,
    ToggleAutosave, ToggleGitPanel, TogglePreviewTabs, ToggleProjectManager, ToggleSidebar,
    ToggleSidebarPosition, ToggleSoftWrap, ToggleSplitEditor, ToggleTabCloseButton, ToggleTabIcons,
    ToggleTerminal, ToggleTheme, ZoomIn, ZoomOut, ZoomReset, format_shortcut_display,
};
use crate::agent_panel::AgentPanelState;
use crate::app_state::{self, AppState, SharedAgentProfiles};
use crate::git_panel::{
    ActiveDiffView, AiCommitGenState, GitChangeKey, GitOperationStatus, GitPanelSection,
    PendingDiscard, SidebarTab,
};
use crate::icon_pack_registry::IconPackRegistry;
use crate::language_addons::LanguageAddons;
use crate::modals::ActiveModal;
use crate::settings_modal::{SettingsCategory, SettingsModalState};
use crate::split_view::DragHoverTarget;
use crate::terminal_panel::TerminalPanelState;
use crate::theme::{ThemeCatalog, pack_directory};
/// Maximum matches displayed in the project-wide search sidebar.
const MAX_PROJECT_SEARCH_HITS: usize = 200;
/// Base root `rem` size in logical pixels at 100% UI scale.
const BASE_REM_SIZE_PX: f32 = 16.0;
/// Severity of transient feedback shown in the status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusLevel {
    Info,
    Error,
}

/// Transient feedback banner rendered inside the bottom status bar.
#[derive(Debug, Clone)]
struct StatusNotice {
    level: StatusLevel,
    message: String,
}
/// GPUI editor entity, cached Git HEAD snapshot, and live gutter collection for one [`Document`].
pub(crate) struct EditorSlot {
    pub(crate) state: Entity<EditorState>,
    pub(crate) find: Option<crate::file_find::FileFind>,
    formatting: bool,
    git_gutter: GutterDecorationCollection,
    head_text: Option<String>,
    pub(crate) color_previews: Vec<creso_extensions::color_api::ColorMatch>,
    pub(crate) color_preview_task: Option<gpui_kit::Task<()>>,
    pub(crate) revision: u64,
    completion_dismiss: crate::completion::CompletionDismissGuard,
    _subscription: Subscription,
    _color_observe: Subscription,
    _completion_dismiss_observe: Subscription,
}
/// Whether an image/SVG tab shows the visual preview or editable source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ImageViewMode {
    #[default]
    Preview,
    Code,
}
/// Per-document zoom / mode state for the image preview pane.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ImageViewerState {
    pub(crate) mode: ImageViewMode,
    /// Multiplier relative to the pane fit size (`1.0` = fill pane with contain).
    pub(crate) zoom: f32,
}

impl Default for ImageViewerState {
    fn default() -> Self {
        Self {
            mode: ImageViewMode::Preview,
            zoom: 1.0,
        }
    }
}

impl ImageViewerState {
    const MIN_ZOOM: f32 = 0.25;
    const MAX_ZOOM: f32 = 8.0;
    pub(crate) const ZOOM_STEP: f32 = 0.25;

    const fn clamp_zoom(zoom: f32) -> f32 {
        if !zoom.is_finite() {
            return 1.0;
        }
        zoom.clamp(Self::MIN_ZOOM, Self::MAX_ZOOM)
    }

    pub(crate) fn zoom_in(&mut self) {
        self.zoom = Self::clamp_zoom(self.zoom + Self::ZOOM_STEP);
    }

    pub(crate) fn zoom_out(&mut self) {
        self.zoom = Self::clamp_zoom(self.zoom - Self::ZOOM_STEP);
    }

    /// Applies a signed zoom change (`positive` = zoom in) from scroll / pinch input.
    pub(crate) fn adjust_zoom(&mut self, delta: f32) {
        if !delta.is_finite() || delta == 0.0 {
            return;
        }
        self.zoom = Self::clamp_zoom(self.zoom + delta);
    }

    pub(crate) const fn reset_zoom(&mut self) {
        self.zoom = 1.0;
    }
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
    installed_languages: HashMap<&'static str, String>,
    pub(crate) window_id: WindowId,
    pub(crate) metadata: AppMetadata,
    pub(crate) config: AppConfig,
    pub(crate) icon_packs: IconPackRegistry,
    _window_subscriptions: Vec<Subscription>,
    focus_handle: FocusHandle,
    pub(crate) sidebar_focus_handle: FocusHandle,
    pub(crate) sidebar_scroll: ScrollHandle,
    pub(crate) tabs: TabManager,
    pub(crate) editors: HashMap<DocumentId, EditorSlot>,
    pub(crate) image_viewers: HashMap<DocumentId, ImageViewerState>,
    pub(crate) markdown_previews: HashMap<DocumentId, DocumentId>,
    preview_request: u64,
    saving_docs: HashSet<DocumentId>,
    resave_needed: HashSet<DocumentId>,
    pub(crate) layout: SplitTree,
    pub(crate) drag_hover: Option<DragHoverTarget>,
    pub(crate) terminal_open: bool,
    pub(crate) terminal: TerminalPanelState,
    pub(crate) agents: AgentPanelState,
    status: Option<StatusNotice>,
    pending_close: Option<DocumentId>,
    pending_project_path: Option<PathBuf>,
    pending_restore_files: Vec<PathBuf>,
    pending_restore_active: Option<PathBuf>,
    pub(crate) project_index: Option<ProjectIndex>,
    pub(crate) expanded_dirs: HashSet<PathBuf>,
    pub(crate) selected_tree_paths: HashSet<PathBuf>,
    pub(crate) selection_anchor: Option<PathBuf>,
    pub(crate) focused_tree_path: Option<PathBuf>,
    file_clipboard: Vec<PathBuf>,
    sidebar_undo_stack: Vec<SidebarUndoOp>,
    sidebar_redo_stack: Vec<SidebarUndoOp>,
    watcher: Option<ProjectWatcher>,
    watcher_task: Option<Task<()>>,
    pub(crate) sidebar_tab: SidebarTab,
    extensions: extensions::ExtensionSidebar,
    pub(crate) project_search_inputs: ProjectSearchInputs,
    project_search_task: Option<Task<()>>,
    pub(crate) project_filter_input: Entity<InputState>,
    _project_filter_sub: Subscription,
    pub(crate) search_case_sensitive: bool,
    pub(crate) search_respect_gitignore: bool,
    pub(crate) search_results: Option<Result<TextSearchResult, String>>,
    pub(crate) git_repo: Option<GitRepo>,
    pub(crate) git_summary: Option<RepoSummary>,
    pub(crate) git_branches: Vec<BranchInfo>,
    pub(crate) git_worktree: git_worktree::GitWorktreeState,
    pub(crate) git_operation_status: Option<GitOperationStatus>,
    pub(crate) git_identity: Option<GitIdentity>,
    pub(crate) git_history: Vec<CommitNode>,
    pub(crate) git_stashes: Vec<StashEntry>,
    pub(crate) git_panel_section: GitPanelSection,
    pub(crate) git_commit_input: Entity<InputState>,
    /// Tracks the background AI commit-message request (idle / collecting / agent turn).
    pub(crate) ai_commit_gen: AiCommitGenState,
    pub(crate) pending_ai_commit_text: Option<String>,
    pub(crate) active_diff: Option<ActiveDiffView>,
    pub(crate) pending_discard: Option<PendingDiscard>,
    pub(crate) git_selected: HashSet<GitChangeKey>,
    pub(crate) git_selection_anchor: Option<GitChangeKey>,
    diff_mode: DiffMode,
    pub(crate) active_modal: Option<ActiveModal>,
    pub(crate) explorer_prompt: Option<ExplorerPrompt>,
    pub(crate) pending_delete: Vec<PathBuf>,
}

impl Focusable for CresoWorkspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Computes the byte length of the filename stem (before the last `.` extension) so inline rename
/// pre-selects the stem cleanly like macOS Finder.
fn rename_stem_byte_len(name: &str, is_dir: bool) -> usize {
    if is_dir {
        return name.len();
    }
    match name.rfind('.') {
        Some(idx) if idx > 0 => idx,
        _ => name.len(),
    }
}

pub(crate) struct ProjectSearchInputs {
    pub(crate) query: Entity<InputState>,
    pub(crate) include: Entity<InputState>,
    pub(crate) exclude: Entity<InputState>,
    _subscriptions: [Subscription; 3],
}

impl CresoWorkspace {
    /// Applies `scale` to both the global GPUI theme `font_size` (used by `Root` on every frame)
    /// and the window `rem_size`, scaling all `rem`-based text across sidebar, tabs, modals,
    /// statusbar, terminal, and editor uniformly.
    fn apply_ui_scale_live(scale: f32, window: &mut Window, cx: &mut Context<'_, Self>) {
        let rem = px(BASE_REM_SIZE_PX * scale);
        Theme::global_mut(cx).font_size = rem;
        window.set_rem_size(rem);
    }

    fn create_project_filter_input(
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> (Entity<InputState>, Subscription) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter projects…"));
        let sub = cx.subscribe_in(
            &input,
            window,
            |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    let query = state.read(cx).value().to_string();
                    if let Some(root) = app_state::project_store(cx)
                        .filter_projects(&query)
                        .first()
                        .map(|entry| entry.root_path.clone())
                    {
                        this.sidebar_tab = SidebarTab::Files;
                        this.open_project_async(&root, window, cx);
                    }
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        (input, sub)
    }

    fn initialize_appearance(
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> (AppMetadata, AppConfig, bool) {
        let (metadata, config, initial_scheme, has_saved_projects) = {
            let state = cx.global::<AppState>();
            (
                state.metadata.clone(),
                state.config.clone(),
                state.themes.scheme_config(&state.config.theme_id),
                !state.project_store.sorted_projects().is_empty(),
            )
        };
        if let Some(scheme_config) = initial_scheme {
            ThemeCatalog::apply_scheme_and_font(&scheme_config, &config, window, cx);
        }
        Self::load_icon_packs(window, cx);
        (metadata, config, has_saved_projects)
    }

    /// Creates a fresh workspace shell, applies shared settings & scale, and restores any
    /// initial project or open files specified by `initial_session`.
    pub(crate) fn new(
        initial_session: Option<&WindowSession>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let (metadata, config, has_saved_projects) = Self::initialize_appearance(window, cx);
        let window_id = window.window_handle().window_id();
        let window_subscriptions = Self::build_window_subscriptions(window, cx);
        let crash_notice = app_state::take_crash_notice(cx);

        let git_commit_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Commit message…"));
        let project_search_inputs = Self::create_search_inputs(window, cx);
        let (project_filter_input, project_filter_sub) =
            Self::create_project_filter_input(window, cx);

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        let terminal_focus = cx.focus_handle();
        let agents = AgentPanelState::new(&config, window, cx);
        let extensions = extensions::ExtensionSidebar::new(window, cx);
        Self::schedule_agents_init(window, cx);
        Self::schedule_extension_discovery(window, cx);
        Self::schedule_git_auto_refresh(window, cx);
        let (pending_project_path, pending_restore_files, pending_restore_active) =
            Self::schedule_initial_restore(initial_session, window, cx);
        let initial_sidebar_tab = if pending_project_path.is_none() && has_saved_projects {
            SidebarTab::Projects
        } else {
            SidebarTab::Files
        };

        Self {
            installed_languages: cx.global::<LanguageAddons>().installed(),
            window_id,
            metadata,
            icon_packs: IconPackRegistry::builtin(),
            _window_subscriptions: window_subscriptions,
            config,
            focus_handle,
            sidebar_focus_handle: cx.focus_handle(),
            sidebar_scroll: ScrollHandle::new(),
            tabs: TabManager::new(),
            editors: HashMap::new(),
            image_viewers: HashMap::new(),
            markdown_previews: HashMap::new(),
            preview_request: 0,
            saving_docs: HashSet::new(),
            resave_needed: HashSet::new(),
            layout: SplitTree::new(),
            drag_hover: None,
            terminal_open: false,
            terminal: TerminalPanelState::new(terminal_focus),
            agents,
            status: crash_notice.map(|message| StatusNotice {
                level: StatusLevel::Error,
                message,
            }),
            pending_close: None,
            pending_project_path,
            pending_restore_files,
            pending_restore_active,
            project_index: None,
            expanded_dirs: HashSet::new(),
            selected_tree_paths: HashSet::new(),
            selection_anchor: None,
            focused_tree_path: None,
            file_clipboard: Vec::new(),
            sidebar_undo_stack: Vec::new(),
            sidebar_redo_stack: Vec::new(),
            watcher: None,
            watcher_task: None,
            sidebar_tab: initial_sidebar_tab,
            extensions,
            project_search_inputs,
            project_search_task: None,
            project_filter_input,
            _project_filter_sub: project_filter_sub,
            search_case_sensitive: false,
            search_respect_gitignore: true,
            search_results: None,
            git_repo: None,
            git_summary: None,
            git_branches: Vec::new(),
            git_worktree: git_worktree::GitWorktreeState::default(),
            git_operation_status: None,
            git_identity: None,
            git_history: Vec::new(),
            git_stashes: Vec::new(),
            git_panel_section: GitPanelSection::default(),
            git_commit_input,
            ai_commit_gen: AiCommitGenState::Idle,
            pending_ai_commit_text: None,
            active_diff: None,
            pending_discard: None,
            git_selected: HashSet::new(),
            git_selection_anchor: None,
            diff_mode: DiffMode::Unified,
            active_modal: None,
            explorer_prompt: None,
            pending_delete: Vec::new(),
        }
    }

    fn build_window_subscriptions(
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Vec<Subscription> {
        let mut window_subscriptions = Self::register_window_lifecycle_hooks(window, cx);
        window_subscriptions.push(cx.observe_global::<LanguageAddons>(Self::sync_language_addons));
        window_subscriptions
            .push(cx.observe_global::<crate::speech_models::SpeechModels>(|_this, cx| cx.notify()));
        window_subscriptions
            .push(cx.observe_global::<crate::tts_models::TtsModels>(|_this, cx| cx.notify()));
        window_subscriptions
            .push(cx.observe_global::<crate::tts_player::TtsPlayer>(|_this, cx| cx.notify()));
        window_subscriptions
            .push(cx.observe_global::<SharedAgentProfiles>(Self::sync_shared_agent_profiles));
        #[cfg(target_os = "macos")]
        window_subscriptions.push(
            cx.observe_global::<crate::updater::UpdateState>(|_this, cx| {
                cx.notify();
            }),
        );
        window_subscriptions
    }

    fn schedule_agents_init(window: &Window, cx: &Context<'_, Self>) {
        cx.spawn_in(window, async move |weak, cx| {
            let _ = weak.update_in(cx, |this, window, cx| {
                this.init_agents_background(window, cx);
            });
        })
        .detach();
    }

    /// Returns the active [`Document`] inside the currently focused split pane.
    pub(crate) fn active_focused_document(&self) -> Option<&Document> {
        self.layout
            .active_document()
            .and_then(|id| self.tabs.document(id))
            .or_else(|| self.tabs.active_document())
    }

    /// Returns the active [`DocumentId`] inside the currently focused split pane.
    pub(crate) fn active_focused_doc_id(&self) -> Option<DocumentId> {
        self.layout
            .active_document()
            .or_else(|| self.tabs.active_document().map(Document::id))
    }

    pub(crate) fn active_project_name(&self, cx: &App) -> Option<String> {
        let root = self.project_index.as_ref()?.root_path.as_path();
        if let Some(saved) = app_state::project_store(cx).get(root) {
            return Some(saved.name.clone());
        }
        root.file_name()
            .and_then(|n| n.to_str())
            .map(ToOwned::to_owned)
    }

    fn open_file_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for pane_id in self.layout.all_pane_ids() {
            if let Some(pane) = self.layout.pane(pane_id) {
                for doc_id in &pane.tabs {
                    if let Some(path) = self
                        .tabs
                        .document(*doc_id)
                        .and_then(Document::path)
                        .map(Path::to_path_buf)
                        && !paths.contains(&path)
                    {
                        paths.push(path);
                    }
                }
            }
        }
        paths
    }

    pub(crate) fn active_project_session_parts(
        &self,
    ) -> Option<(PathBuf, Vec<PathBuf>, Vec<PathBuf>)> {
        let root = self.project_index.as_ref()?.root_path.clone();
        let open_files = self.open_file_paths();
        let expanded: Vec<PathBuf> = self.expanded_dirs.iter().cloned().collect();
        Some((root, open_files, expanded))
    }

    pub(crate) fn snapshot_window_session(&self, window: &Window, cx: &App) -> WindowSession {
        let project_path = self
            .project_index
            .as_ref()
            .map(|idx| idx.root_path.clone())
            .or_else(|| self.pending_project_path.clone());
        let open_files =
            if self.tabs.documents().is_empty() && !self.pending_restore_files.is_empty() {
                self.pending_restore_files.clone()
            } else {
                self.open_file_paths()
            };
        let active_file = self
            .active_focused_document()
            .and_then(Document::path)
            .map(Path::to_path_buf)
            .or_else(|| {
                if self.tabs.documents().is_empty() {
                    self.pending_restore_active.clone()
                } else {
                    None
                }
            });
        let geometry = Some(app_state::capture_window_geometry(window, cx));
        WindowSession {
            project_path,
            open_files,
            active_file,
            geometry,
        }
    }

    fn sync_window_session(&self, window: &Window, cx: &mut Context<'_, Self>) {
        let snapshot = self.snapshot_window_session(window, cx);
        app_state::update_window_snapshot(self.window_id, snapshot, cx);
    }

    /// Returns whether the unsaved indicator dot should be shown for `doc`.
    ///
    /// Suppressed for disk-backed files while instant autosave is enabled so the dot does not
    /// flicker on every keystroke while the background save is in flight.
    pub(crate) fn show_dirty_indicator(&self, doc: &Document) -> bool {
        doc.is_dirty() && !(self.config.autosave && doc.path().is_some())
    }

    fn update_window_title(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let context = match (self.active_project_name(cx), self.active_focused_document()) {
            (Some(project), Some(doc)) => {
                let marker = if self.show_dirty_indicator(doc) {
                    "● "
                } else {
                    ""
                };
                Some(format!("{marker}{} — {project}", doc.display_name()))
            }
            (Some(project), None) => Some(project),
            (None, Some(doc)) => {
                let marker = if self.show_dirty_indicator(doc) {
                    "● "
                } else {
                    ""
                };
                Some(format!("{marker}{}", doc.display_name()))
            }
            (None, None) => None,
        };
        window.set_window_title(&self.metadata.window_title(context.as_deref()));
        self.sync_window_session(window, cx);
    }

    pub(crate) fn persist_config_async(&self, cx: &mut Context<'_, Self>) {
        app_state::update_and_persist_config(self.window_id, self.config.clone(), cx);
    }

    fn load_icon_packs(window: &Window, cx: &Context<'_, Self>) {
        cx.spawn_in(window, async |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async { IconPackRegistry::load_user_packs(&pack_directory("icon-packs")) })
                .await;
            match loaded {
                Ok(packs) => {
                    let _ = this.update(cx, |ws, cx| {
                        ws.icon_packs = packs;
                        cx.notify();
                    });
                }
                Err(err) => {
                    warn!(?err, "Could not load user icon packs");
                    let _ = this.update(cx, |ws, cx| {
                        ws.set_error(format!("Could not load icon packs: {err}"));
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn effective_soft_wrap_for_doc(&self, doc_id: DocumentId) -> bool {
        self.tabs
            .document(doc_id)
            .map_or(self.config.soft_wrap, |doc| {
                self.config.effective_soft_wrap(doc.path(), doc.language())
            })
    }

    fn sync_editor_path_settings(
        &self,
        doc_id: DocumentId,
        previous_language: LanguageId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let (Some(doc), Some(slot)) = (self.tabs.document(doc_id), self.editors.get(&doc_id))
        else {
            return;
        };
        let syntax = self.editor_syntax_key(doc.language());
        let previous_syntax = self.editor_syntax_key(previous_language);
        let wrap = self.effective_soft_wrap_for_doc(doc_id);
        slot.state.update(cx, |editor, cx| {
            // GPUI rebuilds the highlighter even when given the same syntax key.
            if syntax != previous_syntax {
                editor.set_highlighter(syntax, cx);
            }
            editor.set_soft_wrap(wrap, window, cx);
        });
    }

    fn editor_syntax_key(&self, language: LanguageId) -> &'static str {
        if !self.language_installed(language) {
            return LanguageId::PlainText.syntax_key();
        }
        language.syntax_key()
    }

    fn language_installed(&self, language: LanguageId) -> bool {
        AddonSpec::for_language(language)
            .is_none_or(|spec| self.installed_languages.contains_key(spec.id))
    }

    fn sync_language_addons(&mut self, cx: &mut Context<'_, Self>) {
        let installed = cx.global::<LanguageAddons>().installed();
        if self.installed_languages != installed {
            let previous = std::mem::replace(&mut self.installed_languages, installed);
            for doc in self.tabs.documents() {
                let language = doc.language();
                if let Some(spec) = AddonSpec::for_language(language)
                    && previous.get(spec.id) != self.installed_languages.get(spec.id)
                    && let Some(slot) = self.editors.get(&doc.id())
                {
                    let syntax = self.editor_syntax_key(language);
                    slot.state.update(cx, |editor, cx| {
                        editor.set_highlighter(syntax, cx);
                    });
                }
            }
        }
        cx.notify();
    }

    fn sync_all_editor_soft_wrap(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        for (&doc_id, slot) in &self.editors {
            let wrap = self.effective_soft_wrap_for_doc(doc_id);
            slot.state
                .update(cx, |ed, cx| ed.set_soft_wrap(wrap, window, cx));
        }
    }

    fn reapply_keybindings(&self, cx: &mut Context<'_, Self>) {
        app_state::reapply_keybindings(&self.config.keybindings, cx);
    }

    pub(crate) fn sync_shared_config(
        &mut self,
        next: AppConfig,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.config = next;
        window.set_rem_size(px(BASE_REM_SIZE_PX * self.config.ui_scale));
        self.sync_all_editor_soft_wrap(window, cx);
        self.sync_terminal_grid_size(window);
        for id in self.editors.keys().copied() {
            self.recompute_editor_gutter_in_memory(id, cx);
        }
        cx.notify();
    }

    fn apply_config_live(
        &mut self,
        next: AppConfig,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.config = next;
        self.sync_all_editor_soft_wrap(window, cx);
        self.reapply_keybindings(cx);
        self.sync_terminal_grid_size(window);
        self.refresh_appearance(window, cx);
        self.persist_config_async(cx);
    }

    pub(crate) fn active_theme_id(&self) -> &str {
        if let Some(ActiveModal::ThemePicker {
            selected: Some(id), ..
        }) = &self.active_modal
        {
            return id;
        }
        &self.config.theme_id
    }

    pub(crate) fn refresh_appearance(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(scheme_config) = app_state::themes(cx).scheme_config(self.active_theme_id()) {
            ThemeCatalog::apply_scheme_and_font(&scheme_config, &self.config, window, cx);
        }
        for id in self.editors.keys().copied() {
            self.recompute_editor_gutter_in_memory(id, cx);
        }
        cx.notify();
    }

    pub(crate) fn open_settings_modal(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.cancel_theme_preview(window, cx);
        let initial_exts = self.config.format_soft_wrap_extensions();
        let wrap_extensions_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("md, txt")
                .default_value(initial_exts)
        });
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings…"));

        let wrap_sub = cx.subscribe_in(
            &wrap_extensions_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                    let raw = state.read(cx).value().to_string();
                    this.config.soft_wrap_extensions = AppConfig::parse_soft_wrap_extensions(&raw);
                    this.sync_all_editor_soft_wrap(window, cx);
                    this.persist_config_async(cx);
                    cx.notify();
                }
            },
        );
        let search_sub = cx.subscribe_in(
            &search_input,
            window,
            |_this, _, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        let shortcut_search_sub = Self::intercept_settings_search(cx);

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        self.active_modal = Some(ActiveModal::Settings(SettingsModalState {
            category: SettingsCategory::Appearance,
            focus_handle,
            search_input,
            wrap_extensions_input,
            recording_action: None,
            _subscriptions: vec![wrap_sub, search_sub, shortcut_search_sub],
        }));
        cx.notify();
    }

    pub(crate) fn set_settings_category(
        &mut self,
        category: SettingsCategory,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let search = if let Some(ActiveModal::Settings(state)) = &mut self.active_modal {
            state.category = category;
            state.recording_action = None;
            Some(state.search_input.clone())
        } else {
            None
        };
        if let Some(search) = search {
            search.update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }

    pub(crate) fn begin_recording_shortcut(
        &mut self,
        action_id: &'static str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(ActiveModal::Settings(state)) = &mut self.active_modal {
            state.recording_action = Some(action_id);
            state.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn set_shortcut_override(
        &mut self,
        action_id: &'static str,
        binding: &str,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let default_key = SHORTCUT_SPECS
            .iter()
            .find(|spec| spec.id == action_id)
            .map_or("", |spec| spec.default_key);

        if binding == default_key {
            self.config.keybindings.remove(action_id);
        } else {
            self.config
                .keybindings
                .insert(action_id.to_owned(), binding.to_owned());
        }
        self.reapply_keybindings(cx);
        self.persist_config_async(cx);
        let display = format_shortcut_display(binding);
        self.set_info(format!("Shortcut updated: {display}"));
        cx.notify();
    }

    pub(crate) fn reset_shortcut_override(
        &mut self,
        action_id: &'static str,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.keybindings.remove(action_id).is_some() {
            self.reapply_keybindings(cx);
            self.persist_config_async(cx);
            self.set_info("Shortcut reset to default");
            cx.notify();
        }
    }

    pub(crate) fn reset_all_shortcuts(&mut self, cx: &mut Context<'_, Self>) {
        if !self.config.keybindings.is_empty() {
            self.config.keybindings.clear();
            self.reapply_keybindings(cx);
            self.persist_config_async(cx);
            self.set_info("All shortcuts reset to defaults");
            cx.notify();
        }
    }

    pub(crate) fn toggle_confirm_delete(&mut self, cx: &mut Context<'_, Self>) {
        self.config.confirm_delete = !self.config.confirm_delete;
        if !self.config.confirm_delete {
            self.pending_delete.clear();
        }
        self.persist_config_async(cx);
        self.set_info(if self.config.confirm_delete {
            "Confirm file deletion: On"
        } else {
            "Confirm file deletion: Off"
        });
        cx.notify();
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn toggle_auto_check_updates(&mut self, cx: &mut Context<'_, Self>) {
        self.config.auto_check_updates = !self.config.auto_check_updates;
        self.persist_config_async(cx);
        self.set_info(if self.config.auto_check_updates {
            "Automatic update checks: On"
        } else {
            "Automatic update checks: Off"
        });
        cx.notify();
    }

    pub(crate) fn open_settings_file(&self, window: &Window, cx: &Context<'_, Self>) {
        let config_path = AppConfig::default_config_path();
        let snapshot = self.config.clone();
        cx.spawn_in(window, async move |this, cx| {
            let ensure_res = cx
                .background_executor()
                .spawn(async move {
                    if !config_path.exists() {
                        snapshot.save_to(&config_path)?;
                    }
                    Ok::<PathBuf, creso_core::CoreError>(config_path)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| match ensure_res {
                Ok(path) => {
                    ws.active_diff = None;
                    ws.open_paths_async(vec![path], window, cx);
                    ws.set_info("Opened config.toml (save to apply changes)");
                    cx.notify();
                }
                Err(err) => {
                    ws.set_error(format!("Could not open config.toml: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn commit_theme(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(is_dark) = app_state::themes(cx)
            .get(&id)
            .map(|entry| entry.config.mode.is_dark())
        else {
            return;
        };
        if is_dark {
            self.config.last_dark_theme.clone_from(&id);
        } else {
            self.config.last_light_theme.clone_from(&id);
        }
        self.config.theme_id = id;
        self.refresh_appearance(window, cx);
        self.persist_config_async(cx);
    }

    pub(crate) fn set_tab_size(&mut self, size: usize, cx: &mut Context<'_, Self>) {
        self.config.tab_size = size.clamp(1, 16);
        self.persist_config_async(cx);
        self.set_info(format!("Tab size: {}", self.config.tab_size));
        cx.notify();
    }

    pub(crate) fn set_image_toolbar_position(
        &mut self,
        position: ImageToolbarPosition,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.image_toolbar_position = position;
        self.persist_config_async(cx);
        self.set_info(format!("Image toolbar: {}", position.display_name()));
        cx.notify();
    }

    pub(crate) fn open_image_toolbar_context_menu(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let toolbar = self.config.image_toolbar_position;
        NativeMenu::new()
            .menu_with_check(
                "Toolbar Top",
                toolbar == ImageToolbarPosition::Top,
                Box::new(ImageToolbarTop),
            )
            .menu_with_check(
                "Toolbar Bottom",
                toolbar == ImageToolbarPosition::Bottom,
                Box::new(ImageToolbarBottom),
            )
            .show(position, window, cx);
    }

    /// Shows a native right-click menu on an editor tab for tab-bar display settings.
    pub(crate) fn open_tab_context_menu(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        NativeMenu::new()
            .menu_with_check(
                "Show Tab Icons",
                self.config.show_tab_icons,
                Box::new(ToggleTabIcons),
            )
            .menu_with_check(
                "Show Close Button",
                self.config.show_tab_close_button,
                Box::new(ToggleTabCloseButton),
            )
            .menu_with_check(
                "Preview Tabs",
                self.config.preview_tabs,
                Box::new(TogglePreviewTabs),
            )
            .show(position, window, cx);
    }

    pub(crate) fn toggle_tab_icons(&mut self, cx: &mut Context<'_, Self>) {
        self.config.show_tab_icons = !self.config.show_tab_icons;
        self.persist_config_async(cx);
        cx.notify();
    }

    pub(crate) fn toggle_tab_close_button(&mut self, cx: &mut Context<'_, Self>) {
        self.config.show_tab_close_button = !self.config.show_tab_close_button;
        self.persist_config_async(cx);
        cx.notify();
    }

    pub(crate) fn toggle_tab_bar_new_button(&mut self, cx: &mut Context<'_, Self>) {
        self.config.show_tab_bar_new_button = !self.config.show_tab_bar_new_button;
        self.persist_config_async(cx);
        cx.notify();
    }

    pub(crate) fn toggle_preview_tabs(&mut self, cx: &mut Context<'_, Self>) {
        self.config.preview_tabs = !self.config.preview_tabs;
        if !self.config.preview_tabs {
            // Keep currently browsed files instead of leaving a dangling ephemeral preview.
            let mut pinned_any = false;
            for pane_id in self.layout.all_pane_ids() {
                if let Some(preview_id) = self.layout.pane(pane_id).and_then(|pane| pane.preview)
                    && self
                        .layout
                        .pane_mut(pane_id)
                        .is_some_and(|pane| pane.pin_preview(preview_id))
                {
                    pinned_any = true;
                }
            }
            if pinned_any {
                self.save_active_project_session(cx);
            }
        }
        self.persist_config_async(cx);
        self.set_info(if self.config.preview_tabs {
            "Preview tabs: On"
        } else {
            "Preview tabs: Off"
        });
        cx.notify();
    }

    pub(crate) fn adjust_ui_scale(
        &mut self,
        delta: f32,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let scale = self.config.adjust_ui_scale(delta);
        Self::apply_ui_scale_live(scale, window, cx);
        self.sync_terminal_grid_size(window);
        self.persist_config_async(cx);
        self.set_info(format!("Interface zoom: {:.0}%", scale * 100.0));
        cx.notify();
    }

    pub(crate) fn reset_ui_scale(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let scale = self.config.reset_ui_scale();
        Self::apply_ui_scale_live(scale, window, cx);
        self.sync_terminal_grid_size(window);
        self.persist_config_async(cx);
        self.set_info("Interface zoom reset to 100%");
        cx.notify();
    }

    fn schedule_autosave(
        &mut self,
        doc_id: DocumentId,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.config.autosave {
            return;
        }
        let has_path = self
            .tabs
            .document(doc_id)
            .is_some_and(|doc| doc.path().is_some() && doc.is_dirty());
        if !has_path {
            return;
        }

        // Instant autosave: persist immediately on every edit, coalescing concurrent writes
        // through `saving_docs` / `resave_needed` so no keystrokes are ever dropped or raced.
        if self.saving_docs.contains(&doc_id) {
            self.resave_needed.insert(doc_id);
        } else {
            self.save_document(doc_id, false, window, cx);
        }
    }

    // --- Editor line movement (`Option+Up` / `Option+Down`) ---

    /// Applies a line-level text rewrite via a minimal incremental UTF-16 range edit instead of
    /// `EditorState::replace_all`, preserving the editor's vertical/horizontal scroll position,
    /// folds, and incremental syntax highlighting.
    fn apply_line_edit_preserving_scroll(
        editor: &mut EditorState,
        old_text: &str,
        new_text: &str,
        selection: std::ops::Range<usize>,
        reversed: bool,
        window: &mut Window,
        cx: &mut Context<'_, EditorState>,
    ) {
        if let Some(edit) = compute_minimal_edit(old_text, new_text) {
            editor.replace_text_in_range(Some(edit.utf16_range), &edit.replacement, window, cx);
        }
        editor.set_selected_range_with_direction(selection, reversed, cx);
    }

    fn move_active_editor_lines(
        &self,
        direction: MoveDirection,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc_id) = self.active_focused_doc_id() else {
            return;
        };
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };

        slot.state.update(cx, |editor, cx| {
            let old_text = editor.value().to_string();
            let sel = editor.selected_range();
            let reversed = editor.is_selection_reversed();
            let (sel_start, sel_end) = if reversed {
                (sel.end, sel.start)
            } else {
                (sel.start, sel.end)
            };

            let Some(moved) = move_lines(&old_text, sel_start, sel_end, direction) else {
                return;
            };

            let new_reversed = moved.selection_start > moved.selection_end;
            let (lo, hi) = if new_reversed {
                (moved.selection_end, moved.selection_start)
            } else {
                (moved.selection_start, moved.selection_end)
            };
            Self::apply_line_edit_preserving_scroll(
                editor,
                &old_text,
                &moved.text,
                lo..hi,
                new_reversed,
                window,
                cx,
            );
        });
        cx.notify();
    }

    fn duplicate_active_editor_lines(
        &self,
        direction: MoveDirection,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc_id) = self.active_focused_doc_id() else {
            return;
        };
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };

        slot.state.update(cx, |editor, cx| {
            let old_text = editor.value().to_string();
            let sel = editor.selected_range();
            let reversed = editor.is_selection_reversed();
            let (sel_start, sel_end) = if reversed {
                (sel.end, sel.start)
            } else {
                (sel.start, sel.end)
            };

            let dup = duplicate_lines(&old_text, sel_start, sel_end, direction);
            let new_reversed = dup.selection_start > dup.selection_end;
            let (lo, hi) = if new_reversed {
                (dup.selection_end, dup.selection_start)
            } else {
                (dup.selection_start, dup.selection_end)
            };
            Self::apply_line_edit_preserving_scroll(
                editor,
                &old_text,
                &dup.text,
                lo..hi,
                new_reversed,
                window,
                cx,
            );
        });
        cx.notify();
    }

    /// Intercepts `Cut` (`Cmd+X` / Edit → Cut) during the capture phase on code editors.
    ///
    /// When text is selected, propagates normally to `gpui-kit`'s built-in selection cut.
    /// When nothing is selected, cuts the entire active line onto the clipboard and stops
    /// propagation so `InputState::cut` does not overwrite the clipboard with an empty string.
    pub(crate) fn capture_editor_cut(
        &self,
        doc_id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(slot) = self.editors.get(&doc_id) else {
            cx.propagate();
            return;
        };
        if !slot.state.read(cx).selected_range().is_empty() {
            cx.propagate();
            return;
        }

        let cut_text = slot.state.update(cx, |editor, cx| {
            let old_text = editor.value().to_string();
            let cursor = editor.selected_range().start;
            let result = cut_line(&old_text, cursor)?;
            Self::apply_line_edit_preserving_scroll(
                editor,
                &old_text,
                &result.text,
                result.cursor..result.cursor,
                false,
                window,
                cx,
            );
            Some(result.cut_text)
        });
        if let Some(copied) = cut_text {
            cx.write_to_clipboard(ClipboardItem::new_string(copied));
            cx.notify();
        }
    }

    // --- Document & Editor management ---

    fn cycle_active_language(&mut self, cx: &mut Context<'_, Self>) {
        let Some((doc_id, next_lang)) = self.active_focused_document().and_then(|doc| {
            if (doc.is_image() && !doc.is_svg()) || self.markdown_previews.contains_key(&doc.id()) {
                None
            } else {
                Some((doc.id(), doc.language().next()))
            }
        }) else {
            return;
        };

        if let Some(doc) = self.tabs.document_mut(doc_id) {
            doc.set_language(next_lang);
        }
        if let Some(slot) = self.editors.get(&doc_id) {
            slot.state.update(cx, |ed, cx| {
                ed.set_highlighter(self.editor_syntax_key(next_lang), cx);
            });
        }
        self.set_info(format!("Language: {}", next_lang.display_name()));
        cx.notify();
    }

    fn toggle_active_line_ending(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(doc_id) = self.active_focused_doc_id() else {
            return;
        };
        if self.markdown_previews.contains_key(&doc_id)
            || self
                .tabs
                .document(doc_id)
                .is_some_and(|doc| doc.is_image() && !doc.is_svg())
        {
            return;
        }
        if let Some(doc) = self.tabs.document_mut(doc_id) {
            doc.toggle_line_ending();
            let label = doc.line_ending().label();
            self.pin_edited_preview(doc_id, cx);
            self.set_info(format!("Changed line endings to {label}"));
            self.update_window_title(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn toggle_soft_wrap(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.soft_wrap = !self.config.soft_wrap;
        let wrap = self.config.soft_wrap;
        self.sync_all_editor_soft_wrap(window, cx);
        self.persist_config_async(cx);
        self.set_info(if wrap {
            "Soft wrap: On"
        } else {
            "Soft wrap: Off (exceptions still wrap)"
        });
        cx.notify();
    }

    pub(crate) fn toggle_autosave(&mut self, cx: &mut Context<'_, Self>) {
        self.config.autosave = !self.config.autosave;
        if self.config.autosave {
            self.config.autosave_delay_ms = 0;
        }
        self.persist_config_async(cx);
        self.set_info(if self.config.autosave {
            "Autosave: Immediate"
        } else {
            "Autosave: Off"
        });
        cx.notify();
    }

    pub(crate) fn adjust_font_size(&mut self, delta: f32, cx: &mut Context<'_, Self>) {
        let size = self.config.adjust_font_size(delta);
        self.persist_config_async(cx);
        self.set_info(format!("Font size: {size:.0} px"));
        cx.notify();
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.cancel_theme_preview(window, cx);
        let (id, fallback) = if cx.theme().is_dark() {
            (
                &self.config.last_light_theme,
                creso_core::theme::LIGHT_DEFAULT,
            )
        } else {
            (
                &self.config.last_dark_theme,
                creso_core::theme::DARK_DEFAULT,
            )
        };
        let id = app_state::themes(cx)
            .get(id)
            .filter(|s| s.config.mode.is_dark() != cx.theme().is_dark())
            .map_or(fallback, |_| id)
            .to_owned();
        self.commit_theme(id, window, cx);
    }

    // --- Action handlers ---

    fn on_new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.create_new_tab(LanguageId::Rust, window, cx);
    }

    fn on_save_file(&mut self, _: &SaveFile, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(doc_id) = self.active_focused_doc_id() {
            self.save_document(doc_id, false, window, cx);
        }
    }

    fn on_save_file_as(&mut self, _: &SaveFileAs, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(doc_id) = self.active_focused_doc_id() {
            self.prompt_save_as(doc_id, false, window, cx);
        }
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.terminal_open && self.terminal.focus_handle.is_focused(window) {
            if let Some(active_id) = self.terminal.active_tab_id {
                self.kill_terminal_tab(active_id, window, cx);
            } else {
                self.toggle_terminal(window, cx);
            }
            return;
        }
        if self.active_diff.is_some() {
            self.close_diff_view(window, cx);
            return;
        }
        let focused = self.layout.focused_pane();
        if let Some(doc_id) = self.layout.active_document() {
            self.request_close_tab_in_pane(focused, doc_id, window, cx);
        }
    }

    fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<'_, Self>) {
        let focused = self.layout.focused_pane();
        if let Some(pane) = self.layout.pane_mut(focused) {
            pane.next_tab();
            if let Some(active) = pane.active_doc {
                self.tabs.select_by_id(active);
            }
        }
        self.drop_inactive_preview_in_pane(focused);
        self.pending_close = None;
        self.active_diff = None;
        self.reveal_active_document_in_sidebar();
        self.focus_active_editor(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }

    fn on_prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<'_, Self>) {
        let focused = self.layout.focused_pane();
        if let Some(pane) = self.layout.pane_mut(focused) {
            pane.prev_tab();
            if let Some(active) = pane.active_doc {
                self.tabs.select_by_id(active);
            }
        }
        self.drop_inactive_preview_in_pane(focused);
        self.pending_close = None;
        self.active_diff = None;
        self.reveal_active_document_in_sidebar();
        self.focus_active_editor(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }

    fn on_toggle_theme(
        &mut self,
        _: &ToggleTheme,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_theme(window, cx);
    }

    fn on_toggle_soft_wrap(
        &mut self,
        _: &ToggleSoftWrap,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_soft_wrap(window, cx);
    }

    fn on_toggle_autosave(
        &mut self,
        _: &ToggleAutosave,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_autosave(cx);
    }

    fn on_toggle_split_editor(
        &mut self,
        _: &ToggleSplitEditor,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_split_editor(window, cx);
    }

    fn on_toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_sidebar(cx);
    }

    fn on_toggle_sidebar_position(
        &mut self,
        _: &ToggleSidebarPosition,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_sidebar_position(cx);
    }

    fn on_toggle_terminal(
        &mut self,
        _: &ToggleTerminal,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_terminal(window, cx);
    }

    fn on_zoom_in(&mut self, _: &ZoomIn, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.adjust_ui_scale(UI_SCALE_STEP, window, cx);
    }

    fn on_zoom_out(&mut self, _: &ZoomOut, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.adjust_ui_scale(-UI_SCALE_STEP, window, cx);
    }

    fn on_zoom_reset(&mut self, _: &ZoomReset, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.reset_ui_scale(window, cx);
    }

    fn on_open_settings(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if matches!(self.active_modal, Some(ActiveModal::Settings(_))) {
            self.dismiss_modal(window, cx);
        } else {
            self.open_settings_modal(window, cx);
        }
    }

    fn on_quick_open(&mut self, _: &QuickOpen, window: &mut Window, cx: &mut Context<'_, Self>) {
        if matches!(self.active_modal, Some(ActiveModal::QuickOpen { .. })) {
            self.dismiss_modal(window, cx);
        } else {
            self.open_quick_open(window, cx);
        }
    }

    fn on_focus_project_search(
        &mut self,
        _: &FocusProjectSearch,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.focus_project_search(window, cx);
    }

    fn on_toggle_project_manager(
        &mut self,
        _: &ToggleProjectManager,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.sidebar_visible && self.sidebar_tab == SidebarTab::Projects {
            self.sidebar_tab = SidebarTab::Files;
            self.focus_active_editor(window, cx);
            cx.notify();
        } else {
            self.open_project_manager(window, cx);
        }
    }

    fn on_toggle_git_panel(
        &mut self,
        _: &ToggleGitPanel,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.sidebar_tab == SidebarTab::Git {
            self.config.sidebar_visible = true;
            self.sidebar_tab = SidebarTab::Files;
            cx.notify();
        } else {
            self.open_git_panel(window, cx);
        }
    }

    fn on_open_branch_switcher(
        &mut self,
        _: &OpenBranchSwitcher,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if matches!(
            self.active_modal,
            Some(ActiveModal::BranchSwitcher { .. } | ActiveModal::CreateBranch(_))
        ) {
            self.dismiss_modal(window, cx);
        } else {
            self.open_branch_switcher(window, cx);
        }
    }

    fn on_dismiss_modal(
        &mut self,
        _: &DismissModal,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.agents.option_picker.take().is_some() {
            self.focus_agent_prompt_input(window, cx);
            cx.notify();
            return;
        }
        if self.active_modal.is_some()
            || self.explorer_prompt.is_some()
            || !self.pending_delete.is_empty()
            || self.pending_discard.is_some()
        {
            self.dismiss_modal(window, cx);
        } else if let Some(doc_id) = self.active_focused_doc_id()
            && self
                .editors
                .get(&doc_id)
                .is_some_and(|slot| slot.state.read(cx).search_session().is_active())
        {
            self.close_file_find(doc_id, window, cx);
        } else {
            // Fallback when Escape reaches the workspace without closing the popover
            // (e.g. focus landed on the completion list, which only emits Cancel).
            let _ = self.dismiss_active_editor_completions(cx);
        }
    }

    fn on_escape_key_down(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let no_mods = !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !event.keystroke.modifiers.platform;
        if !no_mods || !event.keystroke.key.eq_ignore_ascii_case("escape") {
            return;
        }
        if self.dismiss_active_editor_completions(cx) {
            cx.stop_propagation();
        }
    }

    fn on_move_line_up(&mut self, _: &MoveLineUp, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.move_active_editor_lines(MoveDirection::Up, window, cx);
    }

    fn on_move_line_down(
        &mut self,
        _: &MoveLineDown,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.move_active_editor_lines(MoveDirection::Down, window, cx);
    }

    fn on_duplicate_line_up(
        &mut self,
        _: &DuplicateLineUp,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.duplicate_active_editor_lines(MoveDirection::Up, window, cx);
    }

    fn on_duplicate_line_down(
        &mut self,
        _: &DuplicateLineDown,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.duplicate_active_editor_lines(MoveDirection::Down, window, cx);
    }

    fn on_workspace_undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(doc_id) = self.active_focused_doc_id()
            && let Some(slot) = self.editors.get(&doc_id)
            && !slot.state.read(cx).focus_handle(cx).is_focused(window)
        {
            slot.state.update(cx, |editor, cx| editor.focus(window, cx));
            window.dispatch_action(Box::new(Undo), cx);
        }
    }

    fn on_workspace_redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(doc_id) = self.active_focused_doc_id()
            && let Some(slot) = self.editors.get(&doc_id)
            && !slot.state.read(cx).focus_handle(cx).is_focused(window)
        {
            slot.state.update(cx, |editor, cx| editor.focus(window, cx));
            window.dispatch_action(Box::new(Redo), cx);
        }
    }
}

impl Render for CresoWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.sync_terminal_grid_size(window);
        self.flush_pending_ai_commit_message(window, cx);
        if !cx.has_active_drag() && self.drag_hover.is_some() {
            self.drag_hover = None;
        }

        let bg_canvas = cx.theme().background;
        let text_primary = cx.theme().foreground;

        let root = self.render_workspace_root(cx);

        let is_fullscreen = window.is_fullscreen();
        let mut root = Self::attach_toolbar_and_tab_actions(
            Self::attach_sidebar_and_modal_actions(root, cx),
            cx,
        )
        .flex()
        .flex_col()
        .size_full()
        .bg(bg_canvas)
        .text_color(text_primary)
        .child(self.render_main_horizontal_area(is_fullscreen, cx))
        .child(self.render_status_bar(cx));

        if let Some(modal) = self.render_active_modal(cx) {
            root = root.child(modal);
        }

        if let Some(picker) = &self.agents.option_picker {
            root = root.child(self.render_agent_option_picker_overlay(picker, cx));
        }

        if let Some(stack) = self.render_corner_toasts(cx) {
            root = root.child(stack);
        }

        root
    }
}
