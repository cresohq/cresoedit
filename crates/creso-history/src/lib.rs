//! Local file history for CresoEdit.
//!
//! Records every version of project files observed on disk (from the editor, agents, tools, or
//! other programs), remembers which agent turn claimed which files, and can
//!
//! - list and restore earlier versions of a file, and
//! - undo the file changes of one agent turn while several agents work in parallel, keeping
//!   everyone else's edits through a line-based three-way merge.
//!
//! Zero UI dependencies; every operation performs blocking I/O and runs off the UI thread.

mod attribution;
mod baseline;
mod blobs;
mod chat_changes;
mod compact;
mod error;
mod fsutil;
mod in_use;
mod log;
mod merge;
mod model;
mod patch;
mod revert;
mod store;
mod takeover;
mod timeline;

pub use chat_changes::ChatFileChange;
pub use error::HistoryError;
pub use model::{Owner, TimelineEntry, TurnRef, VersionSource};
pub use patch::unified_patch;
pub use revert::{RevertConflict, RevertOutcome, RevertPlan};
pub use store::{HistoryLimits, HistoryStore, clear_all, data_root, total_disk_usage};
