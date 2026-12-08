//! Project Search → Replace All in open tabs, without copying them on the UI thread.
//!
//! The UI thread only takes an O(1) rope snapshot of each open tab. Turning the snapshots into
//! text and searching them runs on the background executor; the UI thread then applies the
//! tabs that changed (see `confirm_project_replace_all`).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use creso_core::{DocumentId, Rope};
use creso_projects::replace_all_in_text;

pub(super) struct ProjectReplaceRequest {
    pub(super) root: PathBuf,
    pub(super) query: String,
    pub(super) replacement: String,
    pub(super) case_sensitive: bool,
    pub(super) respect_gitignore: bool,
    pub(super) include: String,
    pub(super) exclude: String,
}

impl ProjectReplaceRequest {
    /// Replaces every match in `text`. Returns the new text and the match count, or `None` when
    /// nothing changes.
    pub(super) fn replace_in(&self, text: &str) -> Option<(String, usize)> {
        let (replaced, count) =
            replace_all_in_text(text, &self.query, &self.replacement, self.case_sensitive);
        (count > 0 && replaced != text).then_some((replaced, count))
    }
}

/// An open tab's text, captured in O(1) on the UI thread.
pub(super) struct OpenBufferSnapshot {
    pub(super) doc_id: DocumentId,
    pub(super) text: Rope,
    /// Editor revision the snapshot shows; `None` when an edit was still being synced.
    pub(super) revision: Option<u64>,
}

/// What the background pass found in one open tab.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct OpenBufferOutcome {
    pub(super) revision: Option<u64>,
    /// New text and match count, or `None` when the tab has no match.
    pub(super) replaced: Option<(String, usize)>,
}

/// Open tabs Replace All went through: the disk pass skips them.
#[derive(Default)]
pub(super) struct OpenBufferReplaceResult {
    pub(super) skip_paths: HashSet<PathBuf>,
    pub(super) files_changed: usize,
    pub(super) replacements: usize,
}

/// Runs the replace over the snapshots (on the background executor).
pub(super) fn replace_in_snapshots(
    request: &ProjectReplaceRequest,
    snapshots: Vec<OpenBufferSnapshot>,
) -> HashMap<DocumentId, OpenBufferOutcome> {
    snapshots
        .into_iter()
        .map(|snapshot| {
            let replaced = request.replace_in(&snapshot.text.to_string());
            let outcome = OpenBufferOutcome {
                revision: snapshot.revision,
                replaced,
            };
            (snapshot.doc_id, outcome)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use creso_core::{DocumentId, Rope};

    use super::{
        OpenBufferOutcome, OpenBufferSnapshot, ProjectReplaceRequest, replace_in_snapshots,
    };

    fn request(query: &str, replacement: &str) -> ProjectReplaceRequest {
        ProjectReplaceRequest {
            root: "/project".into(),
            query: query.to_owned(),
            replacement: replacement.to_owned(),
            case_sensitive: true,
            respect_gitignore: true,
            include: String::new(),
            exclude: String::new(),
        }
    }

    #[test]
    fn snapshots_are_replaced_with_their_revision() {
        let (first, second) = (DocumentId::new(1), DocumentId::new(2));
        let snapshots = vec![
            OpenBufferSnapshot {
                doc_id: first,
                text: Rope::from_str("old and old\n"),
                revision: Some(3),
            },
            OpenBufferSnapshot {
                doc_id: second,
                text: Rope::from_str("nothing here\n"),
                revision: None,
            },
        ];

        let outcomes = replace_in_snapshots(&request("old", "new"), snapshots);

        assert_eq!(
            outcomes.get(&first),
            Some(&OpenBufferOutcome {
                revision: Some(3),
                replaced: Some(("new and new\n".to_owned(), 2)),
            })
        );
        assert_eq!(
            outcomes.get(&second),
            Some(&OpenBufferOutcome {
                revision: None,
                replaced: None,
            })
        );
    }

    #[test]
    fn replacing_a_match_with_itself_changes_nothing() {
        assert_eq!(request("same", "same").replace_in("same text"), None);
        assert_eq!(request("x", "y").replace_in("no match"), None);
    }
}
