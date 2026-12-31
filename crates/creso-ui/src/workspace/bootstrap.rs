use super::{
    CresoWorkspace, ExplorerWorkspaceState, GitWorkspaceState, ModalWorkspaceState,
    SearchWorkspaceState, StatusNotice, TabBarUiState,
};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

use super::launch_files::PendingRestore;
use super::{explorer, extensions, search};
use crate::app_state::{self, AppState, SharedAgentProfiles};
use crate::chat_host::{ChatWiring, chat_services};
use crate::git_panel::SidebarTab;
use crate::icon_pack_registry::{BUILTIN, IconPackRegistry};
use crate::language_addons::LanguageAddons;
use crate::theme::ThemeCatalog;
use crate::window_frame::WindowFrame;
use creso_core::{AppConfig, AppMetadata, SplitTree, TabManager, WindowSession};
use creso_kit::component::input::{InputEvent, InputState};
use creso_kit::{
    AppContext, Context, Entity, FocusHandle, Subscription, UniformListScrollHandle, Window,
};
use creso_ui_chat::{Chat, ChatContext};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

const fn initial_sidebar_tab(has_pending_project: bool, has_saved_projects: bool) -> SidebarTab {
    if !has_pending_project && has_saved_projects {
        SidebarTab::Projects
    } else {
        SidebarTab::Files
    }
}

impl CresoWorkspace {
    fn create_project_filter_input(
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> (Entity<InputState>, Subscription) {
        let input = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("workspace.bootstrap.filter_projects"),
                window,
                cx,
            )
        });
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
            ThemeCatalog::apply_scheme_and_font(
                &scheme_config,
                &config.theme_id,
                &config,
                window,
                cx,
            );
        }
        Self::load_icon_packs(window, cx);
        (metadata, config, has_saved_projects)
    }

    fn schedule_startup_tasks(window: &mut Window, cx: &mut Context<'_, Self>) -> FocusHandle {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        Self::schedule_agents_init(window, cx);
        Self::schedule_extension_discovery(window, cx);
        Self::schedule_git_auto_refresh(window, cx);
        focus_handle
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
        let mut window_subscriptions = Self::build_window_subscriptions(window, cx);
        let terminal = Self::create_terminal_view(&mut window_subscriptions, window, cx);
        let window_frame = WindowFrame::create(
            &metadata.window_title(None),
            super::lifecycle::frame_actions(cx.weak_entity()),
            window,
            cx,
        );
        let chat_wiring = ChatWiring::new(window, cx);
        let agent_panel = Chat::create_agent_panel(
            &config,
            &chat_wiring.state,
            &window_frame,
            chat_services(cx),
            &mut window_subscriptions,
            window,
            &mut ChatContext::new(cx, chat_wiring.state.handle().clone()),
        );
        let startup_notice = app_state::take_startup_notice(cx);
        let git_commit_input = Self::create_git_commit_input(window, cx);
        let search = Self::create_search_state(window, cx);
        let focus_handle = Self::schedule_startup_tasks(window, cx);
        let away_project = super::away::project_of(initial_session);
        let is_away = away_project.is_some();
        let (pending_project_path, pending_restore) = if is_away {
            super::away::follow_computers(window, cx);
            (None, PendingRestore::default())
        } else {
            window_subscriptions.push(super::away::follow_listed_computers(cx));
            Self::schedule_initial_restore(initial_session, window, cx)
        };
        let initial_sidebar_tab =
            initial_sidebar_tab(pending_project_path.is_some(), has_saved_projects);
        let onboarding_completed = config.onboarding_completed || is_away;
        super::install_view_syncs(&mut window_subscriptions, window, cx);
        Self {
            installed_languages: cx.global::<LanguageAddons>().installed(),
            window_id,
            metadata,
            icon_packs: std::sync::Arc::new(
                IconPackRegistry::builtin(BUILTIN)
                    .with_language_icons(cx.global::<LanguageAddons>().icons()),
            ),
            _window_subscriptions: window_subscriptions,
            agent_fullscreen_open: is_away || config.agent_fullscreen_start,
            chat_wiring,
            agent_panel,
            config,
            focus_handle,
            tabs: TabManager::new(),
            editors: HashMap::new(),
            image_viewers: HashMap::new(),
            markdown_previews: HashMap::new(),
            preview_request: 0,
            saves: super::autosave::SaveState::default(),
            unsaved: super::unsaved::UnsavedTracker::default(),
            layout: SplitTree::new(),
            sidebar_view: super::sidebar::SidebarView::create(window_frame.clone(), cx),
            terminal_open: false,
            terminal,
            status: super::status_bar::WorkspaceStatus::new(
                startup_notice.map(StatusNotice::startup),
                window_frame,
                cx,
            ),
            git: GitWorkspaceState::new(git_commit_input),
            search,
            explorer: Self::create_explorer_state(away_project, cx),
            modal: ModalWorkspaceState {
                language_prompts: super::language_prompt::LanguagePrompts::default(),
                pending_close: None,
                active: Self::initial_onboarding_modal(onboarding_completed, window, cx),
                explorer_prompt: None,
                pending_delete: Vec::new(),
                tasks: cx.new(|_| crate::tasks::ProjectTasks::default()),
                todo_explorer: crate::todo_explorer::TodoExplorerState::default(),
                import_notice: None,
                open_archive_for_project: None,
            },
            tab_bar: TabBarUiState::default(),
            pending_project_path,
            project_open_task: None,
            pending_restore,
            symbols: crate::symbol_navigation::SymbolIndexState::default(),
            sidebar_tab: initial_sidebar_tab,
            extensions: extensions::ExtensionSidebar::new(window, cx),
        }
    }

    /// An Explorer without a project.
    fn create_explorer_state(
        away: Option<PathBuf>,
        cx: &Context<'_, Self>,
    ) -> ExplorerWorkspaceState {
        ExplorerWorkspaceState {
            focus_handle: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            tree: None,
            visible_rows: explorer::ExplorerState::default(),
            quick_open_files: std::sync::Arc::default(),
            quick_open_unlisted: super::quick_open_index::UnlistedFiles::default(),
            quick_open_index_task: None,
            quick_open_index_dirty: false,
            expanded_dirs: HashSet::new(),
            selected_tree_paths: HashSet::new(),
            selection_anchor: None,
            focused_tree_path: None,
            file_clipboard: Vec::new(),
            path_copy_targets: Vec::new(),
            reveal_target: None,
            launch_terminal_cwd: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            watcher: None,
            watcher_task: None,
            projectless_probe_task: None,
            history_recording: None,
            canonical_paths: super::canonical_paths::CanonicalPathCache::default(),
            external_open_probe: super::external_probe::ExternalOpenProbe::default(),
            recent_save_stamps: HashMap::new(),
            editorconfig: super::editorconfig::EditorConfigState::default(),
            snippets: crate::snippets::SnippetLibraryHandle::default(),
            remote: super::remote_project::RemoteProjectState::default(),
            away,
        }
    }

    /// Project search inputs and an empty result state.
    fn create_search_state(
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> SearchWorkspaceState {
        let inputs = Self::create_search_inputs(window, cx);
        let (project_filter_input, project_filter_sub) =
            Self::create_project_filter_input(window, cx);
        SearchWorkspaceState {
            inputs,
            task: None,
            project_filter_input,
            _project_filter_sub: project_filter_sub,
            prefs: search::ProjectSearchPrefs::default(),
            results: None,
            pattern_error: None,
            selected_hit: None,
            pending_replace: None,
            replace_failures: None,
            file_find_history: crate::file_find::FileFindHistory::default(),
            project_exists: HashMap::new(),
        }
    }

    fn build_window_subscriptions(
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Vec<Subscription> {
        let mut window_subscriptions = Self::register_window_lifecycle_hooks(window, cx);
        window_subscriptions.push(
            cx.observe_global_in::<LanguageAddons>(
                window,
                super::preferences::sync_language_addons,
            ),
        );
        window_subscriptions.push(cx.observe_global::<creso_kit::component::Theme>(|ws, cx| {
            crate::language_tools::decorations::theme_changed(ws, cx);
        }));
        window_subscriptions.push(super::extensions::watch_inventory(window, cx));
        window_subscriptions.push(super::extensions::watch_saved_documents(window, cx));
        window_subscriptions.push(
            cx.observe_global::<creso_ui_chat::speech_models::SpeechModels>(|_this, cx| {
                cx.notify();
            }),
        );
        window_subscriptions.push(cx.observe_global::<SharedAgentProfiles>(|ws, cx| {
            ws.with_chat(cx, creso_ui_chat::Chat::sync_shared_agent_profiles);
        }));
        window_subscriptions.push(
            cx.observe_global::<crate::environments::EnvironmentRegistry>(
                super::status_bar::WorkspaceStatus::sync,
            ),
        );
        window_subscriptions.push(crate::cli_command::redraw_settings(cx));
        window_subscriptions.push(
            cx.observe_global::<crate::updater::UpdateState>(|_this, cx| {
                cx.notify();
            }),
        );
        window_subscriptions
    }

    fn schedule_agents_init(window: &Window, cx: &Context<'_, Self>) {
        cx.spawn_in(window, async move |weak, cx| {
            let _ = weak.update_in(cx, |this, _, cx| {
                this.with_chat(cx, creso_ui_chat::Chat::init_agents_background);
            });
        })
        .detach();
    }
}
