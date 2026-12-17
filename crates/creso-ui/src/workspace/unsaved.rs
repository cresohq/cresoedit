//! Backs up this window's unsaved tabs so a quit, a closed window, a project switch, or a crash
//! never loses text, and brings them back when the project (or a window without one) opens.
//!
//! Free when unused: nothing runs while every tab is saved. An edit schedules one delayed
//! backup only when the buffer needs one and no Instant-autosave save is about to write it; the
//! backup snapshots the buffers in O(1) and the writer (see [`crate::unsaved_backups`]) writes
//! only the texts that changed, on the background executor. The workspace hooks are in
//! `autosave.rs`.

mod guard;
pub(super) mod plan;

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use creso_core::{DocumentId, SlotId};
use gpui_kit::Task;

/// How long after the first unbacked edit the backup is written. Bounds what a crash can lose.
pub(super) const BACKUP_DELAY: Duration = Duration::from_millis(1500);

/// This window's backup slot and what is in it.
#[derive(Default)]
pub(crate) struct UnsavedTracker {
    /// The window's slot, created by the first backup.
    pub(super) slot: Option<SlotId>,
    /// Project the slot's buffers belong to (`None`: a window without a project).
    pub(super) project: Option<PathBuf>,
    /// Buffers whose text is in the slot.
    pub(super) written: HashSet<DocumentId>,
    /// Written buffers edited since.
    pub(super) changed: HashSet<DocumentId>,
    /// Slots adopted from closed windows: removed once their buffers are in this slot.
    pub(super) adopted: Vec<SlotId>,
    /// The delayed backup, while one is scheduled.
    pub(super) timer: Option<Task<()>>,
    /// The Save or Discard dialog of a close, quit, or project switch is open.
    pub(super) asking: bool,
    /// The project switch that starts now was answered with Save or Discard already.
    pub(super) leave_confirmed: bool,
}
