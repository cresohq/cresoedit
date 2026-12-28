//! Local file history: one shared [`HistoryStore`] per project, fed by the project watcher and by
//! agent turn activity. Views use it to undo the file changes of one agent turn and to browse or
//! restore earlier versions of a file.
//!
//! Turned off in Settings, nothing is recorded or loaded and no timer runs; what is stored stays
//! until the user clears it.

mod agent_turns;
mod file_history;
pub(crate) mod format;
mod settings;
mod turn_undo;
mod turn_undo_modal;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use creso_core::{LocalHistorySettings, canonicalize_project_path};
use creso_history::{HistoryLimits, HistoryStore};
use creso_kit::{App, AsyncApp, Global, Task};
use creso_projects::ChangeFeed;
use tracing::warn;

pub(crate) use agent_turns::{chat_file_changes, record_turn_activity};
pub(crate) use file_history::LocalHistoryModal;
pub(crate) use format::turn_edited_files;
pub(crate) use settings::{
    ClearScope, LocalHistoryUsage, ROWS, SECTION_KEYWORDS, SECTION_TITLE, clear,
    local_history_section_visible, measure_usage, set_enabled, step_keep, step_max_size,
};
#[cfg(test)]
pub(crate) use turn_undo_modal::confirm_turn_undo_modal;
pub(crate) use turn_undo_modal::{TurnUndoModal, handle_turn_undo_key_down, render_turn_undo_card};

/// How often recorded watcher changes are written to the history. Idle polls only read an atomic.
const RECORD_INTERVAL: Duration = Duration::from_millis(300);
/// Changed limits wait this long so stepping through several values compacts only once.
const LIMITS_DELAY: Duration = Duration::from_millis(1500);

/// Context menu entry that opens the Local History dialog, and whether it is disabled.
pub(crate) fn menu_entry(enabled: bool) -> (&'static str, bool) {
    if enabled {
        (tr!("local_history.local_history.local_history"), false)
    } else {
        (
            tr!("local_history.local_history.local_history_turned_off"),
            true,
        )
    }
}

/// Shown where a Local History action is unavailable because the setting is off.
pub(crate) const TURNED_OFF_NOTICE: creso_i18n::Key =
    tr_key!("local_history.local_history.local_history_is_turned_off_turn");

/// Shared history stores keyed by canonical project root.
#[derive(Default)]
pub(crate) struct LocalHistory {
    stores: HashMap<PathBuf, Arc<HistoryStore>>,
    /// Limits last handed to the stores.
    limits: Option<HistoryLimits>,
    /// Hands changed limits to the stores after [`LIMITS_DELAY`].
    pending_limits: Option<Task<()>>,
}

impl Global for LocalHistory {}

/// Retention limits of a store, taken from the Local History settings.
pub(crate) fn limits_from(settings: &LocalHistorySettings) -> HistoryLimits {
    HistoryLimits {
        max_age: settings.max_age(),
        max_total_bytes: settings.max_total_bytes(),
        ..HistoryLimits::default()
    }
}

/// The app-wide Local History settings (defaults before the app state exists).
fn current_settings(cx: &App) -> LocalHistorySettings {
    cx.try_global::<crate::app_state::AppState>()
        .map_or_else(LocalHistorySettings::default, |state| {
            state.config.local_history
        })
}

impl LocalHistory {
    /// Whether Local History records changes and its actions are available.
    pub(crate) fn enabled(cx: &App) -> bool {
        current_settings(cx).enabled
    }

    /// Directory that holds the history of every project.
    pub(crate) fn data_root() -> PathBuf {
        creso_core::app_data_dir().join("history")
    }

    /// History of the project at the canonical `root`. Creating a store performs no I/O.
    pub(crate) fn store(root: &Path, cx: &mut App) -> Arc<HistoryStore> {
        let limits = limits_from(&current_settings(cx));
        let registry = cx.default_global::<Self>();
        registry.limits.get_or_insert(limits);
        Arc::clone(
            registry
                .stores
                .entry(root.to_path_buf())
                .or_insert_with(|| Arc::new(HistoryStore::new(root, &Self::data_root(), limits))),
        )
    }

    /// Forgets the store of a project whose folder is about to be renamed. It may still be
    /// recording a change: that is over once the returned store has no other owner.
    pub(crate) fn forget(root: &Path, cx: &mut App) -> Option<Arc<HistoryStore>> {
        cx.has_global::<Self>()
            .then(|| cx.global_mut::<Self>().stores.remove(root))
            .flatten()
    }

    /// Every store created in this session.
    pub(crate) fn open_stores(cx: &App) -> Vec<Arc<HistoryStore>> {
        cx.try_global::<Self>().map_or_else(Vec::new, |registry| {
            registry.stores.values().cloned().collect()
        })
    }

    /// Canonicalizes `root` off the UI thread and returns its store.
    #[expect(
        clippy::future_not_send,
        reason = "awaited on the main thread by GPUI tasks that hold the non-Send AsyncApp"
    )]
    pub(crate) async fn store_for(root: PathBuf, cx: &AsyncApp) -> Arc<HistoryStore> {
        let root = cx
            .background_executor()
            .spawn(async move { canonicalize_project_path(&root) })
            .await;
        cx.update(|cx| Self::store(&root, cx))
    }

    /// Hands changed limits to the stores of this session, which compact in the background.
    /// Stores created later read the limits from the settings.
    pub(crate) fn apply_settings(settings: &LocalHistorySettings, cx: &mut App) {
        let limits = limits_from(settings);
        let Some(registry) = cx.try_global::<Self>() else {
            return;
        };
        if registry.limits == Some(limits) {
            return;
        }
        let stores: Vec<_> = registry.stores.values().cloned().collect();
        let task = (!stores.is_empty()).then(|| {
            cx.spawn(async move |cx| {
                let executor = cx.background_executor().clone();
                executor.timer(LIMITS_DELAY).await;
                executor
                    .spawn(async move {
                        for store in stores {
                            if let Err(err) = store.apply_limits(limits) {
                                warn!(?err, "Local history could not apply the new limits");
                            }
                        }
                    })
                    .await;
            })
        });
        let registry = cx.global_mut::<Self>();
        registry.limits = Some(limits);
        registry.pending_limits = task;
    }
}

/// Stops collecting watcher events when recording ends (the task was dropped).
struct Listening(Arc<ChangeFeed>);

impl Drop for Listening {
    fn drop(&mut self) {
        self.0.set_listening(false);
    }
}

/// Records every file change reported by `feed` until the returned task or the project watcher
/// is dropped. `resume` re-reads the project first because changes made while recording was off
/// were not seen.
pub(crate) fn start_recording(
    root: &Path,
    feed: Arc<ChangeFeed>,
    resume: bool,
    cx: &App,
) -> Task<()> {
    let root = root.to_path_buf();
    feed.set_listening(true);
    let listening = Listening(feed);
    cx.spawn(async move |cx| {
        let feed = &listening.0;
        let store = LocalHistory::store_for(root, cx).await;
        let executor = cx.background_executor().clone();
        let session = Arc::clone(&store);
        let started = executor
            .spawn(async move {
                if resume {
                    session.resync()
                } else {
                    session.start_session()
                }
            })
            .await;
        if let Err(err) = started {
            warn!(?err, "Local history could not start");
        }
        loop {
            executor.timer(RECORD_INTERVAL).await;
            if Arc::strong_count(feed) == 1 {
                break;
            }
            let Some(batch) = feed.take() else {
                continue;
            };
            let store = Arc::clone(&store);
            let result = executor
                .spawn(async move {
                    if batch.overflowed() {
                        store.resync().map(|()| 0)
                    } else {
                        store.record_changes(&batch.into_changes())
                    }
                })
                .await;
            if let Err(err) = result {
                warn!(?err, "Local history could not record file changes");
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use creso_core::LocalHistorySettings;

    use super::limits_from;

    #[test]
    fn limits_come_from_the_settings() {
        let settings = LocalHistorySettings {
            enabled: true,
            keep_days: 30,
            max_size_mb: 1024,
        };
        let limits = limits_from(&settings);
        assert_eq!(limits.max_age, Duration::from_hours(30 * 24));
        assert_eq!(limits.max_total_bytes, 1024 * 1024 * 1024);
        assert_eq!(
            limits.max_file_bytes,
            creso_history::HistoryLimits::default().max_file_bytes
        );
        assert_eq!(
            limits_from(&LocalHistorySettings::default()),
            creso_history::HistoryLimits::default()
        );
    }
}
