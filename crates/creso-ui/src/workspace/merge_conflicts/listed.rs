//! Which open files Git lists as conflicted, from the status the workspace already loaded.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use creso_core::{Document, DocumentId};
use creso_git::{CommitNode, RepoSummary};

use crate::workspace::CresoWorkspace;

/// A file in its repository (the project's or a submodule's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RepoFile {
    pub(super) root: PathBuf,
    /// Path from `root`, with `/` as Git writes it.
    pub(super) path: String,
}

impl RepoFile {
    /// Whether `doc` is this file.
    pub(super) fn is_open_as(&self, doc: &Document) -> bool {
        doc_paths(doc).any(|path| relative(&self.root, path).as_deref() == Some(&*self.path))
    }
}

/// The state of a repository's merge. While it stays the same, a file we staged as resolved
/// still belongs to the conflict it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MergePoint {
    in_merge: bool,
    in_rebase: bool,
    head: Option<String>,
}

fn repositories(
    ws: &CresoWorkspace,
) -> impl Iterator<Item = (&RepoSummary, &Arc<Vec<CommitNode>>)> {
    let root = ws
        .git
        .summary
        .as_deref()
        .map(|summary| (summary, &ws.git.history));
    // Submodules first: a file inside one belongs to it, not to the repository around it.
    ws.git
        .submodules
        .iter()
        .map(|sub| (&*sub.summary, &sub.history))
        .chain(root)
}

/// Whether any repository of the workspace has a conflicted file.
pub(super) fn any_conflicts(ws: &CresoWorkspace) -> bool {
    repositories(ws).any(|(summary, _)| !summary.conflicted.is_empty())
}

/// The conflicted file `doc_id` shows, if Git lists it as such.
pub(super) fn conflicted_file(ws: &CresoWorkspace, doc_id: DocumentId) -> Option<RepoFile> {
    if !any_conflicts(ws) {
        return None;
    }
    let doc = ws.tabs.document(doc_id)?;
    repositories(ws).find_map(|(summary, _)| {
        let path = listed_path(summary, doc_paths(doc))?;
        Some(RepoFile {
            root: summary.repo_root.clone(),
            path,
        })
    })
}

pub(super) fn merge_point(ws: &CresoWorkspace, root: &Path) -> Option<MergePoint> {
    let (summary, history) =
        repositories(ws).find(|(summary, _)| summary.repo_root.as_path() == root)?;
    Some(MergePoint {
        in_merge: summary.in_merge,
        in_rebase: summary.in_rebase,
        head: history.first().map(|commit| commit.hash.clone()),
    })
}

fn doc_paths(doc: &Document) -> impl Iterator<Item = &Path> {
    // The repository root is canonical, the path of a tab may lead through a symlink.
    doc.path().into_iter().chain(doc.canonical_path())
}

fn listed_path<'a>(
    summary: &RepoSummary,
    mut paths: impl Iterator<Item = &'a Path>,
) -> Option<String> {
    if summary.conflicted.is_empty() {
        return None;
    }
    paths.find_map(|path| {
        let path = relative(&summary.repo_root, path)?;
        summary
            .conflicted
            .iter()
            .any(|entry| entry.path == path)
            .then_some(path)
    })
}

/// `path` from `root` with `/` separators.
fn relative(root: &Path, path: &Path) -> Option<String> {
    let mut relative = String::new();
    for component in path.strip_prefix(root).ok()?.components() {
        let Component::Normal(part) = component else {
            return None;
        };
        if !relative.is_empty() {
            relative.push('/');
        }
        relative.push_str(part.to_str()?);
    }
    (!relative.is_empty()).then_some(relative)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::relative;

    #[test]
    fn paths_are_compared_the_way_git_writes_them() {
        let root = Path::new("repo").join("sub");
        let file = root.join("src").join("main.rs");
        assert_eq!(relative(&root, &file).as_deref(), Some("src/main.rs"));
        assert_eq!(relative(&root, &root), None);
        assert_eq!(relative(&root, Path::new("repo/other.rs")), None);
        // Files of a project on an SSH host.
        assert_eq!(
            relative(
                Path::new("ssh://host/home/me/repo"),
                Path::new("ssh://host/home/me/repo/a b/c.txt")
            )
            .as_deref(),
            Some("a b/c.txt")
        );
    }
}
