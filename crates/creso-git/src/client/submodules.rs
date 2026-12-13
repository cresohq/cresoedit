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
        if creso_ssh::is_remote(&current.root) {
            // Submodules of remote repositories are not discovered yet.
            return;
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
        .trim_start_matches("./")
        .trim_end_matches('/')
        .to_owned()
}

#[cfg(test)]
mod tests;
