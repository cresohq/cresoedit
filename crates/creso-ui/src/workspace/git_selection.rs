//! Git Changes list selection, range select, and context-menu actions.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use creso_git::{FileChangeKind, RepoSummary, StatusEntry};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{ClickEvent, Context, Pixels, Point, Window};

use super::CresoWorkspace;
use crate::actions::{
    GitDiscardSelected, GitOpenSelected, GitOursSelected, GitStageSelected, GitTheirsSelected,
    GitUnstageSelected,
};
use crate::git_panel::{ChangeBucket, GitChangeKey, PendingDiscard};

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
        if entry.kind == FileChangeKind::Added {
            entry.kind = FileChangeKind::Untracked;
            upsert_status_entry(&mut summary.untracked, entry);
        } else {
            upsert_status_entry(&mut summary.unstaged, entry);
        }
    }
}

/// Stages every currently unstaged/untracked entry in the in-memory summary.
pub(super) fn optimistically_stage_all(summary: &mut RepoSummary) {
    let paths: Vec<String> = summary
        .unstaged
        .iter()
        .chain(summary.untracked.iter())
        .map(|entry| entry.path.clone())
        .collect();
    optimistically_stage_paths(summary, &paths);
}

/// Unstages every currently staged entry in the in-memory summary.
pub(super) fn optimistically_unstage_all(summary: &mut RepoSummary) {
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

/// Flatten a repo summary into the Changes-list display order.
///
/// Conflicts and staged entries (including staged submodules) appear in their
/// top buckets so staging a submodule visibly moves it into `STAGED CHANGES`.
/// Unstaged and untracked submodule entries are grouped under `SUBMODULES` at
/// the bottom.
pub(super) fn ordered_git_keys(summary: &RepoSummary) -> Vec<GitChangeKey> {
    let mut keys = Vec::new();
    let mut push_all = |entries: &[creso_git::StatusEntry], bucket: ChangeBucket| {
        for entry in entries {
            keys.push(GitChangeKey {
                path: entry.path.clone(),
                bucket,
            });
        }
    };
    push_all(&summary.conflicted, ChangeBucket::Conflicted);
    push_all(&summary.staged, ChangeBucket::Staged);

    let mut push_regular = |entries: &[creso_git::StatusEntry], bucket: ChangeBucket| {
        for entry in entries.iter().filter(|entry| !entry.is_submodule) {
            keys.push(GitChangeKey {
                path: entry.path.clone(),
                bucket,
            });
        }
    };
    push_regular(&summary.unstaged, ChangeBucket::Unstaged);
    push_regular(&summary.untracked, ChangeBucket::Untracked);

    let mut push_submodules = |entries: &[creso_git::StatusEntry], bucket: ChangeBucket| {
        for entry in entries.iter().filter(|entry| entry.is_submodule) {
            keys.push(GitChangeKey {
                path: entry.path.clone(),
                bucket,
            });
        }
    };
    push_submodules(&summary.unstaged, ChangeBucket::Unstaged);
    push_submodules(&summary.untracked, ChangeBucket::Untracked);
    keys
}

/// Compute a shift-click range selection over an ordered Changes list.
///
/// Returns `(selected_keys, anchor)`. When `anchor` is missing or not in the
/// list, selection collapses to just `target` and the prior/new anchor is kept
/// when possible.
pub(super) fn select_git_key_range(
    ordered: &[GitChangeKey],
    anchor: Option<&GitChangeKey>,
    target: &GitChangeKey,
) -> (HashSet<GitChangeKey>, GitChangeKey) {
    let anchor_key = anchor.cloned().unwrap_or_else(|| target.clone());
    let Some(start) = ordered.iter().position(|k| *k == anchor_key) else {
        return (HashSet::from([target.clone()]), anchor_key);
    };
    let Some(end) = ordered.iter().position(|k| k == target) else {
        let mut selected = HashSet::new();
        selected.insert(target.clone());
        return (selected, anchor_key);
    };
    let (lo, hi) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    let selected: HashSet<GitChangeKey> = ordered
        .iter()
        .skip(lo)
        .take(hi.saturating_sub(lo).saturating_add(1))
        .cloned()
        .collect();
    (selected, anchor_key)
}

/// Resolves the target keys for an inline row action (`+`, `−`, or `↶`).
///
/// When `clicked` is inside the current selection, returns every selected entry in a compatible
/// bucket (all selected `Staged` entries for unstage, or all selected `Unstaged` / `Untracked`
/// entries for stage / discard) sorted deterministically by path. When `clicked` is not selected,
/// returns just `clicked`.
pub(crate) fn resolve_git_row_action_targets(
    clicked: &GitChangeKey,
    selected: &HashSet<GitChangeKey>,
) -> Vec<GitChangeKey> {
    if !selected.contains(clicked) {
        return vec![clicked.clone()];
    }
    let is_compatible = |bucket: ChangeBucket| match clicked.bucket {
        ChangeBucket::Staged => bucket == ChangeBucket::Staged,
        ChangeBucket::Unstaged | ChangeBucket::Untracked => {
            matches!(bucket, ChangeBucket::Unstaged | ChangeBucket::Untracked)
        }
        ChangeBucket::Conflicted => bucket == ChangeBucket::Conflicted,
    };
    let mut targets: Vec<GitChangeKey> = selected
        .iter()
        .filter(|entry| is_compatible(entry.bucket))
        .cloned()
        .collect();
    if targets.is_empty() {
        return vec![clicked.clone()];
    }
    targets.sort_by(|a, b| a.path.cmp(&b.path));
    targets
}

impl CresoWorkspace {
    pub(crate) fn handle_git_entry_click(
        &mut self,
        repo_root: PathBuf,
        key: GitChangeKey,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.sidebar_focus_handle.focus(window, cx);
        let mods = event.modifiers();
        if mods.shift {
            self.select_git_range_to(&repo_root, key);
            cx.notify();
            return;
        }
        if mods.platform {
            if let Some(selected) = self.git_selected_mut_for_root(&repo_root) {
                if selected.contains(&key) {
                    selected.remove(&key);
                } else {
                    selected.insert(key.clone());
                }
            }
            if self.git_selection_anchor_for_root(&repo_root).is_none() {
                self.set_git_selection_anchor_for_root(&repo_root, Some(key));
            }
            cx.notify();
            return;
        }

        if let Some(selected) = self.git_selected_mut_for_root(&repo_root) {
            selected.clear();
            selected.insert(key.clone());
        }
        self.set_git_selection_anchor_for_root(&repo_root, Some(key.clone()));

        let is_staged = key.bucket == ChangeBucket::Staged;
        let is_untracked = key.bucket == ChangeBucket::Untracked;
        if key.bucket == ChangeBucket::Conflicted {
            self.git_open_conflict_async(repo_root, key.path, window, cx);
        } else {
            self.git_open_diff_async(repo_root, key.path, is_staged, is_untracked, window, cx);
        }
        cx.notify();
    }
    pub(super) fn select_git_range_to(&mut self, repo_root: &Path, target: GitChangeKey) {
        let Some(summary) = self.git_summary_for_root(repo_root) else {
            if let Some(selected) = self.git_selected_mut_for_root(repo_root) {
                selected.clear();
                selected.insert(target);
            }
            return;
        };
        let ordered = ordered_git_keys(summary);
        let anchor_prev = self.git_selection_anchor_for_root(repo_root).cloned();
        let (selected, anchor) = select_git_key_range(&ordered, anchor_prev.as_ref(), &target);
        if let Some(slot) = self.git_selected_mut_for_root(repo_root) {
            *slot = selected;
        }
        self.set_git_selection_anchor_for_root(repo_root, Some(anchor));
    }

    pub(crate) fn open_git_changes_context_menu(
        &mut self,
        repo_root: &Path,
        key: &GitChangeKey,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        // NativeMenu dispatches actions via `Window::dispatch_action` on the focused handle;
        // focus the sidebar first so Git context-menu actions always route on the first click.
        self.sidebar_focus_handle.focus(window, cx);
        self.git_context_menu_repo = Some(repo_root.to_path_buf());
        let already_selected = self
            .git_selected_for_root(repo_root)
            .is_some_and(|selected| selected.contains(key));
        if !already_selected {
            if let Some(selected) = self.git_selected_mut_for_root(repo_root) {
                selected.clear();
                selected.insert(key.clone());
            }
            self.set_git_selection_anchor_for_root(repo_root, Some(key.clone()));
        }
        cx.notify();

        let (buckets, count): (HashSet<ChangeBucket>, usize) =
            self.git_selected_for_root(repo_root).map_or_else(
                || (HashSet::from([key.bucket]), 1),
                |selected| {
                    (
                        selected.iter().map(|k| k.bucket).collect(),
                        selected.len().max(1),
                    )
                },
            );
        let mut menu = NativeMenu::new();

        if buckets.len() == 1 && buckets.contains(&ChangeBucket::Staged) {
            let label = if count > 1 {
                format!("Unstage ({count})")
            } else {
                String::from("Unstage")
            };
            menu = menu.menu(label, Box::new(GitUnstageSelected));
        } else if buckets
            .iter()
            .all(|b| matches!(b, ChangeBucket::Unstaged | ChangeBucket::Untracked))
        {
            let stage_label = if count > 1 {
                format!("Stage ({count})")
            } else {
                String::from("Stage")
            };
            let discard_label = if count > 1 {
                format!("Discard… ({count})")
            } else {
                String::from("Discard…")
            };
            menu = menu
                .menu(stage_label, Box::new(GitStageSelected))
                .separator()
                .menu(discard_label, Box::new(GitDiscardSelected));
        } else if buckets.len() == 1 && buckets.contains(&ChangeBucket::Conflicted) {
            menu = menu
                .menu("Ours", Box::new(GitOursSelected))
                .menu("Theirs", Box::new(GitTheirsSelected))
                .separator()
                .menu("Open", Box::new(GitOpenSelected));
        } else {
            menu = menu.menu("Open", Box::new(GitOpenSelected));
        }

        menu.show(position, window, cx);
    }

    fn context_menu_repo_root(&self) -> Option<PathBuf> {
        self.git_context_menu_repo
            .clone()
            .filter(|root| self.has_git_repo(root))
            .or_else(|| self.root_git_repo_root())
    }

    pub(super) fn collect_git_selection_for_root(&self, repo_root: &Path) -> Vec<GitChangeKey> {
        let mut keys: Vec<GitChangeKey> = self
            .git_selected_for_root(repo_root)
            .into_iter()
            .flat_map(|selected| selected.iter().cloned())
            .collect();
        keys.sort_by(|a, b| a.path.cmp(&b.path));
        keys
    }
    /// Handles clicking `+` or `−` on a row: acts on all compatible selected rows when the clicked
    /// row is part of the selection, otherwise only on the clicked row.
    pub(crate) fn git_toggle_stage_row_async(
        &mut self,
        repo_root: PathBuf,
        clicked: &GitChangeKey,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let empty = HashSet::new();
        let selected = self.git_selected_for_root(&repo_root).unwrap_or(&empty);
        let targets = resolve_git_row_action_targets(clicked, selected);
        let paths: Vec<String> = targets.into_iter().map(|k| k.path).collect();
        if paths.is_empty() {
            return;
        }
        if clicked.bucket == ChangeBucket::Staged {
            self.git_unstage_paths_async(repo_root, paths, window, cx);
        } else {
            self.git_stage_paths_async(repo_root, paths, window, cx);
        }
    }

    /// Handles clicking `↶` (discard) on a row: prompts for all compatible selected rows when the
    /// clicked row is part of the selection, otherwise just the clicked row.
    pub(crate) fn git_request_discard_row(
        &mut self,
        repo_root: &Path,
        clicked: &GitChangeKey,
        cx: &mut Context<'_, Self>,
    ) {
        let empty = HashSet::new();
        let selected = self.git_selected_for_root(repo_root).unwrap_or(&empty);
        let items: Vec<(String, bool)> = resolve_git_row_action_targets(clicked, selected)
            .into_iter()
            .filter(|k| matches!(k.bucket, ChangeBucket::Unstaged | ChangeBucket::Untracked))
            .map(|k| (k.path, k.bucket == ChangeBucket::Untracked))
            .collect();
        if items.is_empty() {
            return;
        }
        self.set_pending_discard_for_root(repo_root, Some(PendingDiscard { items }));
        cx.notify();
    }

    fn git_stage_paths_async(
        &mut self,
        repo_root: PathBuf,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let msg = if let [single] = paths.as_slice() {
            format!("Staged: {single}")
        } else {
            format!("Staged {} files", paths.len())
        };
        if let Some(selected) = self.git_selected_mut_for_root(&repo_root) {
            selected.clear();
        }
        let rollback = self.apply_optimistic_stage(&repo_root, &paths, cx);
        self.run_git_mutation(
            repo_root,
            msg,
            true,
            false,
            rollback,
            move |repo| {
                for path in &paths {
                    repo.stage_file(path)?;
                }
                Ok(())
            },
            window,
            cx,
        );
    }

    fn git_unstage_paths_async(
        &mut self,
        repo_root: PathBuf,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let msg = if let [single] = paths.as_slice() {
            format!("Unstaged: {single}")
        } else {
            format!("Unstaged {} files", paths.len())
        };
        if let Some(selected) = self.git_selected_mut_for_root(&repo_root) {
            selected.clear();
        }
        let rollback = self.apply_optimistic_unstage(&repo_root, &paths, cx);
        self.run_git_mutation(
            repo_root,
            msg,
            true,
            false,
            rollback,
            move |repo| {
                for path in &paths {
                    repo.unstage_file(path)?;
                }
                Ok(())
            },
            window,
            cx,
        );
    }

    /// Applies an in-memory stage move and returns the prior summary for rollback on failure.
    pub(super) fn apply_optimistic_stage(
        &mut self,
        repo_root: &Path,
        paths: &[String],
        cx: &mut Context<'_, Self>,
    ) -> Option<RepoSummary> {
        let summary = self.git_summary_mut_for_root(repo_root)?;
        let rollback = summary.clone();
        optimistically_stage_paths(summary, paths);
        cx.notify();
        Some(rollback)
    }

    /// Applies an in-memory unstage move and returns the prior summary for rollback on failure.
    pub(super) fn apply_optimistic_unstage(
        &mut self,
        repo_root: &Path,
        paths: &[String],
        cx: &mut Context<'_, Self>,
    ) -> Option<RepoSummary> {
        let summary = self.git_summary_mut_for_root(repo_root)?;
        let rollback = summary.clone();
        optimistically_unstage_paths(summary, paths);
        cx.notify();
        Some(rollback)
    }

    /// Stages every unstaged/untracked entry in-memory; returns prior summary for rollback.
    pub(super) fn apply_optimistic_stage_all(
        &mut self,
        repo_root: &Path,
        cx: &mut Context<'_, Self>,
    ) -> Option<RepoSummary> {
        let summary = self.git_summary_mut_for_root(repo_root)?;
        let rollback = summary.clone();
        optimistically_stage_all(summary);
        cx.notify();
        Some(rollback)
    }

    /// Unstages every staged entry in-memory; returns prior summary for rollback.
    pub(super) fn apply_optimistic_unstage_all(
        &mut self,
        repo_root: &Path,
        cx: &mut Context<'_, Self>,
    ) -> Option<RepoSummary> {
        let summary = self.git_summary_mut_for_root(repo_root)?;
        let rollback = summary.clone();
        optimistically_unstage_all(summary);
        cx.notify();
        Some(rollback)
    }

    pub(super) fn on_git_stage_selected(
        &mut self,
        _: &GitStageSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(repo_root) = self.context_menu_repo_root() else {
            return;
        };
        let paths: Vec<String> = self
            .collect_git_selection_for_root(&repo_root)
            .into_iter()
            .filter(|k| matches!(k.bucket, ChangeBucket::Unstaged | ChangeBucket::Untracked))
            .map(|k| k.path)
            .collect();
        self.git_stage_paths_async(repo_root, paths, window, cx);
    }
    pub(super) fn on_git_unstage_selected(
        &mut self,
        _: &GitUnstageSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(repo_root) = self.context_menu_repo_root() else {
            return;
        };
        let paths: Vec<String> = self
            .collect_git_selection_for_root(&repo_root)
            .into_iter()
            .filter(|k| k.bucket == ChangeBucket::Staged)
            .map(|k| k.path)
            .collect();
        self.git_unstage_paths_async(repo_root, paths, window, cx);
    }
    pub(super) fn on_git_discard_selected(
        &mut self,
        _: &GitDiscardSelected,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(repo_root) = self.context_menu_repo_root() else {
            return;
        };
        let items: Vec<(String, bool)> = self
            .collect_git_selection_for_root(&repo_root)
            .into_iter()
            .filter(|k| matches!(k.bucket, ChangeBucket::Unstaged | ChangeBucket::Untracked))
            .map(|k| (k.path, k.bucket == ChangeBucket::Untracked))
            .collect();
        if items.is_empty() {
            return;
        }
        self.set_pending_discard_for_root(&repo_root, Some(PendingDiscard { items }));
        cx.notify();
    }
    pub(super) fn on_git_ours_selected(
        &mut self,
        _: &GitOursSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(repo_root) = self.context_menu_repo_root() else {
            return;
        };
        let paths: Vec<String> = self
            .collect_git_selection_for_root(&repo_root)
            .into_iter()
            .filter(|k| k.bucket == ChangeBucket::Conflicted)
            .map(|k| k.path)
            .collect();
        if paths.is_empty() {
            return;
        }
        let count = paths.len();
        if let Some(selected) = self.git_selected_mut_for_root(&repo_root) {
            selected.clear();
        }
        self.run_git_file_operation(
            repo_root,
            format!("Took ours for {count} file(s)"),
            move |repo| {
                for path in &paths {
                    repo.checkout_ours(path)?;
                }
                Ok(())
            },
            window,
            cx,
        );
    }
    pub(super) fn on_git_theirs_selected(
        &mut self,
        _: &GitTheirsSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(repo_root) = self.context_menu_repo_root() else {
            return;
        };
        let paths: Vec<String> = self
            .collect_git_selection_for_root(&repo_root)
            .into_iter()
            .filter(|k| k.bucket == ChangeBucket::Conflicted)
            .map(|k| k.path)
            .collect();
        if paths.is_empty() {
            return;
        }
        let count = paths.len();
        if let Some(selected) = self.git_selected_mut_for_root(&repo_root) {
            selected.clear();
        }
        self.run_git_file_operation(
            repo_root,
            format!("Took theirs for {count} file(s)"),
            move |repo| {
                for path in &paths {
                    repo.checkout_theirs(path)?;
                }
                Ok(())
            },
            window,
            cx,
        );
    }
    pub(super) fn on_git_open_selected(
        &mut self,
        _: &GitOpenSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(repo_root) = self.context_menu_repo_root() else {
            return;
        };
        let Some(key) = self
            .collect_git_selection_for_root(&repo_root)
            .into_iter()
            .next()
        else {
            return;
        };
        self.open_git_file_in_editor(&repo_root, &key.path, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use creso_git::{FileChangeKind, RepoSummary, StatusEntry};

    use super::{
        optimistically_stage_all, optimistically_stage_paths, optimistically_unstage_all,
        optimistically_unstage_paths, ordered_git_keys, resolve_git_row_action_targets,
        select_git_key_range,
    };
    use crate::git_panel::{ChangeBucket, GitChangeKey};

    fn key(path: &str, bucket: ChangeBucket) -> GitChangeKey {
        GitChangeKey {
            path: path.to_owned(),
            bucket,
        }
    }

    fn entry(path: &str, kind: FileChangeKind) -> StatusEntry {
        StatusEntry {
            path: path.to_owned(),
            original_path: None,
            kind,
            is_submodule: false,
        }
    }

    fn submodule(path: &str, kind: FileChangeKind) -> StatusEntry {
        StatusEntry {
            path: path.to_owned(),
            original_path: None,
            kind,
            is_submodule: true,
        }
    }

    fn empty_summary() -> RepoSummary {
        RepoSummary {
            repo_root: PathBuf::from("/tmp/repo"),
            branch: String::from("main"),
            detached: false,
            upstream: None,
            ahead: 0,
            behind: 0,
            staged: Vec::new(),
            unstaged: Vec::new(),
            untracked: Vec::new(),
            conflicted: Vec::new(),
            in_merge: false,
            in_rebase: false,
        }
    }

    #[test]
    fn ordered_keys_follow_bucket_order() {
        let mut summary = empty_summary();
        summary.conflicted = vec![entry("c.rs", FileChangeKind::Conflicted)];
        summary.staged = vec![entry("s.rs", FileChangeKind::Modified)];
        summary.unstaged = vec![entry("u.rs", FileChangeKind::Modified)];
        summary.untracked = vec![entry("n.rs", FileChangeKind::Untracked)];
        let keys = ordered_git_keys(&summary);
        assert_eq!(
            keys,
            vec![
                key("c.rs", ChangeBucket::Conflicted),
                key("s.rs", ChangeBucket::Staged),
                key("u.rs", ChangeBucket::Unstaged),
                key("n.rs", ChangeBucket::Untracked),
            ]
        );
    }

    #[test]
    fn ordered_keys_keep_staged_submodules_in_staged_and_append_unstaged_submodules() {
        let mut summary = empty_summary();
        summary.staged = vec![
            submodule("vendor/lib", FileChangeKind::Modified),
            entry("app.rs", FileChangeKind::Modified),
        ];
        summary.unstaged = vec![
            entry("main.rs", FileChangeKind::Modified),
            submodule("deps/tool", FileChangeKind::Modified),
        ];
        let keys = ordered_git_keys(&summary);
        assert_eq!(
            keys,
            vec![
                key("vendor/lib", ChangeBucket::Staged),
                key("app.rs", ChangeBucket::Staged),
                key("main.rs", ChangeBucket::Unstaged),
                key("deps/tool", ChangeBucket::Unstaged),
            ]
        );
    }

    #[test]
    fn range_select_forward_and_backward() {
        let ordered = vec![
            key("a", ChangeBucket::Staged),
            key("b", ChangeBucket::Staged),
            key("c", ChangeBucket::Staged),
            key("d", ChangeBucket::Unstaged),
        ];
        let anchor = key("b", ChangeBucket::Staged);
        let target = key("d", ChangeBucket::Unstaged);
        let (selected, new_anchor) = select_git_key_range(&ordered, Some(&anchor), &target);
        assert_eq!(new_anchor, anchor);
        assert_eq!(selected.len(), 3);
        assert!(selected.contains(&key("b", ChangeBucket::Staged)));
        assert!(selected.contains(&key("c", ChangeBucket::Staged)));
        assert!(selected.contains(&key("d", ChangeBucket::Unstaged)));

        let (selected, _) = select_git_key_range(&ordered, Some(&target), &anchor);
        assert_eq!(selected.len(), 3);
    }

    #[test]
    fn range_select_without_anchor_selects_target() {
        let ordered = vec![
            key("a", ChangeBucket::Staged),
            key("b", ChangeBucket::Staged),
        ];
        let target = key("b", ChangeBucket::Staged);
        let (selected, new_anchor) = select_git_key_range(&ordered, None, &target);
        assert_eq!(selected, HashSet::from([target.clone()]));
        assert_eq!(new_anchor, target);
    }

    #[test]
    fn range_select_unknown_anchor_falls_back_to_target() {
        let ordered = vec![
            key("a", ChangeBucket::Staged),
            key("b", ChangeBucket::Staged),
        ];
        let stale = key("gone", ChangeBucket::Staged);
        let target = key("b", ChangeBucket::Staged);
        let (selected, new_anchor) = select_git_key_range(&ordered, Some(&stale), &target);
        assert_eq!(selected, HashSet::from([target]));
        assert_eq!(new_anchor, stale);
    }

    #[test]
    fn row_action_applies_to_all_compatible_selected_files_when_clicked_is_selected() {
        let selected = HashSet::from([
            key("a.rs", ChangeBucket::Unstaged),
            key("b.rs", ChangeBucket::Untracked),
            key("c.rs", ChangeBucket::Staged),
        ]);

        // Clicking `+` on a selected unstaged/untracked row targets all selected unstaged+untracked rows.
        let targets =
            resolve_git_row_action_targets(&key("a.rs", ChangeBucket::Unstaged), &selected);
        assert_eq!(
            targets,
            vec![
                key("a.rs", ChangeBucket::Unstaged),
                key("b.rs", ChangeBucket::Untracked),
            ]
        );

        // Clicking `−` on a selected staged row targets only selected staged rows.
        let staged_targets =
            resolve_git_row_action_targets(&key("c.rs", ChangeBucket::Staged), &selected);
        assert_eq!(staged_targets, vec![key("c.rs", ChangeBucket::Staged)]);

        // Clicking `+` on an unselected row targets ONLY that single row.
        let single =
            resolve_git_row_action_targets(&key("other.rs", ChangeBucket::Unstaged), &selected);
        assert_eq!(single, vec![key("other.rs", ChangeBucket::Unstaged)]);
    }

    #[test]
    fn optimistic_stage_moves_unstaged_and_untracked_into_staged() {
        let mut summary = empty_summary();
        summary.unstaged = vec![entry("a.rs", FileChangeKind::Modified)];
        summary.untracked = vec![entry("b.rs", FileChangeKind::Untracked)];
        summary.staged = vec![entry("keep.rs", FileChangeKind::Modified)];

        optimistically_stage_paths(&mut summary, &[String::from("a.rs"), String::from("b.rs")]);

        assert_eq!(summary.unstaged, Vec::<StatusEntry>::new());
        assert_eq!(summary.untracked, Vec::<StatusEntry>::new());
        assert_eq!(summary.staged.len(), 3);
        assert!(
            summary
                .staged
                .iter()
                .any(|e| e.path == "a.rs" && e.kind == FileChangeKind::Modified)
        );
        assert!(
            summary
                .staged
                .iter()
                .any(|e| e.path == "b.rs" && e.kind == FileChangeKind::Added)
        );
        assert!(summary.staged.iter().any(|e| e.path == "keep.rs"));
    }

    #[test]
    fn optimistic_unstage_splits_added_to_untracked_and_modified_to_unstaged() {
        let mut summary = empty_summary();
        summary.staged = vec![
            entry("new.rs", FileChangeKind::Added),
            entry("edit.rs", FileChangeKind::Modified),
        ];

        optimistically_unstage_paths(
            &mut summary,
            &[String::from("new.rs"), String::from("edit.rs")],
        );

        assert_eq!(summary.staged, Vec::<StatusEntry>::new());
        assert_eq!(
            summary.untracked,
            vec![entry("new.rs", FileChangeKind::Untracked)]
        );
        assert_eq!(
            summary.unstaged,
            vec![entry("edit.rs", FileChangeKind::Modified)]
        );
    }

    #[test]
    fn optimistic_stage_all_and_unstage_all_round_trip_lists() {
        let mut summary = empty_summary();
        summary.unstaged = vec![entry("a.rs", FileChangeKind::Modified)];
        summary.untracked = vec![entry("b.rs", FileChangeKind::Untracked)];

        optimistically_stage_all(&mut summary);
        assert_eq!(summary.unstaged, Vec::<StatusEntry>::new());
        assert_eq!(summary.untracked, Vec::<StatusEntry>::new());
        assert_eq!(summary.staged.len(), 2);

        optimistically_unstage_all(&mut summary);
        assert_eq!(summary.staged, Vec::<StatusEntry>::new());
        assert_eq!(
            summary.unstaged,
            vec![entry("a.rs", FileChangeKind::Modified)]
        );
        assert_eq!(
            summary.untracked,
            vec![entry("b.rs", FileChangeKind::Untracked)]
        );
    }

    #[test]
    fn optimistic_stage_unknown_path_is_noop() {
        let mut summary = empty_summary();
        summary.unstaged = vec![entry("a.rs", FileChangeKind::Modified)];
        optimistically_stage_paths(&mut summary, &[String::from("missing.rs")]);
        assert_eq!(
            summary.unstaged,
            vec![entry("a.rs", FileChangeKind::Modified)]
        );
        assert_eq!(summary.staged, Vec::<StatusEntry>::new());
    }
}
