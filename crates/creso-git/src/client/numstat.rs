use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read as _;
use std::path::{Component, Path};

use super::{GitRepo, literal_pathspec};
use crate::GitError;
use crate::parser::parse_porcelain_v2_z;
use crate::types::{FileChangeKind, FileDiffStat};

const MAX_UNTRACKED_STAT_BYTES: u64 = 2 * 1024 * 1024;

impl GitRepo {
    /// Computes Git status and line addition/deletion counts for a specific set of repo-relative
    /// paths relative to `HEAD` (including untracked files).
    ///
    /// Clean/committed paths are omitted from the returned map.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if invoking `git status` fails.
    pub fn path_diff_stats(
        &self,
        rel_paths: &[String],
    ) -> Result<BTreeMap<String, FileDiffStat>, GitError> {
        let safe_paths: Vec<&str> = rel_paths
            .iter()
            .map(String::as_str)
            .filter(|path| is_safe_repo_relative_path(path))
            .collect();
        if safe_paths.is_empty() {
            return Ok(BTreeMap::new());
        }

        let pathspecs: Vec<String> = safe_paths.into_iter().map(literal_pathspec).collect();

        let mut status_args: Vec<&str> = vec![
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--",
        ];
        status_args.extend(pathspecs.iter().map(String::as_str));
        let status_raw = self.run_git(&status_args)?;
        let summary = parse_porcelain_v2_z(self.root.clone(), &status_raw);

        let mut stats: BTreeMap<String, FileDiffStat> = BTreeMap::new();
        for entry in summary.staged {
            stats.insert(
                entry.path,
                FileDiffStat {
                    kind: entry.kind,
                    additions: 0,
                    deletions: 0,
                    is_binary: false,
                    has_unstaged: false,
                    has_staged: true,
                },
            );
        }
        for entry in summary.unstaged {
            stats
                .entry(entry.path)
                .and_modify(|stat| {
                    stat.has_unstaged = true;
                    if stat.kind == FileChangeKind::Modified {
                        stat.kind = entry.kind;
                    }
                })
                .or_insert(FileDiffStat {
                    kind: entry.kind,
                    additions: 0,
                    deletions: 0,
                    is_binary: false,
                    has_unstaged: true,
                    has_staged: false,
                });
        }
        for entry in summary.conflicted {
            stats
                .entry(entry.path)
                .and_modify(|stat| {
                    stat.kind = FileChangeKind::Conflicted;
                    stat.has_unstaged = true;
                })
                .or_insert(FileDiffStat {
                    kind: FileChangeKind::Conflicted,
                    additions: 0,
                    deletions: 0,
                    is_binary: false,
                    has_unstaged: true,
                    has_staged: false,
                });
        }

        let tracked_specs: Vec<String> = stats.keys().map(|path| literal_pathspec(path)).collect();
        if !tracked_specs.is_empty() {
            let numstat = self.read_tracked_numstat(&tracked_specs);
            for (path, (additions, deletions, is_binary)) in numstat {
                if let Some(stat) = stats.get_mut(&path) {
                    stat.additions = additions;
                    stat.deletions = deletions;
                    stat.is_binary = is_binary;
                }
            }
        }

        for entry in summary.untracked {
            let (additions, is_binary) = if creso_ssh::is_remote(&self.root) {
                // Counting lines would read every untracked file over the network.
                (0, false)
            } else {
                count_untracked_file(&self.root.join(&entry.path))
            };
            stats.insert(
                entry.path,
                FileDiffStat {
                    kind: FileChangeKind::Untracked,
                    additions,
                    deletions: 0,
                    is_binary,
                    has_unstaged: false,
                    has_staged: false,
                },
            );
        }

        Ok(stats)
    }

    fn read_tracked_numstat(&self, pathspecs: &[String]) -> BTreeMap<String, (usize, usize, bool)> {
        let mut head_args: Vec<&str> =
            vec!["diff", "--numstat", "--no-renames", "-z", "HEAD", "--"];
        head_args.extend(pathspecs.iter().map(String::as_str));
        if let Ok(raw) = self.run_git(&head_args) {
            return parse_numstat_z(&raw);
        }

        // Unborn repository (no HEAD yet): combine staged and unstaged numstat.
        let mut combined: BTreeMap<String, (usize, usize, bool)> = BTreeMap::new();
        for extra in [Some("--cached"), None] {
            let mut args: Vec<&str> = vec!["diff", "--numstat", "--no-renames", "-z"];
            if let Some(flag) = extra {
                args.push(flag);
            }
            args.push("--");
            args.extend(pathspecs.iter().map(String::as_str));
            if let Ok(raw) = self.run_git(&args) {
                for (path, (add, del, bin)) in parse_numstat_z(&raw) {
                    combined
                        .entry(path)
                        .and_modify(|(a, d, b)| {
                            *a = a.saturating_add(add);
                            *d = d.saturating_add(del);
                            *b |= bin;
                        })
                        .or_insert((add, del, bin));
                }
            }
        }
        combined
    }
}

fn is_safe_repo_relative_path(rel_path: &str) -> bool {
    let path = Path::new(rel_path);
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn parse_numstat_z(raw: &[u8]) -> BTreeMap<String, (usize, usize, bool)> {
    let mut out = BTreeMap::new();
    for record in raw.split(|&b| b == 0) {
        if record.is_empty() {
            continue;
        }
        let line = String::from_utf8_lossy(record);
        let mut parts = line.splitn(3, '\t');
        let (Some(add_str), Some(del_str), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if path.is_empty() {
            continue;
        }
        if add_str == "-" || del_str == "-" {
            out.insert(path.to_owned(), (0, 0, true));
        } else if let (Ok(add), Ok(del)) = (add_str.parse::<usize>(), del_str.parse::<usize>()) {
            out.insert(path.to_owned(), (add, del, false));
        }
    }
    out
}

fn count_untracked_file(path: &Path) -> (usize, bool) {
    let Ok(file) = File::open(path) else {
        return (0, false);
    };
    let mut buf = Vec::new();
    if file
        .take(MAX_UNTRACKED_STAT_BYTES.saturating_add(1))
        .read_to_end(&mut buf)
        .is_err()
    {
        return (0, false);
    }
    if buf.len() as u64 > MAX_UNTRACKED_STAT_BYTES || buf.contains(&0) {
        return (0, true);
    }
    (count_text_lines(&buf), false)
}

fn count_text_lines(bytes: &[u8]) -> usize {
    if bytes.is_empty() {
        return 0;
    }
    let parts = bytes.split(|&b| b == b'\n').count();
    parts.saturating_sub(usize::from(bytes.last() == Some(&b'\n')))
}

#[cfg(test)]
mod tests;
