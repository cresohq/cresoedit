//! Shared application-wide state and multi-window lifecycle management.
//!
//! Coordinates open editor windows, shared `AppConfig` and `ProjectStore` persistence,
//! macOS Dock menu / reopen behavior, and clean multi-window session restoration across `⌘Q`.

mod config_sync;
mod open_windows;
mod placement;
mod quit;
mod session;
mod shared;
#[cfg(unix)]
mod signals;
#[cfg(unix)]
pub(crate) use signals::quit_on_termination_signals;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use creso_agents::AgentProfilesConfig;
use creso_core::{AppConfig, AppMetadata, AppSession, LoadedConfig, WindowSession};
use creso_projects::ProjectStore;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, AsyncApp, BorrowAppContext, Global, PathPromptOptions,
    SharedString, Subscription, Task, WeakEntity, WindowId,
};
use tracing::{error, info, warn};

pub(crate) use open_windows::{
    OpenWindow, notify_open_windows, open_windows, open_windows_where, open_windows_with_ids,
};
pub(crate) use placement::capture_window_geometry;
use placement::resolve_window_options;
use quit::QuitPhase;
pub(crate) use quit::quit_in_progress;
use session::{handle_app_quit, handle_window_closed, persist_current_session_async};
pub(crate) use session::{record_window_closing, update_window_snapshot};
pub(crate) use shared::{
    add_or_open_project, add_remote_project, config, follow_folder_move, project_store,
    reapply_keybindings, remember_git_commit_message, remove_saved_project, replace_custom_themes,
    replace_package_themes, take_startup_notice, themes, toggle_project_pin,
    update_and_persist_config, update_project_session,
};

use crate::UiError;
use crate::actions::{
    BoundShortcutKey, NewWindow, OpenFolder, OpenFolderInNewWindow, Quit, bind_initial_keys,
};
use crate::language_addons::LanguageAddons;
use crate::launch::{FirstWindow, first_window};
use crate::menu::{install_app_menus, install_dock_menu};
use crate::theme::{ThemeCatalog, watch_themes_app};
use crate::unsaved_backups::UnsavedBackups;
use crate::workspace::{CresoWorkspace, StartupNotice};

/// Metadata tracked for each open CresoEdit editor window.
pub(crate) struct TrackedWindow {
    pub(crate) window_id: WindowId,
    pub(crate) handle: AnyWindowHandle,
    pub(crate) workspace: WeakEntity<CresoWorkspace>,
    pub(crate) last_snapshot: WindowSession,
}

/// Application-wide singleton state shared across all CresoEdit windows.
pub(crate) struct AppState {
    pub(crate) metadata: AppMetadata,
    pub(crate) config: AppConfig,
    pub(crate) themes: ThemeCatalog,
    pub(crate) project_store: ProjectStore,
    pub(crate) bound_shortcuts: Vec<BoundShortcutKey>,
    pub(crate) windows: Vec<TrackedWindow>,
    /// Number of asynchronous `open_editor_window` calls currently in flight.
    opening_windows: Rc<Cell<usize>>,
    pub(crate) git_worktree_root: Option<PathBuf>,
    pub(crate) last_closed_snapshot: Option<WindowSession>,
    pub(crate) quitting: bool,
    /// Where the Quit command stands (asking, waiting for saves and backups).
    quit_phase: QuitPhase,
    /// Launch notice (unused `config.toml`, crash); consumed by the first workspace window.
    pending_notice: Option<StartupNotice>,
    config_writer: CoalescedWriter<AppConfig>,
    project_writer: CoalescedWriter<ProjectStore>,
    session_writer: CoalescedWriter<AppSession>,
    _lifecycle_subscriptions: Vec<Subscription>,
}

impl Global for AppState {}

pub(crate) use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use creso_ui_shared::coalesced_writer::CoalescedWriter;

fn spawn_coalesced_writer<T, F>(cx: &App, save: F) -> CoalescedWriter<T>
where
    T: Send + 'static,
    F: Fn(T) + Send + 'static,
{
    let (writer, run) = CoalescedWriter::new(save);
    cx.background_executor().spawn(run).detach();
    writer
}

/// Initializes global application state, native menus, Dock menu, lifecycle hooks, and restores
/// all previously open editor windows.
///
/// `launch_has_paths`: the command line of this process names files or folders. Without saved
/// windows, the launch then opens the first window instead of startup (see
/// [`crate::launch::FirstWindow`]).
pub(crate) fn bootstrap(
    metadata: AppMetadata,
    loaded: LoadedConfig,
    launch_has_paths: bool,
    cx: &mut App,
) -> Task<Option<AfterLaunch>> {
    let config = loaded.config;
    // The unusable file found at launch was backed up, so the first save may replace it.
    let replace_unreadable = matches!(
        loaded.notice,
        Some(creso_core::ConfigNotice::Reset {
            backup: Some(_),
            ..
        })
    );
    let project_store = ProjectStore::load_default_or_empty();
    let saved_session = AppSession::load_default_or_empty();
    let has_previous_session = !saved_session.windows.is_empty();
    let notice = StartupNotice::pick(loaded.notice, creso_core::take_pending_crash_notice());
    // User themes load asynchronously via [`crate::theme::watch_themes_app`] (background FS).
    let themes = ThemeCatalog::new(cx);
    let bound_shortcuts = bind_initial_keys(
        &config.keybindings,
        config.shortcut_style,
        config.keymap_preset,
        cx,
    );
    crate::desktop_shortcuts::apply(&config);

    let config_writer = config_sync::start(&config, replace_unreadable, cx);
    let project_writer = spawn_coalesced_writer(cx, |store: ProjectStore| {
        if let Err(err) = store.save() {
            warn!(?err, "Failed to save projects.toml");
        }
    });
    let session_writer = spawn_coalesced_writer(cx, |session: AppSession| {
        if let Err(err) = session.save_default() {
            warn!(?err, "Failed to save session.toml");
        }
    });

    let agent_profile_writer = spawn_coalesced_writer(cx, |config: AgentProfilesConfig| {
        if let Err(err) = config.save_default() {
            warn!(?err, "Failed to save agents.json");
        }
    });
    cx.set_global(SharedAgentProfiles::new(
        AgentProfilesConfig::load_default(),
        agent_profile_writer,
    ));

    let window_closed_sub = cx.on_window_closed(|cx, window_id| {
        handle_window_closed(window_id, cx);
    });
    let app_quit_sub = cx.on_app_quit(handle_app_quit);

    let initial_last_closed = saved_session.windows.last().cloned();
    cx.set_global(AppState {
        metadata,
        config,
        themes,
        project_store,
        bound_shortcuts,
        windows: Vec::new(),
        opening_windows: Rc::new(Cell::new(0)),
        git_worktree_root: None,
        last_closed_snapshot: initial_last_closed,
        quitting: false,
        quit_phase: QuitPhase::Idle,
        pending_notice: notice,
        config_writer,
        project_writer,
        session_writer,
        _lifecycle_subscriptions: vec![window_closed_sub, app_quit_sub],
    });
    // Loads user themes on the background executor, then refreshes open windows.
    watch_themes_app(cx).detach();
    init_app_services(cx);

    cx.spawn(async move |cx| {
        let restored = restore_saved_windows(saved_session, cx).await;
        let unsaved_without_project = restored == 0 && launch_has_paths && {
            let answer = cx.update(|cx| UnsavedBackups::has_unowned(None, cx));
            match answer {
                Some(answer) => answer.recv().await.unwrap_or(false),
                None => false,
            }
        };
        let mut after_launch = AfterLaunch::default();
        match first_window(restored, launch_has_paths, unsaved_without_project) {
            FirstWindow::Restored => cx.update(|cx| persist_current_session_async(cx)),
            FirstWindow::FromLaunch => {
                info!("No saved windows: the launch opens the first window");
                // The notes need a window: they wait until the launch opened one.
                after_launch.release_notes = Some(has_previous_session);
            }
            FirstWindow::Fallback => {
                if !open_fallback_window(cx).await {
                    error!("Failed to open any CresoEdit window on startup");
                    cx.update(|cx| cx.quit());
                    return None;
                }
            }
        }

        cx.update(|cx| {
            cx.activate(true);
            if after_launch.release_notes.is_none() {
                crate::updater::show_release_notes_on_launch(has_previous_session, cx);
            }
        });
        Some(after_launch)
    })
}

/// What startup leaves to the launch of this process, once the launch opened its paths.
#[derive(Debug, Default)]
pub(crate) struct AfterLaunch {
    /// Show the release notes (with whether a session was saved): the launch opens the first
    /// window, and the notes open in it.
    release_notes: Option<bool>,
}

impl AfterLaunch {
    pub(crate) fn run(self, cx: &App) {
        if let Some(has_previous_session) = self.release_notes {
            crate::updater::show_release_notes_on_launch(has_previous_session, cx);
        }
    }
}

fn init_app_services(cx: &mut App) {
    LanguageAddons::init(cx);
    UnsavedBackups::init(cx);
    crate::speech_models::SpeechModels::init(cx);
    crate::speech_models::SpeechModels::remove_retired_voices(cx);
    let initial_remote_config = cx.global::<AppState>().config.remote.clone();
    let planned_messages = cx.global::<AppState>().config.planned_messages_enabled;
    crate::agent_registry::SharedCliState::init(cx);
    crate::agent_panel::CliUpdateLater::init(cx);
    crate::agent_registry::host::install(cx);
    crate::pilot::automation::install(cx);
    crate::agent_registry::AgentRegistry::init(&initial_remote_config.pinned_projects, cx);
    let keep_awake = cx.global::<AppState>().config.keep_awake;
    crate::keep_awake::KeepAwake::init(keep_awake, cx);
    crate::remote_bridge::RemoteService::init(&initial_remote_config, cx);
    crate::remote_bridge::RemoteService::set_planned_messages_enabled(planned_messages, cx);
    let read_aloud = cx.global::<AppState>().config.read_aloud;
    crate::remote_bridge::RemoteService::set_read_aloud_enabled(read_aloud, cx);
    let pilot = cx.global::<AppState>().config.ai_workspace.pilot;
    crate::pilot::PilotHub::apply_setting(pilot, cx);
    let routines = cx.global::<AppState>().config.routines_enabled;
    crate::routines::RoutinesHub::apply_setting(routines, cx);
    let groups = crate::creso_mcp::groups_from_config(&cx.global::<AppState>().config);
    crate::creso_mcp::apply_setting(groups, cx);
    crate::updater::register(cx);
    crate::bug_report::register(cx);
    install_app_menus(cx);
    install_dock_menu(cx);
    let config = &cx.global::<AppState>().config;
    let icon = crate::app_icons::resolve(&config.app_icon, &config.theme_id);
    crate::dock_icon::apply(icon, cx);

    cx.on_action(|_: &Quit, cx| quit::quit_after_saves(true, cx));
    cx.on_action(|_: &NewWindow, cx| {
        open_new_empty_window(cx);
    });
    cx.on_action(|_: &OpenFolderInNewWindow, cx| {
        prompt_open_folder_in_new_window(cx);
    });
    // Fallback when no editor window is open and the user triggers File -> Open Project Folder.
    cx.on_action(|_: &OpenFolder, cx| {
        prompt_open_folder_in_new_window(cx);
    });
}

/// Opens the windows of the saved session; returns how many opened.
#[expect(
    clippy::future_not_send,
    reason = "runs on GPUI's single-threaded foreground executor via cx.spawn"
)]
async fn restore_saved_windows(saved_session: AppSession, cx: &AsyncApp) -> usize {
    if saved_session.windows.is_empty() {
        return 0;
    }
    info!(
        count = saved_session.windows.len(),
        "Restoring CresoEdit windows from previous session"
    );
    let mut opened = 0usize;
    for window_session in saved_session.windows {
        let task = cx.update(|cx| open_editor_window(Some(window_session), false, cx));
        match task.await {
            Ok(_) => opened += 1,
            Err(err) => error!(?err, "Failed to restore saved editor window"),
        }
    }
    opened
}

/// Opens the window of a start without saved windows and without launch paths: the last active
/// project if it still exists (first launch or migration from single-window storage), otherwise
/// an empty window. Returns whether it opened.
#[expect(
    clippy::future_not_send,
    reason = "runs on GPUI's single-threaded foreground executor via cx.spawn"
)]
async fn open_fallback_window(cx: &AsyncApp) -> bool {
    let initial = cx.update(|cx| {
        #[expect(clippy::disallowed_methods, reason = "legacy UI-thread I/O")]
        let fallback_project = cx
            .global::<AppState>()
            .project_store
            .active_project_path()
            .map(Path::to_path_buf)
            .filter(|path| path.is_dir());
        fallback_project.map(|project_path| WindowSession {
            project_path: Some(project_path),
            ..WindowSession::default()
        })
    });
    let task = cx.update(|cx| open_editor_window(initial, false, cx));
    match task.await {
        Ok(_) => {
            cx.update(|cx| persist_current_session_async(cx));
            true
        }
        Err(err) => {
            error!(?err, "Failed to open main CresoEdit window");
            false
        }
    }
}

/// The Quit command's path, for callers that run inside a window's handler: an action
/// dispatched there does not reach the app-level handler while the window is being updated.
pub(crate) fn quit(cx: &mut App) {
    cx.defer(|cx| quit::quit_after_saves(true, cx));
}

/// Handles macOS Dock icon click (`applicationShouldHandleReopen:`) when no windows are open.
pub(crate) fn handle_reopen(cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let state = cx.global::<AppState>();
    if !state.windows.is_empty() || state.opening_windows.get() > 0 {
        cx.activate(true);
        return;
    }

    let restore = cx
        .global::<AppState>()
        .last_closed_snapshot
        .clone()
        .or_else(|| {
            AppSession::load_default_or_empty()
                .windows
                .into_iter()
                .last()
        });
    let task = open_editor_window(restore, true, cx);
    cx.spawn(async move |cx| {
        if let Err(err) = task.await {
            error!(?err, "Failed to reopen CresoEdit window");
            return;
        }
        cx.update(|cx| cx.activate(true));
    })
    .detach();
}

/// Opens a fresh blank editor window (from Dock right-click "New Window", File menu, or `⌘⇧N`).
pub(crate) fn open_new_empty_window(cx: &mut App) {
    let task = open_editor_window(None, true, cx);
    cx.spawn(async move |cx| {
        if let Err(err) = task.await {
            error!(?err, "Failed to open new CresoEdit window");
            return;
        }
        cx.update(|cx| cx.activate(true));
    })
    .detach();
}

/// Opens a specific project folder directly inside a brand-new editor window.
pub(crate) fn open_project_in_new_window(project_path: PathBuf, cx: &mut App) {
    let session = WindowSession {
        project_path: Some(project_path),
        ..WindowSession::default()
    };
    let task = open_editor_window(Some(session), true, cx);
    cx.spawn(async move |cx| {
        if let Err(err) = task.await {
            error!(?err, "Failed to open project in new CresoEdit window");
            return;
        }
        cx.update(|cx| cx.activate(true));
    })
    .detach();
}

/// Shows the native macOS folder picker and opens the chosen project folder in a new window.
pub(crate) fn prompt_open_folder_in_new_window(cx: &App) {
    cx.activate(true);
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(SharedString::from(tr!(
            "app.app_state.open_project_folder_in_new_cresoedit"
        ))),
    });

    cx.spawn(async move |cx| {
        let selected = match receiver.await {
            Ok(Ok(Some(paths))) => paths.into_iter().next(),
            Ok(Ok(None)) | Err(_) => return,
            Ok(Err(err)) => {
                warn!(?err, "Native folder dialog for new window failed");
                return;
            }
        };

        if let Some(folder) = selected {
            cx.update(|cx| open_project_in_new_window(folder, cx));
        }
    })
    .detach();
}

/// Tracks an in-flight asynchronous window creation and decrements the counter on exit or drop.
struct OpeningWindowGuard(Rc<Cell<usize>>);

impl OpeningWindowGuard {
    fn enter(counter: Rc<Cell<usize>>) -> Self {
        counter.set(counter.get().saturating_add(1));
        Self(counter)
    }
}

impl Drop for OpeningWindowGuard {
    fn drop(&mut self) {
        self.0.set(self.0.get().saturating_sub(1));
    }
}

/// Opens an editor window with optional restored state and registers it in [`AppState`].
pub(crate) fn open_editor_window(
    initial_session: Option<WindowSession>,
    persist_session: bool,
    cx: &mut App,
) -> Task<Result<AnyWindowHandle, UiError>> {
    let opening_guard = cx
        .try_global::<AppState>()
        .map(|state| OpeningWindowGuard::enter(Rc::clone(&state.opening_windows)));
    let options = resolve_window_options(
        initial_session
            .as_ref()
            .and_then(|session| session.geometry.as_ref()),
        cx,
    );
    let initial_snapshot = initial_session.clone().unwrap_or_default();
    let opened = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(move |cx| CresoWorkspace::new(initial_session.as_ref(), window, cx))
    });

    cx.spawn(async move |cx| {
        let _opening_guard = opening_guard;
        let (handle, workspace) = opened
            .await
            .map_err(|err| UiError::WindowOpen(err.to_string()))?;

        cx.update(|cx| {
            let window_id = handle.window_id();
            let captured_geometry = handle
                .update(cx, |_, window, cx| capture_window_geometry(window, cx))
                .ok();
            let mut tracked_snapshot = initial_snapshot;
            if let Some(geometry) = captured_geometry {
                tracked_snapshot.geometry = Some(geometry);
            }

            cx.update_global::<AppState, _>(|state, _| {
                state.windows.push(TrackedWindow {
                    window_id,
                    handle,
                    workspace: workspace.downgrade(),
                    last_snapshot: tracked_snapshot,
                });
            });

            if persist_session {
                persist_current_session_async(cx);
            }
        });

        Ok(handle)
    })
}
