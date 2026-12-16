//! Project Search → Replace All in open tabs, without copying them on the UI thread.
//!
//! The UI thread only takes an O(1) rope snapshot of each open tab. Turning the snapshots into
//! text and searching them runs on the background executor; the UI thread then applies the
//! tabs that changed (see `confirm_project_replace_all`).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use creso_core::{DocumentId, Rope};
use creso_projects::{SearchOptions, SearchPattern, SearchPatternError};

pub(super) struct ProjectReplaceRequest {
    pub(super) root: PathBuf,
    pub(super) query: String,
    pub(super) replacement: String,
    pub(super) options: SearchOptions,
    pub(super) respect_gitignore: bool,
    pub(super) include: String,
    pub(super) exclude: String,
}

pub(super) struct ScopedBuffers {
    pub(super) outcomes: HashMap<DocumentId, OpenBufferOutcome>,
    pub(super) scope: HashSet<PathBuf>,
}

impl ProjectReplaceRequest {
    fn filters(&self) -> creso_projects::SearchFileFilters<'_> {
        creso_projects::SearchFileFilters {
            include: &self.include,
            exclude: &self.exclude,
            respect_gitignore: self.respect_gitignore,
        }
    }
    pub(super) fn replace_disk(
        &self,
        pattern: &SearchPattern,
        skip: &HashSet<PathBuf>,
    ) -> Result<creso_projects::ProjectTextReplaceSummary, creso_projects::SearchPathFilterError>
    {
        creso_projects::replace_project_text(
            &self.root,
            pattern,
            &self.replacement,
            self.filters(),
            skip,
        )
    }

    pub(super) fn prepare_buffers(
        &self,
        paths: Vec<(DocumentId, PathBuf)>,
        mut snapshots: Vec<OpenBufferSnapshot>,
    ) -> Result<(SearchPattern, ScopedBuffers), String> {
        let pattern = self.pattern().map_err(|e| e.to_string())?;
        let scope = creso_projects::scoped_replace_paths(
            &self.root,
            self.filters(),
            paths.iter().map(|(_, path)| path.clone()).collect(),
        )
        .map_err(|e| e.to_string())?;
        let eligible: HashSet<_> = paths
            .into_iter()
            .filter_map(|(id, path)| scope.contains(&path).then_some(id))
            .collect();
        snapshots.retain(|snapshot| eligible.contains(&snapshot.doc_id));
        let outcomes = replace_in_snapshots(self, &pattern, snapshots);
        Ok((pattern, ScopedBuffers { outcomes, scope }))
    }

    /// The query compiled with the search options, like Project Search compiles it.
    pub(super) fn pattern(&self) -> Result<SearchPattern, SearchPatternError> {
        SearchPattern::from_field(&self.query, self.options)
    }

    /// Replaces every match of `pattern` in `text`. Returns the new text and the match count, or
    /// `None` when nothing changes.
    pub(super) fn replace_in(
        &self,
        pattern: &SearchPattern,
        text: &str,
    ) -> Option<(String, usize)> {
        let (replaced, count) = pattern.replace_all(text, &self.replacement);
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
    pattern: &SearchPattern,
    snapshots: Vec<OpenBufferSnapshot>,
) -> HashMap<DocumentId, OpenBufferOutcome> {
    snapshots
        .into_iter()
        .map(|snapshot| {
            let replaced = request.replace_in(pattern, &snapshot.text.to_string());
            let outcome = OpenBufferOutcome {
                revision: snapshot.revision,
                replaced,
            };
            (snapshot.doc_id, outcome)
        })
        .collect()
}

#[cfg(test)]
mod tests;
