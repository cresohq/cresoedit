//! Keeps the running app in step with `config.toml` when another program edits it.
//!
//! Every save of the shared config goes through [`creso_core::ConfigFileSync`], which merges an
//! external edit it has not seen yet instead of overwriting it. One `notify` watch on the config
//! folder (events for other files are dropped in the callback) wakes a loop that checks the
//! file on the background executor: CresoEdit's own writes cost one `stat`, an external edit is
//! merged into the shared config and every window. While nothing changes the loop waits. The same
//! watch reports changes of `agents.json` to [`super::profiles_sync`].

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use creso_core::{AppConfig, ConfigChange, ConfigFileSync, ConfigNotice, DiskCheck, WriteOutcome};
use creso_ui_shared::coalesced_writer::CoalescedWriter;
use gpui_kit::{AnyWindowHandle, App, AsyncApp, BorrowAppContext, WeakEntity};
use notify::{EventKind, RecursiveMode, Watcher as _};
use tracing::{debug, info, warn};

use super::AppState;
use super::profiles_sync::ProfilesEvent;
use crate::workspace::CresoWorkspace;

/// Lets editors that write a file in several steps finish before it is read.
pub(super) const SETTLE_DELAY: Duration = Duration::from_millis(150);

enum SyncEvent {
    /// The watcher saw `config.toml` change.
    FileEvent,
    /// A save merged an external edit, so the saved settings differ from the app's.
    Merged(Box<ConfigChange>),
    /// A save found a file that cannot be read and left it alone.
    NotApplied(ConfigNotice),
}

type SharedSync = Arc<Mutex<ConfigFileSync>>;

fn lock(sync: &SharedSync) -> MutexGuard<'_, ConfigFileSync> {
    sync.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts the `config.toml` writer and the watch for external edits. `initial` is the config
/// read at launch.
pub(super) fn start(
    initial: &AppConfig,
    replace_unreadable: bool,
    profile_events: async_channel::Sender<ProfilesEvent>,
    cx: &App,
) -> CoalescedWriter<AppConfig> {
    let path = AppConfig::default_config_path();
    let sync: SharedSync = Arc::new(Mutex::new(ConfigFileSync::new(
        path.clone(),
        initial,
        replace_unreadable,
    )));
    let (tx, rx) = async_channel::unbounded();
    let writer_sync = Arc::clone(&sync);
    let writer_tx = tx.clone();
    let writer = super::spawn_coalesced_writer(cx, move |config: AppConfig| {
        let written = lock(&writer_sync).write(&config);
        let event = match written {
            Ok(WriteOutcome::Merged(change)) => SyncEvent::Merged(change),
            Ok(WriteOutcome::HeldBack(Some(notice))) => SyncEvent::NotApplied(notice),
            Ok(WriteOutcome::Saved | WriteOutcome::HeldBack(None)) => return,
            Err(err) => {
                warn!(?err, "Failed to save config.toml");
                return;
            }
        };
        let _ = writer_tx.try_send(event);
    });
    cx.spawn(async move |cx| watch(path, sync, tx, profile_events, rx, cx).await)
        .detach();
    writer
}

#[expect(
    clippy::future_not_send,
    reason = "runs on GPUI's single-threaded foreground executor via cx.spawn"
)]
async fn watch(
    path: PathBuf,
    sync: SharedSync,
    tx: async_channel::Sender<SyncEvent>,
    profile_events: async_channel::Sender<ProfilesEvent>,
    rx: async_channel::Receiver<SyncEvent>,
    cx: &AsyncApp,
) {
    let watcher = cx
        .background_executor()
        .spawn(async move { start_watcher(&path, tx, profile_events) })
        .await;
    if let Err(err) = &watcher
        && !cfg!(test)
    {
        warn!(?err, "Could not watch config.toml for external edits");
    }
    // Keeps the watch alive for as long as the loop runs.
    let _watcher = watcher;
    while let Ok(first) = rx.recv().await {
        let mut file_changed = handle(first, cx);
        while let Ok(event) = rx.try_recv() {
            file_changed |= handle(event, cx);
        }
        if !file_changed {
            continue;
        }
        cx.background_executor().timer(SETTLE_DELAY).await;
        while let Ok(event) = rx.try_recv() {
            handle(event, cx);
        }
        let check_sync = Arc::clone(&sync);
        let checked = cx
            .background_executor()
            .spawn(async move { lock(&check_sync).check_disk() })
            .await;
        match checked {
            DiskCheck::Unchanged => {}
            DiskCheck::Changed(change) => cx.update(|cx| apply_config_change(*change, cx)),
            DiskCheck::NotApplied(notice) => cx.update(|cx| show_notice(&notice, cx)),
        }
    }
}

/// Applies a merged save right away; returns whether `event` asks for a look at the file.
fn handle(event: SyncEvent, cx: &AsyncApp) -> bool {
    match event {
        SyncEvent::FileEvent => true,
        SyncEvent::Merged(change) => {
            cx.update(|cx| apply_config_change(*change, cx));
            false
        }
        SyncEvent::NotApplied(notice) => {
            cx.update(|cx| show_notice(&notice, cx));
            false
        }
    }
}

#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn start_watcher(
    path: &Path,
    tx: async_channel::Sender<SyncEvent>,
    profile_events: async_channel::Sender<ProfilesEvent>,
) -> notify::Result<notify::RecommendedWatcher> {
    // On macOS the watcher delivers events from its own thread, which the test scheduler
    // rejects; tests drive `ConfigFileSync` directly.
    if cfg!(test) {
        return Err(notify::Error::generic("config watching is off in tests"));
    }
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(notify::Error::generic("config.toml has no folder"));
    };
    std::fs::create_dir_all(dir)?;
    let name: OsString = name.to_owned();
    // `agents.json` is in the same folder.
    let profiles_name = creso_agents::AgentProfilesConfig::default_path()
        .file_name()
        .map(OsString::from);
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else {
            return;
        };
        if touches(&event, &name) {
            let _ = tx.try_send(SyncEvent::FileEvent);
        }
        if profiles_name
            .as_ref()
            .is_some_and(|name| touches(&event, name))
        {
            let _ = profile_events.try_send(ProfilesEvent::File);
        }
    })?;
    watcher.watch(dir, RecursiveMode::NonRecursive)?;
    debug!(dir = %dir.display(), "Watching config.toml for external edits");
    Ok(watcher)
}

/// Whether `event` may have changed the file called `name` (other files in the folder, such as
/// `session.toml`, are written often and ignored).
fn touches(event: &notify::Event, name: &OsString) -> bool {
    if event.need_rescan() {
        return true;
    }
    matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Any
    ) && event
        .paths
        .iter()
        .any(|path| path.file_name() == Some(name.as_os_str()))
}

fn tracked_windows(state: &AppState) -> Vec<(AnyWindowHandle, WeakEntity<CresoWorkspace>)> {
    state
        .windows
        .iter()
        .map(|tracked| (tracked.handle, tracked.workspace.clone()))
        .collect()
}

/// Merges settings that changed on disk into the shared config and every window, without
/// writing the file back. When the app changed settings since `change.previous` (a save still
/// on its way), the merged config is saved so the file holds both.
fn apply_config_change(change: ConfigChange, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let ConfigChange { previous, loaded } = change;
    let theirs = loaded.config;
    let (changed, windows) = cx.update_global::<AppState, _>(|state, _| {
        let ours = state.config.normalized();
        let merged = creso_core::merge_three_way(&previous, &ours, &theirs);
        if merged != theirs
            && let Err(err) = state.config_writer.send(merged.clone())
        {
            warn!(?err, "Config writer stopped");
        }
        let changed = merged != ours;
        if changed {
            info!("Applying config.toml changed outside the app");
        }
        state.config = merged;
        (changed, tracked_windows(state))
    });
    if changed {
        let config = cx.global::<AppState>().config.clone();
        super::shared::apply_app_services(&config, cx);
    }
    let notice = loaded.notice;
    if !changed && notice.is_none() {
        return;
    }
    for (handle, weak_ws) in windows {
        let _ = handle.update(cx, |_, window, cx| {
            if let Some(entity) = weak_ws.upgrade() {
                entity.update(cx, |ws, cx| {
                    ws.apply_external_config(&previous, &theirs, notice.as_ref(), window, cx);
                });
            }
        });
    }
}

/// Shows that an external edit left `config.toml` unusable; the settings stay as they are.
fn show_notice(notice: &ConfigNotice, cx: &mut App) {
    show_error(&notice.message(), cx);
}

/// Shows `message` as an error in every window.
pub(super) fn show_error(message: &str, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let windows = tracked_windows(cx.global::<AppState>());
    for (handle, weak_ws) in windows {
        let _ = handle.update(cx, |_, _, cx| {
            if let Some(entity) = weak_ws.upgrade() {
                entity.update(cx, |ws, cx| {
                    ws.set_error(message.to_owned());
                    cx.notify();
                });
            }
        });
    }
}
