//! Pure, GPUI-free state and formatting helpers for the turn-undo conflict modal.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use creso_agents::LocalSessionId;
use creso_history::{HistoryStore, RevertConflict, RevertPlan};

static NEXT_MODAL_ID: AtomicU64 = AtomicU64::new(1);

fn next_modal_id() -> u64 {
    NEXT_MODAL_ID.fetch_add(1, Ordering::Relaxed)
}

/// What this turn-undo modal is displaying.
enum TurnUndoKind {
    /// Preview of a turn revert that has at least one conflict (and possibly clean files to apply).
    Preview {
        local_id: LocalSessionId,
        /// `None` only while `apply_revert` is actively running.
        plan: Option<RevertPlan>,
        /// Snapshot of planned restore paths kept visible while `apply_revert` runs.
        restore_paths: Vec<PathBuf>,
        /// Snapshot of conflicted files kept visible while `apply_revert` runs.
        conflicts: Vec<RevertConflict>,
        /// Number of shared-change versions noted in the preview.
        shared_changes: usize,
    },
    /// Follow-up list of files that changed on disk between preview and apply.
    LateConflicts { conflicts: Vec<RevertConflict> },
}

/// Pure, GPUI-free state of the turn-undo conflict modal.
pub(super) struct TurnUndoState {
    id: u64,
    kind: TurnUndoKind,
    store: Arc<HistoryStore>,
    restored_paths: BTreeSet<PathBuf>,
    next_history_request: u64,
    loading_history: Option<(u64, PathBuf)>,
    notice: Option<String>,
}

impl TurnUndoState {
    pub(super) fn preview(
        local_id: LocalSessionId,
        plan: RevertPlan,
        store: Arc<HistoryStore>,
    ) -> Self {
        let restore_paths = plan.file_paths().collect();
        let conflicts = plan.conflicts().to_vec();
        let shared_changes = plan.shared_changes();
        Self {
            id: next_modal_id(),
            kind: TurnUndoKind::Preview {
                local_id,
                plan: Some(plan),
                restore_paths,
                conflicts,
                shared_changes,
            },
            store,
            restored_paths: BTreeSet::new(),
            next_history_request: 1,
            loading_history: None,
            notice: None,
        }
    }

    pub(super) fn late_conflicts(store: Arc<HistoryStore>, conflicts: Vec<RevertConflict>) -> Self {
        Self {
            id: next_modal_id(),
            kind: TurnUndoKind::LateConflicts { conflicts },
            store,
            restored_paths: BTreeSet::new(),
            next_history_request: 1,
            loading_history: None,
            notice: None,
        }
    }

    pub(super) const fn id(&self) -> u64 {
        self.id
    }

    pub(super) fn store(&self) -> Arc<HistoryStore> {
        Arc::clone(&self.store)
    }

    pub(super) fn conflict_abs_path(&self, rel_path: &Path) -> PathBuf {
        self.store.root().join(rel_path)
    }

    pub(super) const fn is_applying(&self) -> bool {
        matches!(&self.kind, TurnUndoKind::Preview { plan: None, .. })
    }

    pub(super) const fn is_loading_history(&self) -> bool {
        self.loading_history.is_some()
    }

    pub(super) fn loading_history_path(&self) -> Option<&Path> {
        self.loading_history
            .as_ref()
            .map(|(_, path)| path.as_path())
    }

    pub(super) fn matches_history_request(&self, modal_id: u64, request_id: u64) -> bool {
        self.id == modal_id
            && !self.is_applying()
            && self
                .loading_history
                .as_ref()
                .is_some_and(|(id, _)| *id == request_id)
    }

    pub(super) fn begin_loading_history(&mut self, rel_path: PathBuf) -> Option<(u64, u64)> {
        if self.is_applying() || self.is_loading_history() {
            return None;
        }
        let request_id = self.next_history_request;
        self.next_history_request = self.next_history_request.wrapping_add(1);
        self.loading_history = Some((request_id, rel_path));
        self.notice = None;
        Some((self.id, request_id))
    }

    pub(super) fn clear_loading_history(&mut self) {
        self.loading_history = None;
    }

    pub(super) fn mark_restored(&mut self, rel_path: PathBuf) {
        self.restored_paths.insert(rel_path);
        self.notice = None;
        self.loading_history = None;
    }

    pub(super) const fn restored_paths(&self) -> &BTreeSet<PathBuf> {
        &self.restored_paths
    }

    #[cfg(test)]
    pub(super) fn is_restored(&self, rel_path: &Path) -> bool {
        self.restored_paths.contains(rel_path)
    }

    pub(super) fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub(super) fn set_notice(&mut self, notice: Option<String>) {
        self.notice = notice;
    }

    pub(super) fn restore_paths(&self) -> &[PathBuf] {
        match &self.kind {
            TurnUndoKind::Preview { restore_paths, .. } => restore_paths,
            TurnUndoKind::LateConflicts { .. } => &[],
        }
    }

    pub(super) fn conflicts(&self) -> &[RevertConflict] {
        match &self.kind {
            TurnUndoKind::Preview { conflicts, .. } | TurnUndoKind::LateConflicts { conflicts } => {
                conflicts
            }
        }
    }

    pub(super) const fn shared_changes(&self) -> usize {
        match &self.kind {
            TurnUndoKind::Preview { shared_changes, .. } => *shared_changes,
            TurnUndoKind::LateConflicts { .. } => 0,
        }
    }

    pub(super) const fn has_apply_action(&self) -> bool {
        matches!(
            &self.kind,
            TurnUndoKind::Preview { restore_paths, .. } if !restore_paths.is_empty()
        )
    }

    pub(super) fn take_apply_payload(
        &mut self,
    ) -> Option<(LocalSessionId, RevertPlan, Arc<HistoryStore>)> {
        if self.is_loading_history() {
            return None;
        }
        let TurnUndoKind::Preview { local_id, plan, .. } = &mut self.kind else {
            return None;
        };
        let plan = plan.take()?;
        Some((*local_id, plan, Arc::clone(&self.store)))
    }

    pub(super) fn title(&self) -> String {
        match &self.kind {
            TurnUndoKind::Preview { restore_paths, .. } => {
                modal_title_for_preview(restore_paths.len())
            }
            TurnUndoKind::LateConflicts { .. } => String::from(tr!(
                "local_history.turn_undo_modal.some_files_changed_during_the_undo"
            )),
        }
    }

    pub(super) fn subtitle(&self) -> String {
        modal_subtitle(
            self.restore_paths().len(),
            self.conflicts().len(),
            self.restored_paths.len(),
        )
    }
}

/// Pure title helper for preview modals.
pub(crate) fn modal_title_for_preview(restore_count: usize) -> String {
    match restore_count {
        0 => String::from(tr!(
            "local_history.turn_undo_modal.these_changes_cannot_be_undone"
        )),
        1 => String::from(tr!(
            "local_history.turn_undo_modal.undo_this_messages_changes_in_1"
        )),
        n => tr!(
            "local_history.turn_undo_modal.undo_this_messages_changes_in_files",
            n
        ),
    }
}

/// Pure subtitle summary for the turn-undo modal header.
pub(crate) fn modal_subtitle(
    restore_count: usize,
    conflict_count: usize,
    handled_count: usize,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    if restore_count > 0 {
        parts.push(tr!(
            "local_history.turn_undo_modal.to_restore",
            restore_count
        ));
    }
    if conflict_count > 0 {
        parts.push(tr_n!(
            "local_history.turn_undo_modal.skipped",
            conflict_count
        ));
    }
    if handled_count > 0 {
        parts.push(tr!(
            "local_history.turn_undo_modal.restored_in_history",
            handled_count
        ));
    }
    parts.push(String::from(tr!("local_history.shared.esc")));
    parts.join(" · ")
}
