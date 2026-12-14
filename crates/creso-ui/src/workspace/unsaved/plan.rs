//! Which buffers need a backup, when a backup is due, and what a backup writes. GPUI-free.

use std::collections::HashSet;

use creso_core::DocumentId;

/// What a tab shows, as far as backups are concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TabContent {
    /// A text buffer of a file or an untitled tab.
    Text,
    /// A raster image or video, which has no text buffer.
    Viewer,
    /// A document an extension stores (it has its own storage).
    Extension,
    /// A Markdown preview, which shows another tab's text.
    Preview,
}

/// Whether a tab's buffer must survive a quit, a closed window, or a crash: it has unsaved
/// (`dirty`) text that only the editor holds.
pub(crate) fn needs_backup(dirty: bool, content: TabContent) -> bool {
    dirty && content == TabContent::Text
}

/// Whether a change to a buffer calls for a backup soon: it needs one and no save is about to
/// write it (Instant autosave), or its backup on disk is outdated or no longer needed.
pub(crate) const fn backup_due(needs: bool, save_in_flight: bool, backed_up: bool) -> bool {
    (needs && !save_in_flight) || backed_up
}

/// One buffer of a planned backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlannedBuffer {
    pub(crate) id: DocumentId,
    /// Name of its text file inside the window's slot.
    pub(crate) key: String,
    /// Whether its text must be written (new to the slot, or edited since).
    pub(crate) text_changed: bool,
}

/// The text file name of `id` inside a window's slot.
pub(crate) fn buffer_key(id: DocumentId) -> String {
    format!("d{}", id.raw())
}

/// Plans a backup of the buffers that `needs` one (in tab order). `written` are the buffers
/// whose text is in the slot, `changed` those edited since. `None` when the slot already
/// matches and `pending_removals` is `false`, so nothing is written.
pub(crate) fn plan_backup(
    needs: impl IntoIterator<Item = DocumentId>,
    written: &HashSet<DocumentId>,
    changed: &HashSet<DocumentId>,
    pending_removals: bool,
) -> Option<Vec<PlannedBuffer>> {
    let planned: Vec<PlannedBuffer> = needs
        .into_iter()
        .map(|id| PlannedBuffer {
            id,
            key: buffer_key(id),
            text_changed: !written.contains(&id) || changed.contains(&id),
        })
        .collect();
    let same_buffers =
        planned.len() == written.len() && planned.iter().all(|buffer| !buffer.text_changed);
    (pending_removals || !same_buffers).then_some(planned)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use creso_core::DocumentId;

    use super::{TabContent, backup_due, needs_backup, plan_backup};

    #[test]
    fn only_unsaved_text_buffers_of_the_editor_need_a_backup() {
        assert!(needs_backup(true, TabContent::Text));
        assert!(!needs_backup(false, TabContent::Text), "saved");
        assert!(!needs_backup(true, TabContent::Viewer), "video or image");
        assert!(!needs_backup(true, TabContent::Extension), "extension");
        assert!(!needs_backup(true, TabContent::Preview), "preview");
    }

    #[test]
    fn instant_autosave_needs_no_backup_while_its_save_runs() {
        assert!(!backup_due(true, true, false), "autosave is writing it");
        assert!(
            backup_due(true, false, false),
            "autosave off, failed, or untitled"
        );
        assert!(backup_due(false, false, true), "saved: remove the backup");
        assert!(backup_due(true, true, true), "outdated backup");
        assert!(!backup_due(false, false, false), "nothing to do");
    }

    #[test]
    fn plans_only_what_changed() {
        let (a, b) = (DocumentId::new(1), DocumentId::new(2));
        let written: HashSet<_> = [a, b].into();
        let mut changed = HashSet::new();
        assert_eq!(plan_backup([a, b], &written, &changed, false), None);

        changed.insert(b);
        let planned = plan_backup([a, b], &written, &changed, false).unwrap_or_default();
        let texts: Vec<_> = planned
            .iter()
            .map(|p| (p.key.as_str(), p.text_changed))
            .collect();
        assert_eq!(texts, [("d1", false), ("d2", true)]);
    }

    #[test]
    fn plans_removals_and_new_buffers() {
        let (a, b) = (DocumentId::new(1), DocumentId::new(2));
        let written: HashSet<_> = [a, b].into();
        let none = HashSet::new();
        // `b` was saved or closed: the slot shrinks to `a`, whose file stays.
        let planned = plan_backup([a], &written, &none, false).unwrap_or_default();
        assert_eq!(planned.len(), 1);
        assert!(planned.iter().all(|p| !p.text_changed));
        // Everything saved: an empty plan removes the slot.
        assert_eq!(plan_backup([], &written, &none, false), Some(Vec::new()));
        assert_eq!(plan_backup([], &HashSet::new(), &none, false), None);
        // Adopted slots wait for a write even when nothing changed.
        assert_eq!(
            plan_backup([], &HashSet::new(), &none, true),
            Some(Vec::new())
        );
        let fresh = plan_backup([a], &HashSet::new(), &none, false).unwrap_or_default();
        assert!(fresh.iter().all(|p| p.text_changed));
    }
}
