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

/// Whether a tab's unsaved edits need a Save or Discard answer before its window closes, the app
/// quits, or the project switches: they are `dirty` and no backup covers them (edits a viewer
/// such as a PDF editor holds, documents an extension stores). Previews show another tab's text.
pub(crate) const fn needs_save_decision(dirty: bool, content: TabContent) -> bool {
    dirty && matches!(content, TabContent::Viewer | TabContent::Extension)
}

/// What is about to drop the tabs that need a Save or Discard answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeaveReason {
    /// The window closes.
    CloseWindow,
    /// The app quits.
    Quit,
    /// The window opens another project.
    SwitchProject,
    /// The Explorer deletes the files or a folder that holds them.
    Delete,
}

/// Labels of the Save and Discard buttons of the dialog asking before `reason`.
pub(crate) fn save_decision_buttons(reason: LeaveReason) -> (&'static str, &'static str) {
    match reason {
        LeaveReason::Delete => (
            tr!("workspace.plan.save_delete"),
            tr!("workspace.plan.discard_delete"),
        ),
        LeaveReason::CloseWindow | LeaveReason::Quit | LeaveReason::SwitchProject => {
            (tr!("common.save"), tr!("common.discard"))
        }
    }
}

/// How many file names the Save or Discard dialog lists before it counts the rest.
const LISTED_NAMES: usize = 8;

/// Title and body of the dialog asking whether to save the `names` tabs before `reason`.
pub(crate) fn save_decision_text(reason: LeaveReason, names: &[String]) -> (String, String) {
    let title = String::from(match reason {
        LeaveReason::CloseWindow => tr!("workspace.plan.save_changes_before_closing_the_window"),
        LeaveReason::Quit => tr!("workspace.plan.save_changes_before_quitting"),
        LeaveReason::SwitchProject => {
            tr!("workspace.plan.save_changes_before_switching_projects")
        }
        LeaveReason::Delete => tr!("workspace.plan.save_changes_before_deleting"),
    });
    let intro = match names {
        [name] => tr!("workspace.plan.has_changes_that_are_not_saved", name),
        _ => String::from(tr!("workspace.plan.these_files_have_changes_that_are")),
    };
    let mut lines = vec![intro];
    if names.len() > 1 {
        lines.extend(
            names
                .iter()
                .take(LISTED_NAMES)
                .map(|name| format!("• {name}")),
        );
        let rest = names.len().saturating_sub(LISTED_NAMES);
        if rest > 0 {
            lines.push(tr!("workspace.plan.and_more", rest));
        }
    }
    let outro = match reason {
        LeaveReason::Delete => {
            tr!("workspace.plan.save_writes_them_before_the_delete")
        }
        LeaveReason::CloseWindow | LeaveReason::Quit | LeaveReason::SwitchProject => {
            tr!("workspace.plan.they_cannot_be_restored_later_if")
        }
    };
    let detail = format!("{}\n\n{outro}", lines.join("\n"));
    (title, detail)
}

/// The state of a Save answered in the Save or Discard dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveProgress {
    /// Saves are still running.
    Wait,
    /// Everything was saved: the close, quit, or switch goes on.
    Saved,
    /// A save failed (or never finished): nothing closes.
    Failed,
}

/// Where a Save stands: `any_dirty` tabs remain, `busy` saves still run, `timed_out` after the
/// longest wait.
pub(crate) const fn save_progress(any_dirty: bool, busy: bool, timed_out: bool) -> SaveProgress {
    if !any_dirty {
        SaveProgress::Saved
    } else if busy && !timed_out {
        SaveProgress::Wait
    } else {
        SaveProgress::Failed
    }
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

    mod decision;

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
