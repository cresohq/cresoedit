//! Pure in-memory optimistic stage/unstage updates for the Git Changes list.

use std::collections::HashSet;

use creso_git::{FileChangeKind, RepoSummary, StatusEntry};

/// Instantly moves matching unstaged/untracked entries into `staged` so the Changes list
/// updates before `git add` finishes. A later status refresh reconciles the real index.
pub(super) fn optimistically_stage_paths(summary: &mut RepoSummary, paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    let wanted: HashSet<&str> = paths.iter().map(String::as_str).collect();
    let mut moving = take_matching_entries(&mut summary.untracked, &wanted);
    moving.extend(take_matching_entries(&mut summary.unstaged, &wanted));
    for mut entry in moving {
        if entry.kind == FileChangeKind::Untracked {
            entry.kind = FileChangeKind::Added;
        }
        upsert_status_entry(&mut summary.staged, entry);
    }
}

/// Instantly moves matching staged entries back to unstaged/untracked for snappy UI feedback.
pub(super) fn optimistically_unstage_paths(summary: &mut RepoSummary, paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    let wanted: HashSet<&str> = paths.iter().map(String::as_str).collect();
    let moving = take_matching_entries(&mut summary.staged, &wanted);
    for mut entry in moving {
        match entry.kind {
            FileChangeKind::Added | FileChangeKind::Copied => {
                summary.unstaged.retain(|item| item.path != entry.path);
                entry.kind = FileChangeKind::Untracked;
                entry.original_path = None;
                upsert_status_entry(&mut summary.untracked, entry);
            }
            FileChangeKind::Renamed => {
                if let Some(orig_path) = entry.unstage_original_path() {
                    upsert_status_entry(
                        &mut summary.unstaged,
                        StatusEntry {
                            path: orig_path.to_owned(),
                            original_path: None,
                            kind: FileChangeKind::Deleted,
                            is_submodule: entry.is_submodule,
                        },
                    );
                }
                summary.unstaged.retain(|item| item.path != entry.path);
                entry.kind = FileChangeKind::Untracked;
                entry.original_path = None;
                upsert_status_entry(&mut summary.untracked, entry);
            }
            _ => {
                upsert_status_entry(&mut summary.unstaged, entry);
            }
        }
    }
}

/// Stages every currently unstaged/untracked entry in the in-memory summary.
pub(in crate::workspace) fn optimistically_stage_all(summary: &mut RepoSummary) {
    let paths: Vec<String> = summary
        .unstaged
        .iter()
        .chain(summary.untracked.iter())
        .map(|entry| entry.path.clone())
        .collect();
    optimistically_stage_paths(summary, &paths);
}

/// Unstages every currently staged entry in the in-memory summary.
pub(in crate::workspace) fn optimistically_unstage_all(summary: &mut RepoSummary) {
    let paths: Vec<String> = summary
        .staged
        .iter()
        .map(|entry| entry.path.clone())
        .collect();
    optimistically_unstage_paths(summary, &paths);
}

fn take_matching_entries(
    entries: &mut Vec<StatusEntry>,
    wanted: &HashSet<&str>,
) -> Vec<StatusEntry> {
    let mut taken = Vec::new();
    entries.retain(|entry| {
        if wanted.contains(entry.path.as_str()) {
            taken.push(entry.clone());
            false
        } else {
            true
        }
    });
    taken
}

fn upsert_status_entry(entries: &mut Vec<StatusEntry>, entry: StatusEntry) {
    if let Some(existing) = entries.iter_mut().find(|item| item.path == entry.path) {
        *existing = entry;
    } else {
        entries.push(entry);
    }
}
