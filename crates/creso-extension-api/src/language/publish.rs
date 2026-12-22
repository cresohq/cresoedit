//! Reports a language tool sends on its own, for example problems a language server found
//! seconds after the edit.

use super::{PUBLISH_CAPABILITY, Report};
use crate::session::{Handle, Notifier};

impl Notifier {
    /// Sends `report` for the document `handle` at `revision`, from any thread. It counts like
    /// an answer at that revision: its problems replace the earlier ones, and fields that are
    /// `None` keep what is shown. Pass the revision of the text the report is about. When the
    /// document has changed since, the host moves the problems along with those edits, up to a
    /// few revisions back; colors and decorations count for the newest revision only.
    ///
    /// Returns `false` when the host does not support it ([`PUBLISH_CAPABILITY`]), the report
    /// is larger than [`MAX_NOTIFY`](crate::session::MAX_NOTIFY) or could not be queued.
    ///
    /// Since API 1.
    pub fn publish(&self, handle: Handle, revision: u64, report: &Report) -> bool {
        self.notify(PUBLISH_CAPABILITY, Some(handle), Some(revision), report)
    }
}
