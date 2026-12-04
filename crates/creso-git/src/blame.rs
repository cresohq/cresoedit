//! Git blame porcelain parser and working-tree line remapping.

use std::collections::HashMap;

use similar::{ChangeTag, TextDiff};

/// Minimum length of a valid Git object ID (40 hex chars for SHA-1; 64 for SHA-256).
const MIN_OID_HEX_LEN: usize = 40;
/// Number of leading hex characters kept for abbreviated commit hashes.
const SHORT_HASH_LEN: usize = 7;

/// Commit metadata shared across blamed lines originating from the same commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameCommit {
    /// Full commit object ID.
    pub hash: String,
    /// Abbreviated commit hash (typically 7 characters).
    pub short_hash: String,
    /// Author display name.
    pub author: String,
    /// Author timestamp as Unix seconds.
    pub timestamp: i64,
    /// Commit subject line (first line of commit message).
    pub summary: String,
}

/// Blame provenance for a single line in an open document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineBlame<'a> {
    /// Line matches a committed line from `HEAD`.
    Committed(&'a BlameCommit),
    /// Line was added or modified relative to `HEAD` and is not yet committed.
    Uncommitted,
}

/// Internal per-line reference into [`FileBlame::commits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlameEntry {
    /// Index into [`FileBlame::commits`].
    Committed(usize),
    /// Added or modified relative to `HEAD`.
    Uncommitted,
}

/// Deduplicated per-line Git blame table for a single file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileBlame {
    commits: Vec<BlameCommit>,
    lines: Vec<BlameEntry>,
}

impl FileBlame {
    /// Returns `true` when there are no blamed lines.
    pub const fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Number of tracked lines in this blame table.
    pub const fn len(&self) -> usize {
        self.lines.len()
    }

    /// Returns the blame provenance for a 0-based line index, if present.
    pub fn line(&self, zero_based_line: usize) -> Option<LineBlame<'_>> {
        match self.lines.get(zero_based_line)? {
            BlameEntry::Committed(commit_idx) => {
                self.commits.get(*commit_idx).map(LineBlame::Committed)
            }
            BlameEntry::Uncommitted => Some(LineBlame::Uncommitted),
        }
    }

    /// Remaps `HEAD` blame entries onto a live working buffer using line-level diffing.
    ///
    /// Unchanged lines keep their original commit metadata even when lines are inserted or
    /// removed above them; inserted or modified lines become [`LineBlame::Uncommitted`].
    #[must_use]
    pub fn remap_to_text(&self, head_text: &str, current_text: &str) -> Self {
        if head_text == current_text {
            return self.clone();
        }

        let diff = TextDiff::from_lines(head_text, current_text);
        let mut mapped_lines = Vec::new();

        for change in diff.iter_all_changes() {
            match change.tag() {
                ChangeTag::Equal => {
                    let entry = change
                        .old_index()
                        .and_then(|old_idx| self.lines.get(old_idx).copied())
                        .unwrap_or(BlameEntry::Uncommitted);
                    mapped_lines.push(entry);
                }
                ChangeTag::Insert => {
                    mapped_lines.push(BlameEntry::Uncommitted);
                }
                ChangeTag::Delete => {}
            }
        }

        Self {
            commits: self.commits.clone(),
            lines: mapped_lines,
        }
    }
}

/// In-progress header state while scanning a single porcelain entry before its `\t` content line.
#[derive(Debug, Default)]
struct PendingEntry {
    hash: String,
    final_line: usize,
    author: Option<String>,
    timestamp: Option<i64>,
    summary: Option<String>,
}

/// Parses `git blame --porcelain` stdout bytes into a [`FileBlame`].
///
/// Unrecognized headers and malformed records are skipped gracefully so partial or unusual Git
/// output never causes panics.
pub fn parse_blame_porcelain(raw: &[u8]) -> FileBlame {
    let mut commits: Vec<BlameCommit> = Vec::new();
    let mut commit_indices: HashMap<String, usize> = HashMap::new();
    let mut lines: Vec<BlameEntry> = Vec::new();
    let mut current: Option<PendingEntry> = None;

    for raw_line in raw.split(|&byte| byte == b'\n') {
        if raw_line.starts_with(b"\t") {
            if let Some(entry) = current.take() {
                record_entry(entry, &mut commits, &mut commit_indices, &mut lines);
            }
            continue;
        }

        let trimmed = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        if trimmed.is_empty() {
            continue;
        }

        let text = String::from_utf8_lossy(trimmed);
        if let Some(entry) = current.as_mut() {
            apply_header_line(entry, &text);
        } else if let Some((hash, final_line)) = parse_block_header(&text) {
            current = Some(PendingEntry {
                hash: hash.to_owned(),
                final_line,
                ..PendingEntry::default()
            });
        }
    }

    FileBlame { commits, lines }
}

/// Parses `<oid> <orig-line> <final-line> [<group-lines>]`.
fn parse_block_header(line: &str) -> Option<(&str, usize)> {
    let mut parts = line.split_whitespace();
    let hash = parts.next()?;
    let _orig_line = parts.next()?.parse::<usize>().ok()?;
    let final_line = parts.next()?.parse::<usize>().ok()?;

    if final_line == 0 || hash.len() < MIN_OID_HEX_LEN || !is_hex_string(hash) {
        return None;
    }
    Some((hash, final_line))
}

/// Checks that every byte in `value` is an ASCII hexadecimal digit.
fn is_hex_string(value: &str) -> bool {
    value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Checks whether a commit hash is Git's all-zero uncommitted boundary hash.
fn is_uncommitted_hash(hash: &str) -> bool {
    !hash.is_empty() && hash.bytes().all(|byte| byte == b'0')
}

/// Updates `entry` from a porcelain metadata header line.
fn apply_header_line(entry: &mut PendingEntry, line: &str) {
    if let Some(author) = line.strip_prefix("author ") {
        entry.author = Some(author.to_owned());
    } else if let Some(raw_time) = line.strip_prefix("author-time ") {
        if let Ok(timestamp) = raw_time.trim().parse::<i64>() {
            entry.timestamp = Some(timestamp);
        }
    } else if let Some(summary) = line.strip_prefix("summary ") {
        entry.summary = Some(summary.to_owned());
    }
}

/// Finalizes one parsed porcelain entry into the commit table and line vector.
fn record_entry(
    entry: PendingEntry,
    commits: &mut Vec<BlameCommit>,
    commit_indices: &mut HashMap<String, usize>,
    lines: &mut Vec<BlameEntry>,
) {
    let target_idx = entry.final_line.saturating_sub(1);
    let blame_entry = if is_uncommitted_hash(&entry.hash) {
        BlameEntry::Uncommitted
    } else {
        let commit_idx = if let Some(&existing) = commit_indices.get(&entry.hash) {
            if let Some(commit) = commits.get_mut(existing) {
                if let Some(author) = entry.author {
                    commit.author = author;
                }
                if let Some(timestamp) = entry.timestamp {
                    commit.timestamp = timestamp;
                }
                if let Some(summary) = entry.summary {
                    commit.summary = summary;
                }
            }
            existing
        } else {
            let idx = commits.len();
            let short_hash: String = entry.hash.chars().take(SHORT_HASH_LEN).collect();
            commits.push(BlameCommit {
                hash: entry.hash.clone(),
                short_hash,
                author: entry.author.unwrap_or_default(),
                timestamp: entry.timestamp.unwrap_or(0),
                summary: entry.summary.unwrap_or_default(),
            });
            commit_indices.insert(entry.hash, idx);
            idx
        };
        BlameEntry::Committed(commit_idx)
    };

    if target_idx == lines.len() {
        lines.push(blame_entry);
    } else {
        if target_idx >= lines.len() {
            lines.resize(target_idx.saturating_add(1), BlameEntry::Uncommitted);
        }
        if let Some(slot) = lines.get_mut(target_idx) {
            *slot = blame_entry;
        }
    }
}

#[cfg(test)]
mod tests;
