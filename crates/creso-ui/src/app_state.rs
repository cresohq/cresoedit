//! Shared application-wide state and multi-window lifecycle management.
//!
//! Coordinates open editor windows, shared `AppConfig` and `ProjectStore` persistence,
//! macOS Dock menu / reopen behavior, and clean multi-window session restoration across `⌘Q`.

use std::path::{Path, PathBuf};

use creso_agents::AgentProfilesConfig;
use creso_core::{
    AppConfig, AppMetadata, AppSession, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, LoadedConfig,
    MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, WindowGeometry, WindowMode, WindowSession,
};
use creso_projects::{ProjectEntry, ProjectError, ProjectStore};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, BorrowAppContext, Bounds, DisplayId, Global,
    PathPromptOptions, Pixels, SharedString, Subscription, Task, WeakEntity, Window, WindowBounds,
    WindowId, WindowOptions, point, px, size,
};
use tracing::{error, info, warn};

use crate::UiError;
use crate::actions::{
    BoundShortcutKey, NewWindow, OpenFolder, OpenFolderInNewWindow, Quit, bind_initial_keys,
    rebind_keys,
};
use crate::language_addons::LanguageAddons;
use crate::menu::{install_app_menus, install_dock_menu};
use crate::theme::{CustomThemeSet, ThemeCatalog, watch_themes_app};
use crate::workspace::{CresoWorkspace, StartupNotice};

/// Pixel cascade offset applied when opening an additional window on top of an existing one.
const WINDOW_CASCADE_OFFSET_PX: f32 = 28.0;
/// Minimum visible overlap (in logical pixels) required to accept restored window coordinates on a display.
const MIN_VISIBLE_OVERLAP_X: f32 = 120.0;
const MIN_VISIBLE_OVERLAP_Y: f32 = 80.0;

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
    pub(crate) git_worktree_root: Option<PathBuf>,
    pub(crate) last_closed_snapshot: Option<WindowSession>,
    pub(crate) quitting: bool,
    /// Launch notice (unused `config.toml`, crash); consumed by the first workspace window.
    pending_notice: Option<StartupNotice>,
    config_writer: async_channel::Sender<AppConfig>,
    project_writer: async_channel::Sender<ProjectStore>,
    session_writer: async_channel::Sender<AppSession>,
    _lifecycle_subscriptions: Vec<Subscription>,
}

impl Global for AppState {}

pub(crate) struct SharedAgentProfiles {
    pub(crate) config: AgentProfilesConfig,
    writer: async_channel::Sender<AgentProfilesConfig>,
}

impl Global for SharedAgentProfiles {}

impl SharedAgentProfiles {
    pub(crate) fn persist(&mut self, config: AgentProfilesConfig) {
        self.config = config;
        if self.writer.try_send(self.config.clone()).is_err() {
            warn!("Agent profile writer stopped");
        }
    }
}

fn spawn_coalesced_writer<T, F>(cx: &App, save: F) -> async_channel::Sender<T>
where
    T: Send + 'static,
    F: Fn(T) + Send + 'static,
{
    let (tx, rx) = async_channel::unbounded::<T>();
    cx.background_executor()
        .spawn(async move {
            while let Ok(mut latest) = rx.recv().await {
                while let Ok(next) = rx.try_recv() {
                    latest = next;
                }
                save(latest);
            }
        })
        .detach();
    tx
}

/// Initializes global application state, native menus, Dock menu, lifecycle hooks, and restores
/// all previously open editor windows.
pub(crate) fn bootstrap(metadata: AppMetadata, loaded: LoadedConfig, cx: &mut App) {
    let config = loaded.config;
    let project_store = ProjectStore::load_default_or_empty();
    let saved_session = AppSession::load_default_or_empty();
    #[cfg(target_os = "macos")]
    let has_previous_session = !saved_session.windows.is_empty();
    let notice = StartupNotice::pick(loaded.notice, creso_core::take_pending_crash_notice());
    // User themes load asynchronously via [`crate::theme::watch_themes_app`] (background FS).
    let themes = ThemeCatalog::new(cx);
    let bound_shortcuts = bind_initial_keys(&config.keybindings, config.shortcut_style, cx);
    crate::desktop_shortcuts::apply(&config);

    let config_writer = spawn_coalesced_writer(cx, |cfg: AppConfig| {
        if let Err(err) = cfg.save_default() {
            warn!(?err, "Failed to save config.toml");
        }
    });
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
    cx.set_global(SharedAgentProfiles {
        config: AgentProfilesConfig::load_default(),
        writer: agent_profile_writer,
    });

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
        git_worktree_root: None,
        last_closed_snapshot: initial_last_closed,
        quitting: false,
        pending_notice: notice,
        config_writer,
        project_writer,
        session_writer,
        _lifecycle_subscriptions: vec![window_closed_sub, app_quit_sub],
    });
    // Loads user themes on the background executor, then refreshes open windows.
    watch_themes_app(cx).detach();
    LanguageAddons::init(cx);
    crate::speech_models::SpeechModels::init(cx);
    crate::tts_models::TtsModels::init(cx);
    crate::tts_player::TtsPlayer::init(cx);
    let initial_remote_config = cx.global::<AppState>().config.remote.clone();
    crate::agent_registry::SharedCliState::init(cx);
    crate::agent_registry::AgentRegistry::init(&initial_remote_config.pinned_projects, cx);
    crate::remote_bridge::RemoteService::init(&initial_remote_config, cx);
    crate::updater::register(cx);
    crate::bug_report::register(cx);
    install_app_menus(cx);
    install_dock_menu(cx);

    cx.on_action(|_: &Quit, cx| cx.quit());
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

    let restored_count = restore_initial_windows(saved_session, cx);
    if restored_count == 0 {
        error!("Failed to open any CresoEdit window on startup");
        cx.quit();
        return;
    }

    cx.activate(true);
    #[cfg(target_os = "macos")]
    crate::updater::show_release_notes_on_launch(has_previous_session, cx);
}

fn restore_initial_windows(saved_session: AppSession, cx: &mut App) -> usize {
    if !saved_session.windows.is_empty() {
        info!(
            count = saved_session.windows.len(),
            "Restoring CresoEdit windows from previous session"
        );
        let mut opened = 0usize;
        for window_session in saved_session.windows {
            match open_editor_window(Some(window_session), false, cx) {
                Ok(_) => opened += 1,
                Err(err) => error!(?err, "Failed to restore saved editor window"),
            }
        }
        if opened > 0 {
            persist_current_session_async(cx);
            return opened;
        }
    }

    // First launch or migration from single-window storage: restore last active project if valid.
    #[expect(clippy::disallowed_methods, reason = "legacy UI-thread I/O")]
    let fallback_project = cx
        .global::<AppState>()
        .project_store
        .active_project_path()
        .map(Path::to_path_buf)
        .filter(|path| path.is_dir());
    let initial = fallback_project.map(|project_path| WindowSession {
        project_path: Some(project_path),
        ..WindowSession::default()
    });
    match open_editor_window(initial, false, cx) {
        Ok(_) => {
            persist_current_session_async(cx);
            1
        }
        Err(err) => {
            error!(?err, "Failed to open main CresoEdit window");
            0
        }
    }
}

/// Handles macOS Dock icon click (`applicationShouldHandleReopen:`) when no windows are open.
pub(crate) fn handle_reopen(cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    if !cx.global::<AppState>().windows.is_empty() {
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
    if let Err(err) = open_editor_window(restore, true, cx) {
        error!(?err, "Failed to reopen CresoEdit window");
        return;
    }
    cx.activate(true);
}

/// Opens a fresh blank editor window (from Dock right-click "New Window", File menu, or `⌘⇧N`).
pub(crate) fn open_new_empty_window(cx: &mut App) {
    if let Err(err) = open_editor_window(None, true, cx) {
        error!(?err, "Failed to open new CresoEdit window");
        return;
    }
    cx.activate(true);
}

/// Opens a specific project folder directly inside a brand-new editor window.
pub(crate) fn open_project_in_new_window(project_path: PathBuf, cx: &mut App) {
    let session = WindowSession {
        project_path: Some(project_path),
        ..WindowSession::default()
    };
    if let Err(err) = open_editor_window(Some(session), true, cx) {
        error!(?err, "Failed to open project in new CresoEdit window");
        return;
    }
    cx.activate(true);
}

/// Shows the native macOS folder picker and opens the chosen project folder in a new window.
pub(crate) fn prompt_open_folder_in_new_window(cx: &App) {
    cx.activate(true);
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(SharedString::from(
            "Open project folder in new CresoEdit window",
        )),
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

/// Opens an editor window with optional restored state and registers it in [`AppState`].
pub(crate) fn open_editor_window(
    initial_session: Option<WindowSession>,
    persist_session: bool,
    cx: &mut App,
) -> Result<AnyWindowHandle, UiError> {
    let options = resolve_window_options(
        initial_session
            .as_ref()
            .and_then(|session| session.geometry.as_ref()),
        cx,
    );
    let initial_snapshot = initial_session.clone().unwrap_or_default();

    let (handle, workspace) = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(move |cx| CresoWorkspace::new(initial_session.as_ref(), window, cx))
    })
    .map_err(|err| UiError::WindowOpen(err.to_string()))?;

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

    Ok(handle)
}

/// Captures a window's logical bounds, mode, and display UUID for session persistence.
pub(crate) fn capture_window_geometry(window: &Window, cx: &App) -> WindowGeometry {
    let raw = window.window_bounds();
    let (mode, bounds) = match raw {
        WindowBounds::Windowed(bounds) => (WindowMode::Windowed, bounds),
        WindowBounds::Maximized(bounds) => (WindowMode::Maximized, bounds),
        WindowBounds::Fullscreen(bounds) => (WindowMode::Fullscreen, bounds),
    };
    let display_uuid = window
        .display(cx)
        .and_then(|display| display.uuid().ok())
        .map(|uuid| uuid.to_string());

    WindowGeometry {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        width: f32::from(bounds.size.width).max(MIN_WINDOW_WIDTH),
        height: f32::from(bounds.size.height).max(MIN_WINDOW_HEIGHT),
        mode,
        display_uuid,
    }
}

fn resolve_window_options(saved: Option<&WindowGeometry>, cx: &App) -> WindowOptions {
    if let Some(geometry) = saved.and_then(WindowGeometry::sanitized)
        && let Some((display_id, window_bounds)) = resolve_saved_placement(&geometry, cx)
    {
        return WindowOptions {
            window_bounds: Some(window_bounds),
            display_id,
            ..crate::window_chrome::base_window_options()
        };
    }

    // New window without saved geometry: cascade from active/most-recent window if one is open.
    let reference = reference_window_geometry(cx);
    if let Some((display_id, bounds)) = cascaded_window_bounds(reference.as_ref(), cx) {
        return WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            ..crate::window_chrome::base_window_options()
        };
    }

    let bounds = Bounds::centered(
        None,
        size(px(DEFAULT_WINDOW_WIDTH), px(DEFAULT_WINDOW_HEIGHT)),
        cx,
    );
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..crate::window_chrome::base_window_options()
    }
}

fn find_display_by_uuid(uuid: &str, cx: &App) -> Option<(DisplayId, Bounds<Pixels>)> {
    cx.displays().into_iter().find_map(|display| {
        let candidate = display.uuid().ok()?.to_string();
        if candidate == uuid {
            Some((display.id(), display.bounds()))
        } else {
            None
        }
    })
}

fn resolve_saved_placement(
    geometry: &WindowGeometry,
    cx: &App,
) -> Option<(Option<DisplayId>, WindowBounds)> {
    let target_display = geometry
        .display_uuid
        .as_deref()
        .and_then(|uuid| find_display_by_uuid(uuid, cx))
        .or_else(|| {
            cx.primary_display()
                .map(|display| (display.id(), display.bounds()))
        });

    let (display_id, display_bounds) = target_display?;
    let disp_w = f32::from(display_bounds.size.width);
    let disp_h = f32::from(display_bounds.size.height);

    let width = geometry
        .width
        .clamp(MIN_WINDOW_WIDTH, disp_w.max(MIN_WINDOW_WIDTH));
    let height = geometry
        .height
        .clamp(MIN_WINDOW_HEIGHT, disp_h.max(MIN_WINDOW_HEIGHT));

    let overlap_x = (geometry.x + width).min(disp_w) - geometry.x.max(0.0);
    let overlap_y = (geometry.y + height).min(disp_h) - geometry.y.max(0.0);

    let rect = if overlap_x >= MIN_VISIBLE_OVERLAP_X && overlap_y >= MIN_VISIBLE_OVERLAP_Y {
        Bounds::new(
            point(px(geometry.x), px(geometry.y)),
            size(px(width), px(height)),
        )
    } else {
        Bounds::centered(Some(display_id), size(px(width), px(height)), cx)
    };

    let window_bounds = match geometry.mode {
        WindowMode::Windowed => WindowBounds::Windowed(rect),
        WindowMode::Maximized => WindowBounds::Maximized(rect),
        WindowMode::Fullscreen => WindowBounds::Fullscreen(rect),
    };
    Some((Some(display_id), window_bounds))
}

fn reference_window_geometry(cx: &App) -> Option<WindowGeometry> {
    if !cx.has_global::<AppState>() {
        return None;
    }
    let active_id = cx.active_window().map(|handle| handle.window_id());
    let state = cx.global::<AppState>();
    if let Some(id) = active_id
        && let Some(geom) = state
            .windows
            .iter()
            .find(|tracked| tracked.window_id == id)
            .and_then(|tracked| tracked.last_snapshot.geometry.clone())
    {
        return Some(geom);
    }
    state
        .windows
        .last()
        .and_then(|tracked| tracked.last_snapshot.geometry.clone())
}

fn cascaded_window_bounds(
    reference: Option<&WindowGeometry>,
    cx: &App,
) -> Option<(Option<DisplayId>, Bounds<Pixels>)> {
    let ref_geom = reference?.sanitized()?;
    let (display_id, display_bounds) = ref_geom
        .display_uuid
        .as_deref()
        .and_then(|uuid| find_display_by_uuid(uuid, cx))
        .or_else(|| {
            cx.primary_display()
                .map(|display| (display.id(), display.bounds()))
        })?;

    let disp_w = f32::from(display_bounds.size.width);
    let disp_h = f32::from(display_bounds.size.height);
    let width = ref_geom
        .width
        .clamp(MIN_WINDOW_WIDTH, disp_w.max(MIN_WINDOW_WIDTH));
    let height = ref_geom
        .height
        .clamp(MIN_WINDOW_HEIGHT, disp_h.max(MIN_WINDOW_HEIGHT));

    let mut next_x = ref_geom.x + WINDOW_CASCADE_OFFSET_PX;
    let mut next_y = ref_geom.y + WINDOW_CASCADE_OFFSET_PX;
    if next_x + width > disp_w {
        next_x = (disp_w - width).clamp(0.0, WINDOW_CASCADE_OFFSET_PX * 2.0);
    }
    if next_y + height > disp_h {
        next_y = (disp_h - height).clamp(0.0, WINDOW_CASCADE_OFFSET_PX * 2.0);
    }

    Some((
        Some(display_id),
        Bounds::new(point(px(next_x), px(next_y)), size(px(width), px(height))),
    ))
}

/// Updates the tracked session snapshot for `window_id` and persists `session.toml` off the UI thread.
///
/// Compares before writing: every `update_global` counts as a change and rebuilds the views that
/// read `AppState` (AGENTS.md §3.2), and instant autosave syncs the snapshot on every keystroke.
pub(crate) fn update_window_snapshot(window_id: WindowId, snapshot: WindowSession, cx: &mut App) {
    let changed = cx.try_global::<AppState>().is_some_and(|state| {
        let tracked = state.windows.iter().find(|t| t.window_id == window_id);
        !state.quitting && tracked.is_some_and(|tracked| tracked.last_snapshot != snapshot)
    });
    if changed {
        cx.update_global::<AppState, _>(|state, _| {
            let tracked = state.windows.iter_mut().find(|t| t.window_id == window_id);
            if let Some(tracked) = tracked {
                tracked.last_snapshot = snapshot;
            }
        });
        persist_current_session_async(cx);
    }
}

/// Records the final geometry and workspace snapshot right before a window closes.
pub(crate) fn record_window_closing(window_id: WindowId, snapshot: WindowSession, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    cx.update_global::<AppState, _>(|state, _| {
        if let Some(tracked) = state
            .windows
            .iter_mut()
            .find(|tracked| tracked.window_id == window_id)
        {
            tracked.last_snapshot = snapshot;
        }
    });
}

fn handle_window_closed(window_id: WindowId, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let session_to_save = cx.update_global::<AppState, _>(|state, cx| {
        if state.quitting {
            return None;
        }
        let pos = state
            .windows
            .iter()
            .position(|tracked| tracked.window_id == window_id)?;
        let removed = state.windows.remove(pos);

        if state.windows.is_empty() {
            // Keep the last closed window so relaunching or clicking the Dock icon restores it.
            state.last_closed_snapshot = Some(removed.last_snapshot.clone());
            Some(AppSession {
                windows: vec![removed.last_snapshot],
                ..AppSession::default()
            })
        } else {
            Some(build_ordered_session(&state.windows, cx))
        }
    });

    if let Some(session) = session_to_save {
        send_session_write(session, cx);
    }
}

fn handle_app_quit(cx: &mut App) -> Task<()> {
    let background = cx.background_executor().clone();
    if !cx.has_global::<AppState>() {
        return background.spawn(async {});
    }

    let tracked_handles: Vec<(WindowId, AnyWindowHandle, WeakEntity<CresoWorkspace>)> = cx
        .update_global::<AppState, _>(|state, _| {
            state.quitting = true;
            state
                .windows
                .iter()
                .map(|tracked| (tracked.window_id, tracked.handle, tracked.workspace.clone()))
                .collect()
        });
    crate::remote_bridge::RemoteService::shutdown(cx);
    crate::agent_registry::AgentRegistry::shutdown_all(cx);

    let mut refreshed_windows: Vec<(WindowId, WindowSession)> =
        Vec::with_capacity(tracked_handles.len());
    let mut refreshed_projects: Vec<(
        PathBuf,
        Vec<PathBuf>,
        Vec<PathBuf>,
        creso_projects::ProjectSearchSession,
    )> = Vec::new();

    for (window_id, handle, weak_ws) in tracked_handles {
        let updated = handle.update(cx, |_, window, cx| {
            let geometry = capture_window_geometry(window, cx);
            let ws_state = weak_ws.upgrade().map(|entity| {
                entity.update(cx, |ws, cx| {
                    // Detach window-local resources; global AgentRegistry is already shut down above.
                    ws.shutdown_runtime_resources(cx);
                });
                let ws = entity.read(cx);
                let mut session = ws.snapshot_window_session(window, cx);
                session.geometry = Some(geometry.clone());
                let project_session = ws.active_project_session_parts(cx);
                (session, project_session)
            });
            (geometry, ws_state)
        });

        if let Ok((_geometry, Some((session, project_session)))) = updated {
            refreshed_windows.push((window_id, session));
            if let Some(parts) = project_session {
                refreshed_projects.push(parts);
            }
        }
    }

    let (session_snapshot, project_snapshot, config_snapshot) =
        cx.update_global::<AppState, _>(|state, cx| {
            for (window_id, snapshot) in refreshed_windows {
                if let Some(tracked) = state
                    .windows
                    .iter_mut()
                    .find(|tracked| tracked.window_id == window_id)
                {
                    tracked.last_snapshot = snapshot;
                }
            }
            for (root, open_files, expanded_dirs, search) in refreshed_projects {
                state
                    .project_store
                    .update_session(&root, open_files, expanded_dirs, search);
            }

            let session = if state.windows.is_empty() {
                state
                    .last_closed_snapshot
                    .clone()
                    .map_or_default(|last| AppSession {
                        windows: vec![last],
                        ..AppSession::default()
                    })
            } else {
                build_ordered_session(&state.windows, cx)
            };

            (session, state.project_store.clone(), state.config.clone())
        });

    info!(
        window_count = session_snapshot.windows.len(),
        "Saving CresoEdit session before quit"
    );

    background.spawn(async move {
        if !session_snapshot.windows.is_empty()
            && let Err(err) = session_snapshot.save_default()
        {
            warn!(?err, "Failed to save session.toml on quit");
        }
        if let Err(err) = project_snapshot.save() {
            warn!(?err, "Failed to save projects.toml on quit");
        }
        if let Err(err) = config_snapshot.save_default() {
            warn!(?err, "Failed to save config.toml on quit");
        }
    })
}

fn build_ordered_session(windows: &[TrackedWindow], cx: &App) -> AppSession {
    let mut ordered = Vec::with_capacity(windows.len());
    let mut used = vec![false; windows.len()];

    if let Some(stack) = cx.window_stack() {
        // `window_stack()` returns front-to-back; emit back-to-front so restoring in order
        // leaves the previously active window on top.
        for handle in stack.into_iter().rev() {
            let id = handle.window_id();
            if let Some((idx, tracked)) = windows.iter().enumerate().find(|(idx, tracked)| {
                !used.get(*idx).copied().unwrap_or(true) && tracked.window_id == id
            }) {
                if let Some(flag) = used.get_mut(idx) {
                    *flag = true;
                }
                ordered.push(tracked.last_snapshot.clone());
            }
        }
    }

    // Append any remaining tracked windows (e.g. minimized or on another space) before the frontmost.
    for (idx, tracked) in windows.iter().enumerate() {
        if !used.get(idx).copied().unwrap_or(true) {
            ordered.insert(0, tracked.last_snapshot.clone());
        }
    }

    AppSession {
        windows: ordered,
        ..AppSession::default()
    }
}

fn send_session_write(session: AppSession, cx: &App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    if let Err(err) = cx.global::<AppState>().session_writer.try_send(session) {
        warn!(?err, "Session writer stopped");
    }
}

/// Schedules an asynchronous write of the current multi-window session to `session.toml`.
pub(crate) fn persist_current_session_async(cx: &App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let state = cx.global::<AppState>();
    if state.quitting || state.windows.is_empty() {
        return;
    }
    let session = build_ordered_session(&state.windows, cx);
    send_session_write(session, cx);
}

// --- Shared AppConfig, Keybindings, ThemeCatalog, and ProjectStore helpers ---

/// Returns a reference to the shared [`ThemeCatalog`].
pub(crate) fn themes(cx: &App) -> &ThemeCatalog {
    &cx.global::<AppState>().themes
}

/// Returns a reference to the shared [`ProjectStore`].
pub(crate) fn project_store(cx: &App) -> &ProjectStore {
    &cx.global::<AppState>().project_store
}

pub(crate) fn remember_git_commit_message(repo_root: &Path, message: &str, cx: &mut App) {
    cx.update_global::<AppState, _>(|state, _| {
        if state
            .project_store
            .remember_commit_message(repo_root, message)
            && let Err(err) = state.project_writer.try_send(state.project_store.clone())
        {
            warn!(?err, "Project writer stopped");
        }
    });
}

/// Updates the shared [`AppConfig`], persists `config.toml`, and synchronizes shared
/// preferences into all other open windows.
///
/// Sibling windows keep their own panel layout and UI zoom (sidebar / agent dock /
/// terminal sizes, visibility, and `ui_scale`) via [`AppConfig::preserve_window_layout`]
/// inside [`CresoWorkspace::sync_shared_config`].
pub(crate) fn update_and_persist_config(origin_window: WindowId, config: AppConfig, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let siblings: Vec<(AnyWindowHandle, WeakEntity<CresoWorkspace>)> = cx
        .update_global::<AppState, _>(|state, _| {
            state.config = config.clone();
            if let Err(err) = state.config_writer.try_send(config.clone()) {
                warn!(?err, "Config writer stopped");
            }
            state
                .windows
                .iter()
                .filter(|tracked| tracked.window_id != origin_window)
                .map(|tracked| (tracked.handle, tracked.workspace.clone()))
                .collect()
        });

    crate::remote_bridge::RemoteService::apply_config(&config.remote, cx);

    if siblings.is_empty() {
        return;
    }

    cx.spawn(async move |cx| {
        for (handle, weak_ws) in siblings {
            let cfg = config.clone();
            let _ = handle.update(cx, |_, window, cx| {
                if let Some(entity) = weak_ws.upgrade() {
                    entity.update(cx, |ws, cx| {
                        ws.sync_shared_config(cfg, window, cx);
                    });
                }
            });
        }
    })
    .detach();
}

/// Reapplies the shortcut style and the customizable shortcuts of `config`, using the single
/// canonical tracked binding list.
pub(crate) fn reapply_keybindings(config: &AppConfig, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let previous = cx.global::<AppState>().bound_shortcuts.clone();
    let updated = rebind_keys(&config.keybindings, config.shortcut_style, &previous, cx);
    cx.update_global::<AppState, _>(|state, _| {
        state.bound_shortcuts = updated;
    });
}

/// Takes the pending launch notice (if any) so only the first workspace window shows it.
pub(crate) fn take_startup_notice(cx: &mut App) -> Option<StartupNotice> {
    if !cx.has_global::<AppState>() {
        return None;
    }
    cx.update_global::<AppState, _>(|state, _| state.pending_notice.take())
}

/// Replaces user-loaded custom themes in the shared [`ThemeCatalog`] and refreshes all windows.
pub(crate) fn replace_custom_themes(sets: Vec<(String, CustomThemeSet)>, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let targets: Vec<(AnyWindowHandle, WeakEntity<CresoWorkspace>)> = cx
        .update_global::<AppState, _>(|state, _| {
            state.themes.replace_custom(sets);
            state
                .windows
                .iter()
                .map(|tracked| (tracked.handle, tracked.workspace.clone()))
                .collect()
        });

    for (handle, weak_ws) in targets {
        let _ = handle.update(cx, |_, window, cx| {
            if let Some(entity) = weak_ws.upgrade() {
                entity.update(cx, |ws, cx| {
                    ws.refresh_appearance(window, cx);
                });
            }
        });
    }
}

/// Adds or opens `dir` in the shared [`ProjectStore`], persists `projects.toml`, and notifies all windows.
pub(crate) fn add_or_open_project(dir: &Path, cx: &mut App) -> Result<ProjectEntry, ProjectError> {
    let result = cx.update_global::<AppState, _>(|state, _| {
        let entry = state.project_store.add_or_open(dir)?;
        if let Err(err) = state.project_writer.try_send(state.project_store.clone()) {
            warn!(?err, "Project writer stopped");
        }
        Ok(entry)
    });
    if result.is_ok() {
        notify_all_windows_async(cx);
    }
    result
}

fn persist_project_store(state: &AppState) {
    if let Err(err) = state.project_writer.try_send(state.project_store.clone()) {
        warn!(?err, "Project writer stopped");
    }
}

/// Updates saved tabs, expanded directories, and Project Search state for `root_path`.
pub(crate) fn update_project_session(
    root_path: &Path,
    open_files: Vec<PathBuf>,
    expanded_dirs: Vec<PathBuf>,
    search: creso_projects::ProjectSearchSession,
    cx: &mut App,
) {
    if !cx.has_global::<AppState>() {
        return;
    }
    cx.update_global::<AppState, _>(|state, _| {
        if state
            .project_store
            .update_session(root_path, open_files, expanded_dirs, search)
        {
            persist_project_store(state);
        }
    });
}

/// Toggles favorite/pinned state of a saved project and refreshes all open windows.
pub(crate) fn toggle_project_pin(root_path: &Path, cx: &mut App) -> bool {
    let changed = cx.update_global::<AppState, _>(|state, _| {
        let changed = state.project_store.toggle_pin(root_path);
        if changed {
            persist_project_store(state);
        }
        changed
    });
    if changed {
        notify_all_windows_async(cx);
    }
    changed
}

/// Removes a project from the shared [`ProjectStore`] and refreshes all open windows.
pub(crate) fn remove_saved_project(root_path: &Path, cx: &mut App) -> bool {
    let changed = cx.update_global::<AppState, _>(|state, _| {
        let changed = state.project_store.remove(root_path);
        if changed {
            persist_project_store(state);
        }
        changed
    });
    if changed {
        notify_all_windows_async(cx);
    }
    changed
}

fn notify_all_windows_async(cx: &App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let targets: Vec<WeakEntity<CresoWorkspace>> = cx
        .global::<AppState>()
        .windows
        .iter()
        .map(|tracked| tracked.workspace.clone())
        .collect();
    if targets.is_empty() {
        return;
    }

    cx.spawn(async move |cx| {
        for weak_ws in targets {
            cx.update(|cx| {
                if let Some(entity) = weak_ws.upgrade() {
                    entity.update(cx, |_, cx| cx.notify());
                }
            });
        }
    })
    .detach();
}
