//! Local file history: one shared [`HistoryStore`] per project, fed by the project watcher and by
//! agent turn activity. Views use it to undo the file changes of one agent turn and to browse or
//! restore earlier versions of a file.

mod agent_turns;
mod file_history;
mod format;
mod turn_undo;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use creso_core::canonicalize_project_path;
use creso_history::{HistoryLimits, HistoryStore};
use creso_projects::ChangeFeed;
use gpui_kit::{App, AsyncApp, Global};
use tracing::warn;

pub(crate) use agent_turns::{TurnActivity, edit_claim};
pub(crate) use file_history::LocalHistoryModal;
pub(crate) use format::turn_edited_files;

/// How often recorded watcher changes are written to the history. Idle polls only read an atomic.
const RECORD_INTERVAL: Duration = Duration::from_millis(300);

/// Shared history stores keyed by canonical project root.
#[derive(Default)]
pub(crate) struct LocalHistory {
    stores: HashMap<PathBuf, Arc<HistoryStore>>,
}

impl Global for LocalHistory {}

impl LocalHistory {
    /// History of the project at the canonical `root`. Creating a store performs no I/O.
    pub(crate) fn store(root: &Path, cx: &mut App) -> Arc<HistoryStore> {
        let registry = cx.default_global::<Self>();
        Arc::clone(
            registry
                .stores
                .entry(root.to_path_buf())
                .or_insert_with(|| {
                    Arc::new(HistoryStore::new(
                        root,
                        &creso_core::app_support_dir().join("history"),
                        HistoryLimits::default(),
                    ))
                }),
        )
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
}

/// Records every file change reported by `feed` until the project watcher is dropped.
pub(crate) fn start_recording(root: &Path, feed: Arc<ChangeFeed>, cx: &App) {
    let root = root.to_path_buf();
    cx.spawn(async move |cx| {
        let store = LocalHistory::store_for(root, cx).await;
        let executor = cx.background_executor().clone();
        let session = Arc::clone(&store);
        if let Err(err) = executor.spawn(async move { session.start_session() }).await {
            warn!(?err, "Local history could not start");
        }
        loop {
            executor.timer(RECORD_INTERVAL).await;
            if Arc::strong_count(&feed) == 1 {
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
    .detach();
}
