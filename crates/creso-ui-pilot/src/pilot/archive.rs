//! Archiving Pilot results and restoring them.
//!
//! The archive is read from disk once, when the Pilot view opens. Changes are applied in memory
//! at once (same logic as on disk, [`creso_pilot::apply_archive_op`]) and saved in the
//! background one after another, in click order. A failed save shows the error and reloads
//! both lists from disk.

use creso_kit::Context;
use creso_pilot::{ArchiveOp, IssueResult, MAX_RESULTS, apply_archive_op};

use super::project::PilotProject;

/// Archived results in memory.
#[derive(Debug, Default)]
pub(crate) enum ArchiveState {
    /// The Pilot view was not opened yet.
    #[default]
    NotLoaded,
    /// Being read from disk.
    Loading,
    /// Archived results, oldest first.
    Loaded(Vec<IssueResult>),
    /// The archive file could not be read: archive actions stay hidden.
    Failed,
}

impl ArchiveState {
    /// The archived results once loaded.
    pub(crate) fn loaded(&self) -> Option<&[IssueResult]> {
        match self {
            Self::Loaded(archive) => Some(archive),
            Self::NotLoaded | Self::Loading | Self::Failed => None,
        }
    }
}

impl PilotProject {
    /// Loads the archived results once, in the background.
    pub(crate) fn ensure_archive_loaded(&mut self, cx: &Context<'_, Self>) {
        if !matches!(self.archive, ArchiveState::NotLoaded) {
            return;
        }
        self.archive = ArchiveState::Loading;
        let store = self.store.clone();
        let task = cx
            .background_executor()
            .spawn(async move { store.load_archive() });
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            let _ = this.update(cx, |pilot, cx| {
                match loaded {
                    Ok(archive) => pilot.archive = ArchiveState::Loaded(archive),
                    Err(err) => {
                        tracing::warn!(%err, "Could not read the archived Pilot results");
                        pilot.archive = ArchiveState::Failed;
                        pilot.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Moves results to the archive (one row, or every result for "Archive all").
    pub(crate) fn archive_results(&mut self, items: Vec<IssueResult>, cx: &mut Context<'_, Self>) {
        if !items.is_empty() {
            self.apply_archive(ArchiveOp::Archive(items), cx);
        }
    }

    /// Moves an archived result back to the results list.
    pub(crate) fn restore_result(&mut self, item: IssueResult, cx: &mut Context<'_, Self>) {
        self.apply_archive(ArchiveOp::Restore(item), cx);
    }

    /// Applies `op` in memory and queues its save. Does nothing until the archive is loaded
    /// (the view only offers archive actions then).
    fn apply_archive(&mut self, op: ArchiveOp, cx: &mut Context<'_, Self>) {
        let ArchiveState::Loaded(archive) = &mut self.archive else {
            return;
        };
        if !apply_archive_op(&op, &mut self.results, archive, MAX_RESULTS) {
            return;
        }
        self.archive_ops.push_back(op);
        if self.archive_save.is_none() {
            self.save_next_archive_op(cx);
        }
        self.changed(cx);
    }

    /// Saves the oldest queued change; the next one starts when it is done.
    fn save_next_archive_op(&mut self, cx: &Context<'_, Self>) {
        let Some(op) = self.archive_ops.pop_front() else {
            self.archive_save = None;
            return;
        };
        let store = self.store.clone();
        let task = cx
            .background_executor()
            .spawn(async move { store.update_archive(&op) });
        self.archive_save = Some(cx.spawn(async move |this, cx| {
            let saved = task.await;
            let _ = this.update(cx, |pilot, cx| {
                if let Err(err) = saved {
                    pilot.error = Some(err.to_string());
                    // What is left was applied to lists that are now reloaded from disk.
                    pilot.archive_ops.clear();
                    pilot.reload_results(cx);
                }
                pilot.save_next_archive_op(cx);
            });
        }));
    }

    /// Re-reads both lists after a failed save, so the view shows what is on disk.
    fn reload_results(&self, cx: &Context<'_, Self>) {
        let store = self.store.clone();
        let task = cx
            .background_executor()
            .spawn(async move { (store.load_results(), store.load_archive()) });
        cx.spawn(async move |this, cx| {
            let (results, archive) = task.await;
            let _ = this.update(cx, |pilot, cx| {
                match results {
                    Ok(results) => pilot.results = results,
                    Err(err) => tracing::warn!(%err, "Could not read the Pilot results"),
                }
                pilot.archive = archive.map_or(ArchiveState::Failed, ArchiveState::Loaded);
                pilot.changed(cx);
            });
        })
        .detach();
    }
}
