//! Pure Rust parsers for `git status --porcelain=v2`, unified untracked patches, and gutter marks.

use std::path::PathBuf;

use similar::{ChangeTag, TextDiff};

use crate::{
    BranchInfo, CommitNode, FileChangeKind, GutterChangeKind, GutterMark, RepoSummary, StatusEntry,
};

pub(crate) fn parse_branches(raw: &[u8]) -> Vec<BranchInfo> {
    String::from_utf8_lossy(raw)
        .lines()
        .filter_map(parse_branch)
        .collect()
}

fn parse_branch(line: &str) -> Option<BranchInfo> {
    let mut cols = line.splitn(6, '\t');
    let is_current = cols.next()? == "*";
    let reference = cols.next()?;
    let upstream = cols.next()?;
    let tracking = cols.next()?;
    if !cols.next()?.is_empty() {
        return None;
    }
    let (namespace, name) = reference.strip_prefix("refs/")?.split_once('/')?;
    let mut ahead = 0;
    let mut behind = 0;
    for part in tracking.split(", ") {
        if let Some(count) = part.strip_prefix("ahead ") {
            ahead = count.parse().unwrap_or(0);
        } else if let Some(count) = part.strip_prefix("behind ") {
            behind = count.parse().unwrap_or(0);
        }
    }
    Some(BranchInfo {
        name: name.to_owned(),
        is_current,
        is_remote: namespace == "remotes",
        upstream: upstream
            .strip_prefix("refs/remotes/")
            .or_else(|| upstream.strip_prefix("refs/heads/"))
            .or_else(|| (!upstream.is_empty()).then_some(upstream))
            .map(str::to_owned),
        upstream_gone: tracking == "gone",
        ahead,
        behind,
        last_commit_subject: cols.next()?.to_owned(),
    })
}

/// Parses NUL-delimited output of `git status --porcelain=v2 --branch -z`.
pub fn parse_porcelain_v2_z(repo_root: PathBuf, raw: &[u8]) -> RepoSummary {
    let mut branch = String::from("HEAD");
    let mut detached = false;
    let mut unborn = false;
    let mut upstream = None;
    let mut ahead = 0u32;
    let mut behind = 0u32;
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut untracked = Vec::new();
    let mut conflicted = Vec::new();

    let mut records = raw.split(|byte| *byte == 0);
    while let Some(record_bytes) = records.next() {
        if record_bytes.is_empty() {
            continue;
        }
        let record = String::from_utf8_lossy(record_bytes);

        if let Some(rest) = record.strip_prefix("# branch.head ") {
            if rest == "(detached)" {
                detached = true;
            } else {
                rest.clone_into(&mut branch);
            }
        } else if let Some(rest) = record.strip_prefix("# branch.oid ") {
            unborn = rest == "(initial)";
            if detached && branch == "HEAD" {
                branch = rest.chars().take(7).collect();
            }
        } else if let Some(rest) = record.strip_prefix("# branch.upstream ") {
            upstream = Some(rest.to_owned());
        } else if let Some(rest) = record.strip_prefix("# branch.ab ") {
            let mut parts = rest.split_whitespace();
            if let Some(a) = parts.next().and_then(|s| s.strip_prefix('+')) {
                ahead = a.parse().unwrap_or(0);
            }
            if let Some(b) = parts.next().and_then(|s| s.strip_prefix('-')) {
                behind = b.parse().unwrap_or(0);
            }
        } else if let Some(rest) = record.strip_prefix("1 ") {
            parse_ordinary_entry(rest, &mut staged, &mut unstaged);
        } else if let Some(rest) = record.strip_prefix("2 ") {
            let orig_path = records
                .next()
                .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
                .filter(|path| !path.is_empty());
            parse_renamed_entry(rest, orig_path, &mut staged, &mut unstaged);
        } else if let Some(rest) = record.strip_prefix("u ") {
            if let Some((path, is_submodule)) = conflict_path_and_submodule(rest) {
                conflicted.push(StatusEntry {
                    path: path.to_owned(),
                    original_path: None,
                    kind: FileChangeKind::Conflicted,
                    is_submodule,
                });
            }
        } else if let Some(path) = record.strip_prefix("? ") {
            untracked.push(StatusEntry {
                path: path.to_owned(),
                original_path: None,
                kind: FileChangeKind::Untracked,
                is_submodule: false,
            });
        }
    }

    RepoSummary {
        repo_root,
        branch,
        detached,
        upstream,
        ahead,
        behind,
        staged,
        unstaged,
        untracked,
        conflicted,
        in_merge: false,
        in_rebase: false,
        unborn,
    }
}

fn parse_ordinary_entry(
    rest: &str,
    staged: &mut Vec<StatusEntry>,
    unstaged: &mut Vec<StatusEntry>,
) {
    let Some((xy, is_submodule, path)) = parse_xy_sub_and_path(rest, 7) else {
        return;
    };
    let mut chars = xy.chars();
    let index_char = chars.next().unwrap_or('.');
    let worktree_char = chars.next().unwrap_or('.');

    if let Some(kind) = map_status_char(index_char) {
        staged.push(StatusEntry {
            path: path.to_owned(),
            original_path: None,
            kind,
            is_submodule,
        });
    }
    if let Some(kind) = map_status_char(worktree_char) {
        unstaged.push(StatusEntry {
            path: path.to_owned(),
            original_path: None,
            kind,
            is_submodule,
        });
    }
}

fn parse_renamed_entry(
    rest: &str,
    orig_path: Option<String>,
    staged: &mut Vec<StatusEntry>,
    unstaged: &mut Vec<StatusEntry>,
) {
    let Some((xy, is_submodule, path)) = parse_xy_sub_and_path(rest, 8) else {
        return;
    };
    let mut chars = xy.chars();
    let index_char = chars.next().unwrap_or('.');
    let worktree_char = chars.next().unwrap_or('.');

    if let Some(kind) = map_status_char(index_char) {
        staged.push(StatusEntry {
            path: path.to_owned(),
            original_path: orig_path.clone(),
            kind,
            is_submodule,
        });
    }
    if let Some(kind) = map_status_char(worktree_char) {
        unstaged.push(StatusEntry {
            path: path.to_owned(),
            original_path: orig_path,
            kind,
            is_submodule,
        });
    }
}

fn parse_xy_sub_and_path(rest: &str, fields_before_path: usize) -> Option<(&str, bool, &str)> {
    let mut fields = rest.split(' ');
    let xy = fields.next()?;
    let sub = fields.next()?;
    let path = nth_field_remainder(rest, fields_before_path)?;
    Some((xy, sub.starts_with('S'), path))
}

fn conflict_path_and_submodule(rest: &str) -> Option<(&str, bool)> {
    let sub = rest.split(' ').nth(1)?;
    let path = nth_field_remainder(rest, 9)?;
    Some((path, sub.starts_with('S')))
}

fn nth_field_remainder(input: &str, skip_fields: usize) -> Option<&str> {
    let mut current = input;
    for _ in 0..skip_fields {
        let space = current.find(' ')?;
        current = current.get(space + 1..)?;
    }
    Some(current)
}

const fn map_status_char(code: char) -> Option<FileChangeKind> {
    match code {
        'M' | 'T' => Some(FileChangeKind::Modified),
        'A' => Some(FileChangeKind::Added),
        'D' => Some(FileChangeKind::Deleted),
        'R' => Some(FileChangeKind::Renamed),
        'C' => Some(FileChangeKind::Copied),
        'U' => Some(FileChangeKind::Conflicted),
        _ => None,
    }
}

/// Builds a valid unified diff patch for an untracked file so it displays in the Diff viewer.
pub fn build_untracked_unified_patch(rel_path: &str, content: &str) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let line_count = lines.len();
    let mut patch = format!(
        "diff --git a/{rel_path} b/{rel_path}\nnew file mode 100644\n--- /dev/null\n+++ b/{rel_path}\n@@ -0,0 +1,{line_count} @@\n"
    );
    for line in lines {
        patch.push('+');
        patch.push_str(line);
        patch.push('\n');
    }
    patch
}

#[cfg(windows)]
fn normalize_crlf(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains("\r\n") {
        text.replace("\r\n", "\n").into()
    } else {
        text.into()
    }
}

/// Computes line-level [`GutterMark`]s comparing `base_text` (e.g., `HEAD`) against `current_text`.
pub fn compute_gutter_marks(base_text: &str, current_text: &str) -> Vec<GutterMark> {
    if base_text == current_text {
        return Vec::new();
    }
    // Git for Windows commonly stores LF in HEAD and checks out CRLF. Compare
    // normalized lines but measure byte ranges in the original editor buffer.
    #[cfg(windows)]
    let (base, current) = (normalize_crlf(base_text), normalize_crlf(current_text));
    #[cfg(windows)]
    let diff = TextDiff::from_lines(base.as_ref(), current.as_ref());
    #[cfg(not(windows))]
    let diff = TextDiff::from_lines(base_text, current_text);
    let line_offsets = compute_line_byte_ranges(current_text);
    let mut marks = Vec::new();

    for group in diff.grouped_ops(0) {
        let mut has_delete = false;
        let mut insert_start: Option<usize> = None;
        let mut insert_end: Option<usize> = None;
        let mut delete_anchor_line: Option<usize> = None;

        for op in group {
            for change in diff.iter_changes(&op) {
                match change.tag() {
                    ChangeTag::Delete => {
                        has_delete = true;
                        if delete_anchor_line.is_none() {
                            delete_anchor_line = Some(op.new_range().start);
                        }
                    }
                    ChangeTag::Insert => {
                        if let Some(new_idx) = change.new_index() {
                            insert_start = Some(insert_start.map_or(new_idx, |s| s.min(new_idx)));
                            insert_end = Some(insert_end.map_or(new_idx, |e| e.max(new_idx)));
                        }
                    }
                    ChangeTag::Equal => {}
                }
            }
        }

        if let (Some(start_line), Some(end_line)) = (insert_start, insert_end) {
            let start_byte = line_offsets
                .get(start_line)
                .map_or(current_text.len(), |r| r.0);
            let end_byte = line_offsets
                .get(end_line)
                .map_or(current_text.len(), |r| r.1);
            let kind = if has_delete {
                GutterChangeKind::Modified
            } else {
                GutterChangeKind::Added
            };
            if start_byte < end_byte {
                marks.push(GutterMark {
                    kind,
                    byte_range: start_byte..end_byte,
                });
            }
        } else if has_delete {
            let anchor_line = delete_anchor_line.unwrap_or(0);
            let offset = line_offsets
                .get(anchor_line)
                .map_or(current_text.len(), |r| r.0);
            marks.push(GutterMark {
                kind: GutterChangeKind::Deleted,
                byte_range: offset..offset,
            });
        }
    }

    marks
}

/// Returns `(start_byte, end_byte)` for every line in `text` (including line terminator).
/// Parses `git log --graph --pretty=format:\\x1e%H\\x1f%h\\x1f%P\\x1f%D\\x1f%s\\x1f%an\\x1f%at`.
///
/// Graph-only lines (no `\x1e` record marker) are ignored; the ASCII graph prefix on commit
/// lines is preserved in [`CommitNode::graph`].
pub fn parse_log_graph(raw: &[u8]) -> Vec<CommitNode> {
    let text = String::from_utf8_lossy(raw);
    let mut nodes = Vec::new();

    for line in text.lines() {
        let Some(marker_at) = line.find('\x1e') else {
            continue;
        };
        let graph = line[..marker_at].trim_end().to_owned();
        let payload = &line[marker_at + 1..];
        let mut fields = payload.split('\x1f');
        let Some(hash) = fields.next().filter(|s| !s.is_empty()) else {
            continue;
        };
        let short_hash = fields.next().unwrap_or("").to_owned();
        let parents_raw = fields.next().unwrap_or("");
        let refs_raw = fields.next().unwrap_or("");
        let subject = fields.next().unwrap_or("").to_owned();
        let author = fields.next().unwrap_or("").to_owned();
        let timestamp = fields
            .next()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);

        let parents = parents_raw
            .split_whitespace()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        let refs = refs_raw
            .split(", ")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();

        nodes.push(CommitNode {
            hash: hash.to_owned(),
            short_hash,
            parents,
            refs,
            subject,
            author,
            timestamp,
            graph,
        });
    }

    nodes
}

fn compute_line_byte_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut offset = 0usize;
    for line in text.split_inclusive('\n') {
        let end = offset + line.len();
        ranges.push((offset, end));
        offset = end;
    }
    if ranges.is_empty() && !text.is_empty() {
        ranges.push((0, text.len()));
    }
    ranges
}

#[cfg(test)]
mod tests;
