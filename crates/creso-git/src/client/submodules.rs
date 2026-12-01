//! Recursive discovery of initialized Git submodules under a parent repository.

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;

use super::GitRepo;
use crate::SubmoduleInfo;

/// Maximum recursion depth when walking nested submodules to guard against symlink/config loops.
const MAX_SUBMODULE_DEPTH: usize = 4;

impl GitRepo {
    /// Discovers all initialized Git submodules under this repository (recursively up to
    /// 4 nesting levels).
    ///
    /// Reads `.gitmodules` directly via `git config` — independent of `ignore = dirty` or
    /// `ignore = all` settings that hide dirty submodules from parent `git status` — and also
    /// probes any `extra_rel_paths` (such as gitlinks reported by `git status`).
    ///
    /// Uninitialized submodule directories (missing a `.git` file/directory) are skipped without
    /// spawning Git.
    pub fn discover_submodules(&self, extra_rel_paths: &[String]) -> Vec<(SubmoduleInfo, Self)> {
        let mut visited = HashSet::new();
        visited.insert(self.root.clone());
        let mut found = Vec::new();
        self.collect_submodules(self, extra_rel_paths, 0, &mut visited, &mut found);
        found.sort_by(|(a, _), (b, _)| a.rel_path.cmp(&b.rel_path));
        found
    }

    fn collect_submodules(
        &self,
        current: &Self,
        extra_rel_paths: &[String],
        depth: usize,
        visited: &mut HashSet<PathBuf>,
        out: &mut Vec<(SubmoduleInfo, Self)>,
    ) {
        if depth >= MAX_SUBMODULE_DEPTH {
            return;
        }

        let mut candidates = BTreeSet::new();
        for path in extra_rel_paths {
            let normalized = normalize_submodule_rel_path(path);
            if !normalized.is_empty() {
                candidates.insert(normalized);
            }
        }
        if current.root.join(".gitmodules").is_file()
            && let Ok(stdout) = current.run_git(&[
                "config",
                "--file",
                ".gitmodules",
                "--null",
                "--get-regexp",
                r"^submodule\..*\.path$",
            ])
        {
            for path in parse_gitmodules_paths_z(&stdout) {
                candidates.insert(path);
            }
        }

        for rel in candidates {
            let full = current.root.join(&rel);
            if !full.is_dir() || !full.join(".git").exists() {
                continue;
            }
            let Ok(sub_repo) = Self::discover(&full) else {
                continue;
            };
            if sub_repo.root == current.root || !sub_repo.root.starts_with(&self.root) {
                continue;
            }
            if !visited.insert(sub_repo.root.clone()) {
                continue;
            }
            let Some(top_rel) = self.relative_path(sub_repo.root()) else {
                continue;
            };
            let info = SubmoduleInfo {
                rel_path: top_rel,
                root: sub_repo.root.clone(),
            };
            self.collect_submodules(&sub_repo, &[], depth + 1, visited, out);
            out.push((info, sub_repo));
        }
    }
}

/// Parses NUL-delimited output of `git config --file .gitmodules --null --get-regexp '^submodule\..*\.path$'`.
pub(crate) fn parse_gitmodules_paths_z(raw: &[u8]) -> Vec<String> {
    let mut paths = Vec::new();
    for record in raw.split(|byte| *byte == 0) {
        if record.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(record);
        let Some((_, value)) = text.split_once('\n') else {
            continue;
        };
        let normalized = normalize_submodule_rel_path(value);
        if !normalized.is_empty() {
            paths.push(normalized);
        }
    }
    paths
}

fn normalize_submodule_rel_path(raw: &str) -> String {
    raw.trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    use super::{GitRepo, parse_gitmodules_paths_z};

    fn run_git_cmd(dir: &Path, args: &[&str]) -> Result<(), Box<dyn Error>> {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .env("GIT_AUTHOR_NAME", "Tester")
            .env("GIT_AUTHOR_EMAIL", "tester@example.com")
            .env("GIT_COMMITTER_NAME", "Tester")
            .env("GIT_COMMITTER_EMAIL", "tester@example.com")
            .args(args)
            .output()?;
        if !out.status.success() {
            return Err(format!(
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            )
            .into());
        }
        Ok(())
    }

    #[test]
    fn parses_gitmodules_null_output() {
        let raw = b"submodule.vendor/lib.path\nvendor/lib\0submodule.ui.path\n./packages/ui/\0";
        let paths = parse_gitmodules_paths_z(raw);
        assert_eq!(paths, vec!["vendor/lib", "packages/ui"]);
    }

    #[test]
    fn discovers_initialized_and_ignores_uninitialized_or_ignored_dirty_submodules()
    -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let upstream_sub = temp.path().join("upstream-sub");
        fs::create_dir_all(&upstream_sub)?;
        run_git_cmd(&upstream_sub, &["init", "-b", "main"])?;
        fs::write(upstream_sub.join("lib.rs"), "pub fn v() -> i32 { 1 }\n")?;
        run_git_cmd(&upstream_sub, &["add", "."])?;
        run_git_cmd(&upstream_sub, &["commit", "-m", "init sub"])?;

        let parent = temp.path().join("parent");
        fs::create_dir_all(&parent)?;
        run_git_cmd(&parent, &["init", "-b", "main"])?;
        fs::write(parent.join("README.md"), "# parent\n")?;
        run_git_cmd(&parent, &["add", "."])?;
        run_git_cmd(&parent, &["commit", "-m", "init parent"])?;

        // Add an initialized submodule and mark it `ignore = all` in .gitmodules so parent
        // `git status` hides its changes — direct submodule discovery must still find it.
        run_git_cmd(
            &parent,
            &[
                "-c",
                "protocol.file.allow=always",
                "submodule",
                "add",
                upstream_sub.to_str().ok_or("non-utf8 path")?,
                "libs/sub",
            ],
        )?;
        run_git_cmd(
            &parent,
            &[
                "config",
                "--file",
                ".gitmodules",
                "submodule.libs/sub.ignore",
                "all",
            ],
        )?;
        // Also record an uninitialized submodule entry (empty dir, no .git) to ensure we skip it.
        fs::create_dir_all(parent.join("libs/uninit"))?;
        run_git_cmd(
            &parent,
            &[
                "config",
                "--file",
                ".gitmodules",
                "submodule.libs/uninit.path",
                "libs/uninit",
            ],
        )?;
        run_git_cmd(&parent, &["add", ".gitmodules"])?;
        run_git_cmd(&parent, &["commit", "-m", "add submodule"])?;

        // Modify a file inside the submodule.
        fs::write(parent.join("libs/sub/lib.rs"), "pub fn v() -> i32 { 2 }\n")?;
        fs::write(parent.join("libs/sub/new.rs"), "// untracked\n")?;

        let parent_repo = GitRepo::discover(&parent)?;
        let parent_summary = parent_repo.status()?;
        // Parent status hides it because of `ignore = all`.
        assert_eq!(parent_summary.unstaged, Vec::new());

        let subs = parent_repo.discover_submodules(&[]);
        assert_eq!(subs.len(), 1);
        let (info, sub_repo) = subs.first().ok_or("missing discovered submodule")?;
        assert_eq!(info.rel_path, "libs/sub");
        assert_eq!(sub_repo.root(), parent.join("libs/sub").canonicalize()?);

        let sub_summary = sub_repo.status()?;
        assert_eq!(sub_summary.unstaged.len(), 1);
        assert_eq!(sub_summary.untracked.len(), 1);

        // Timed git helper succeeds on fast commands and aborts hung commands cleanly.
        let fast = parent_repo.run_git_with_timeout(
            &["rev-parse", "--is-inside-work-tree"],
            std::time::Duration::from_secs(5),
        )?;
        assert_eq!(String::from_utf8_lossy(&fast).trim(), "true");
        let timed_out = parent_repo.run_git_with_timeout(
            &["-c", "alias.hang=!sleep 5", "hang"],
            std::time::Duration::from_millis(100),
        );
        assert!(timed_out.is_err());
        Ok(())
    }
}
