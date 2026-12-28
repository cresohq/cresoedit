//! Knowledge about file contents before the first change observed in this app session.
//!
//! When a project is a Git repository, its status is captured once when recording starts. Files
//! that were clean at that moment still match the `HEAD` commit recorded alongside it, so their
//! earlier content can be read from Git lazily, the first time they change. Files that were
//! already modified are read immediately while seeding.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use creso_git::GitRepo;
use tracing::debug;

use crate::fsutil::{DiskText, text_from_bytes};

/// Repository state captured when local history started recording.
#[derive(Debug, Clone)]
pub(crate) struct GitBaseline {
    repo: GitRepo,
    commit: Option<String>,
    /// Project root relative to the repository root, `""` or ending in `/`.
    prefix: String,
    /// Project-relative paths that differed from `commit` (or were untracked) when seeded.
    dirty: HashSet<String>,
    /// Directories whose individual files were hidden from Git status.
    unknown_subtrees: HashSet<String>,
}

impl GitBaseline {
    /// Captures `HEAD` and the changed files. Returns `None` outside a Git repository.
    pub(crate) fn capture(root: &Path) -> Option<Self> {
        let repo = GitRepo::discover(root).ok()?;
        let prefix = root
            .canonicalize()
            .ok()?
            .strip_prefix(repo.root())
            .ok()?
            .to_str()?
            .replace('\\', "/");
        let prefix = if prefix.is_empty() {
            prefix
        } else {
            format!("{prefix}/")
        };
        // Also a repository without a commit yet: files are recorded from their first read.
        let commit = repo.head_oid().ok()?;
        let status = repo
            .status()
            .inspect_err(|err| {
                tracing::warn!(
                    %err,
                    "Local history starts without Git: changed files could not be listed"
                );
            })
            .ok()?;
        let entries = status
            .staged
            .iter()
            .chain(&status.unstaged)
            .chain(&status.untracked)
            .chain(&status.conflicted);
        let mut dirty = HashSet::new();
        let mut unknown_subtrees = HashSet::new();
        for entry in entries {
            for path in std::iter::once(&entry.path).chain(entry.original_path.as_ref()) {
                let Some(key) = path.strip_prefix(prefix.as_str()) else {
                    continue;
                };
                if entry.is_submodule || key.ends_with('/') {
                    unknown_subtrees.insert(key.trim_end_matches('/').to_owned());
                } else {
                    dirty.insert(key.to_owned());
                }
            }
        }
        Some(Self {
            repo,
            commit,
            prefix,
            dirty,
            unknown_subtrees,
        })
    }

    /// Files whose content must be read from disk while seeding.
    pub(crate) fn dirty_paths(&self) -> impl Iterator<Item = &str> {
        self.dirty.iter().map(String::as_str)
    }

    /// Content of a clean file at capture time, or `None` when unknown.
    pub(crate) fn content(&self, key: &str, max_bytes: u64) -> Option<DiskText> {
        if self.dirty.contains(key)
            || key
                .match_indices('/')
                .filter_map(|(end, _)| key.get(..end))
                .any(|parent| self.unknown_subtrees.contains(parent))
        {
            return None;
        }
        let repo_path = format!("{}{key}", self.prefix);
        let Some(commit) = &self.commit else {
            return self.missing_content(&repo_path);
        };
        match self.repo.worktree_blob(commit, &repo_path) {
            Ok(Some(bytes)) => match text_from_bytes(bytes, max_bytes) {
                DiskText::Untrackable => None,
                text => Some(text),
            },
            Ok(None) => self.missing_content(&repo_path),
            Err(err) => {
                debug!(?err, key, "Could not read local history baseline from Git");
                None
            }
        }
    }

    fn missing_content(&self, repo_path: &str) -> Option<DiskText> {
        let root = self.repo.root();
        let path = root.join(repo_path);
        // A nested worktree may be hidden from status by ignore rules. Its files are outside
        // the parent repository's baseline even when the parent confirms the path is untracked.
        let nested_or_inaccessible = path
            .ancestors()
            .skip(1)
            .take_while(|parent| *parent != root)
            .any(|parent| match fs::symlink_metadata(parent.join(".git")) {
                Ok(_) => true,
                Err(err) => err.kind() != ErrorKind::NotFound,
            });
        (!nested_or_inaccessible).then_some(DiskText::Missing)
    }

    /// Removes keys Git ignores, so build output never fills the history.
    pub(crate) fn retain_unignored(&self, keys: &mut Vec<String>) {
        if keys.is_empty() {
            return;
        }
        let repo_paths: Vec<String> = keys
            .iter()
            .map(|key| format!("{}{key}", self.prefix))
            .collect();
        match self.repo.ignored_paths(&repo_paths) {
            Ok(ignored) if !ignored.is_empty() => {
                keys.retain(|key| !ignored.contains(&format!("{}{key}", self.prefix)));
            }
            Ok(_) => {}
            Err(err) => debug!(?err, "git check-ignore failed; keeping all changed paths"),
        }
    }
}

/// `.gitignore` rules at the project root, for projects without a repository.
pub(crate) fn retain_unignored_plain(root: &Path, keys: &mut Vec<String>) {
    let (matcher, _) = ignore::gitignore::Gitignore::new(root.join(".gitignore"));
    if matcher.is_empty() {
        return;
    }
    keys.retain(|key| {
        !matcher
            .matched_path_or_any_parents(Path::new(key), false)
            .is_ignore()
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use std::error::Error;
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    use super::{GitBaseline, retain_unignored_plain};
    use crate::fsutil::DiskText;

    pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("git {args:?} failed").into())
        }
    }

    #[test]
    fn reads_clean_files_from_head_and_skips_dirty_ones() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        git(root, &["init", "-q"])?;
        git(root, &["config", "core.autocrlf", "false"])?;
        fs::create_dir(root.join("app"))?;
        fs::write(root.join(".gitignore"), "*.log\n")?;
        fs::write(root.join("app/clean.txt"), "clean\n")?;
        fs::write(root.join("app/dirty.txt"), "old\n")?;
        git(root, &["add", "."])?;
        git(root, &["commit", "-q", "-m", "init"])?;
        fs::write(root.join("app/dirty.txt"), "new\n")?;

        // The project is a subfolder of the repository.
        let baseline = GitBaseline::capture(&root.join("app")).ok_or("no baseline")?;
        assert_eq!(baseline.dirty_paths().collect::<Vec<_>>(), ["dirty.txt"]);
        assert_eq!(
            baseline.content("clean.txt", 1024),
            Some(DiskText::Text("clean\n".into()))
        );
        assert_eq!(baseline.content("dirty.txt", 1024), None);
        assert_eq!(baseline.content("new.txt", 1024), Some(DiskText::Missing));

        let mut keys = vec!["clean.txt".to_owned(), "out.log".to_owned()];
        baseline.retain_unignored(&mut keys);
        assert_eq!(keys, ["clean.txt"]);
        Ok(())
    }

    #[test]
    fn plain_projects_use_the_root_gitignore() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        assert!(GitBaseline::capture(dir.path()).is_none());
        fs::write(dir.path().join(".gitignore"), "out/\n")?;
        let mut keys = vec!["out/a.txt".to_owned(), "src/a.txt".to_owned()];
        retain_unignored_plain(dir.path(), &mut keys);
        assert_eq!(keys, ["src/a.txt"]);
        Ok(())
    }
}
