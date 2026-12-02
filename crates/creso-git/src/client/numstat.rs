use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read as _;
use std::path::{Component, Path};

use super::GitRepo;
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

        let pathspecs: Vec<String> = safe_paths
            .iter()
            .map(|path| format!(":(top,literal){path}"))
            .collect();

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

        let tracked_specs: Vec<String> = stats
            .keys()
            .map(|path| format!(":(top,literal){path}"))
            .collect();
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
            let (additions, is_binary) = count_untracked_file(&self.root.join(&entry.path));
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
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;

    fn git(dir: &Path, args: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
        let out = Command::new("git").arg("-C").arg(dir).args(args).output()?;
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
    fn parses_numstat_z_records_including_binary_and_spaces() {
        let raw = b"12\t3\tsrc/my file.rs\x00-\t-\tassets/logo.png\x000\t5\told.txt\x00";
        let parsed = parse_numstat_z(raw);
        assert_eq!(parsed.get("src/my file.rs"), Some(&(12, 3, false)));
        assert_eq!(parsed.get("assets/logo.png"), Some(&(0, 0, true)));
        assert_eq!(parsed.get("old.txt"), Some(&(0, 5, false)));
    }

    #[test]
    fn counts_text_lines_matching_git_numstat() {
        assert_eq!(count_text_lines(b""), 0);
        assert_eq!(count_text_lines(b"one"), 1);
        assert_eq!(count_text_lines(b"one\n"), 1);
        assert_eq!(count_text_lines(b"one\ntwo"), 2);
        assert_eq!(count_text_lines(b"one\ntwo\n"), 2);
    }

    #[test]
    fn computes_diff_stats_for_modified_staged_untracked_and_clean_files()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        git(root, &["init", "-b", "main"])?;
        git(root, &["config", "user.name", "Test"])?;
        git(root, &["config", "user.email", "test@example.com"])?;

        fs::write(root.join("clean.rs"), "fn clean() {}\n")?;
        fs::write(root.join("modified.rs"), "line1\nline2\nline3\n")?;
        fs::write(root.join("staged.rs"), "old\n")?;
        git(root, &["add", "."])?;
        git(root, &["commit", "-m", "init"])?;

        fs::write(root.join("modified.rs"), "line1\nchanged\nline3\nadded\n")?;
        fs::write(root.join("staged.rs"), "new1\nnew2\n")?;
        git(root, &["add", "staged.rs"])?;
        fs::write(root.join("untracked.rs"), "a\nb\nc\n")?;
        fs::write(root.join("bin.dat"), b"\x00\x01\x02")?;

        let repo = GitRepo::discover(root)?;
        let stats = repo.path_diff_stats(&[
            String::from("clean.rs"),
            String::from("modified.rs"),
            String::from("staged.rs"),
            String::from("untracked.rs"),
            String::from("bin.dat"),
            String::from("../escape.rs"),
        ])?;

        assert!(!stats.contains_key("clean.rs"));
        assert!(!stats.contains_key("../escape.rs"));
        assert_eq!(
            stats.get("modified.rs"),
            Some(&FileDiffStat {
                kind: FileChangeKind::Modified,
                additions: 2,
                deletions: 1,
                is_binary: false,
                has_unstaged: true,
                has_staged: false,
            })
        );
        assert_eq!(
            stats.get("staged.rs"),
            Some(&FileDiffStat {
                kind: FileChangeKind::Modified,
                additions: 2,
                deletions: 1,
                is_binary: false,
                has_unstaged: false,
                has_staged: true,
            })
        );
        assert_eq!(
            stats.get("untracked.rs"),
            Some(&FileDiffStat {
                kind: FileChangeKind::Untracked,
                additions: 3,
                deletions: 0,
                is_binary: false,
                has_unstaged: false,
                has_staged: false,
            })
        );
        assert_eq!(
            stats.get("bin.dat"),
            Some(&FileDiffStat {
                kind: FileChangeKind::Untracked,
                additions: 0,
                deletions: 0,
                is_binary: true,
                has_unstaged: false,
                has_staged: false,
            })
        );
        Ok(())
    }
}
