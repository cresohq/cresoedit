//! Git Changes list selection, range select, and context-menu actions.

mod optimistic;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use creso_git::{RepoSummary, StatusEntry};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{ClickEvent, Context, Pixels, Point, Window};

use self::optimistic::{
    optimistically_stage_all, optimistically_stage_paths, optimistically_unstage_all,
    optimistically_unstage_paths,
};
use super::CresoWorkspace;
use super::git_ops::GitMutationKind;
use crate::actions::{
    GitDiscardSelected, GitOpenSelected, GitOursSelected, GitStageSelected, GitTheirsSelected,
    GitUnstageSelected,
};
use crate::git_panel::{ChangeBucket, GitChangeKey, PendingDiscard};

/// Flatten a repo summary into the Changes-list display order.
///
/// Conflicts and staged entries (including staged submodules) appear in their
/// top buckets so staging a submodule visibly moves it into `STAGED CHANGES`.
/// Unstaged and untracked submodule entries are grouped under `SUBMODULES` at
/// the bottom.
pub(super) fn ordered_git_keys(summary: &RepoSummary) -> Vec<GitChangeKey> {
    let mut keys = Vec::new();
    let mut push_all = |entries: &[StatusEntry], bucket: ChangeBucket| {
        for entry in entries {
            keys.push(GitChangeKey {
                path: entry.path.clone(),
                bucket,
            });
        }
    };
    push_all(&summary.conflicted, ChangeBucket::Conflicted);
    push_all(&summary.staged, ChangeBucket::Staged);

    let mut push_regular = |entries: &[StatusEntry], bucket: ChangeBucket| {
        for entry in entries.iter().filter(|entry| !entry.is_submodule) {
            keys.push(GitChangeKey {
                path: entry.path.clone(),
                bucket,
            });
        }
    };
    push_regular(&summary.unstaged, ChangeBucket::Unstaged);
    push_regular(&summary.untracked, ChangeBucket::Untracked);

    let mut push_submodules = |entries: &[StatusEntry], bucket: ChangeBucket| {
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

/// Absolute paths of the selected Git Changes entries for Copy Path / Copy Relative Path.
///
/// Each key's path is the current (post-rename) path shown in the list, joined onto
/// `repo_root`. Sorted by path; a file selected in two buckets (staged and unstaged) appears once.
pub(super) fn git_key_absolute_paths<'a>(
    repo_root: &Path,
    keys: impl IntoIterator<Item = &'a GitChangeKey>,
) -> Vec<PathBuf> {
    let mut paths: Vec<&str> = keys.into_iter().map(|key| key.path.as_str()).collect();
    paths.sort_unstable();
    paths.dedup();
    paths.into_iter().map(|path| repo_root.join(path)).collect()
}

/// Resolves the staged display paths and literal Git restore paths for a staged row action (`−`).
///
/// For every targeted staged rename, includes both the destination path and `original_path` in
/// the restore list so unstaging does not leave the source deletion staged. Staged copies keep
/// only their destination path.
pub(super) fn resolve_git_unstage_row_paths(
    summary: Option<&RepoSummary>,
    clicked: &GitChangeKey,
    selected: &HashSet<GitChangeKey>,
) -> (Vec<String>, Vec<String>) {
    let display_paths: Vec<String> = resolve_git_row_action_targets(clicked, selected)
        .into_iter()
        .filter(|entry| entry.bucket == ChangeBucket::Staged)
        .map(|entry| entry.path)
        .collect();
    let restore_paths = summary.map_or_else(
        || display_paths.clone(),
        |summary| summary.unstage_paths_for(&display_paths),
    );
    (display_paths, restore_paths)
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
        self.explorer.focus_handle.focus(window, cx);
        let mods = event.modifiers();
        if mods.shift {
            self.select_git_range_to(&repo_root, key);
            cx.notify();
            return;
        }
        if crate::actions::is_command_click(mods) {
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
            super::merge_conflicts::open_conflict(self, &repo_root, &key.path, window, cx);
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
        self.explorer.focus_handle.focus(window, cx);
        self.git.context_menu_repo = Some(repo_root.to_path_buf());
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
        let copy_targets = self
            .git_selected_for_root(repo_root)
            .filter(|selected| !selected.is_empty())
            .map_or_else(
                || git_key_absolute_paths(repo_root, [key]),
                |selected| git_key_absolute_paths(repo_root, selected),
            );
        self.set_path_menu_targets(copy_targets, Some(repo_root.join(&key.path)));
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
                tr!("git.git_selection.unstage_2", count)
            } else {
                String::from(tr!("git.shared.unstage"))
            };
            menu = menu.menu(label, Box::new(GitUnstageSelected));
        } else if buckets
            .iter()
            .all(|b| matches!(b, ChangeBucket::Unstaged | ChangeBucket::Untracked))
        {
            let stage_label = if count > 1 {
                tr!("git.git_selection.stage_2", count)
            } else {
                String::from(tr!("git.shared.stage"))
            };
            let discard_label = if count > 1 {
                tr!("git.git_selection.discard_2", count)
            } else {
                String::from(tr!("git.git_selection.discard"))
            };
            menu = menu
                .menu(stage_label, Box::new(GitStageSelected))
                .separator()
                .menu(discard_label, Box::new(GitDiscardSelected));
        } else if buckets.len() == 1 && buckets.contains(&ChangeBucket::Conflicted) {
            menu = menu
                .menu(tr!("git.shared.ours"), Box::new(GitOursSelected))
                .menu(tr!("git.shared.theirs"), Box::new(GitTheirsSelected))
                .separator()
                .menu(tr!("git.shared.open"), Box::new(GitOpenSelected));
        } else {
            menu = menu.menu(tr!("git.shared.open"), Box::new(GitOpenSelected));
        }

        super::path_clipboard::add_path_items(menu.separator()).show(position, window, cx);
    }

    fn context_menu_repo_root(&self) -> Option<PathBuf> {
        self.git
            .context_menu_repo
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
        if clicked.bucket == ChangeBucket::Staged {
            let (display_paths, restore_paths) = resolve_git_unstage_row_paths(
                self.git_summary_for_root(&repo_root),
                clicked,
                selected,
            );
            self.git_unstage_resolved_paths_async(
                repo_root,
                &display_paths,
                restore_paths,
                window,
                cx,
            );
            return;
        }
        let targets = resolve_git_row_action_targets(clicked, selected);
        let paths: Vec<String> = targets.into_iter().map(|k| k.path).collect();
        if paths.is_empty() {
            return;
        }
        self.git_stage_paths_async(repo_root, paths, window, cx);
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

    pub(crate) fn git_stage_paths_async(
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
            tr!("git.git_selection.staged", single)
        } else {
            tr!("git.git_selection.staged_files", count = paths.len())
        };
        if let Some(selected) = self.git_selected_mut_for_root(&repo_root) {
            selected.clear();
        }
        let rollback = self.apply_optimistic_stage(&repo_root, &paths, cx);
        self.run_git_mutation(
            repo_root,
            msg,
            GitMutationKind::Index,
            rollback,
            move |repo| repo.stage_files(&paths),
            window,
            cx,
        );
    }

    pub(super) fn git_unstage_paths_async(
        &mut self,
        repo_root: PathBuf,
        paths: &[String],
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let restore_paths = self.git_summary_for_root(&repo_root).map_or_else(
            || paths.to_vec(),
            |summary| summary.unstage_paths_for(paths),
        );
        self.git_unstage_resolved_paths_async(repo_root, paths, restore_paths, window, cx);
    }

    fn git_unstage_resolved_paths_async(
        &mut self,
        repo_root: PathBuf,
        display_paths: &[String],
        restore_paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if display_paths.is_empty() || restore_paths.is_empty() {
            return;
        }
        let msg = if let [single] = display_paths {
            tr!("git.git_selection.unstaged", single)
        } else {
            tr!(
                "git.git_selection.unstaged_files",
                count = display_paths.len()
            )
        };
        if let Some(selected) = self.git_selected_mut_for_root(&repo_root) {
            selected.clear();
        }
        let rollback = self.apply_optimistic_unstage(&repo_root, display_paths, cx);
        self.run_git_mutation(
            repo_root,
            msg,
            GitMutationKind::Index,
            rollback,
            move |repo| repo.unstage_files(&restore_paths),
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
        self.git_unstage_paths_async(repo_root, &paths, window, cx);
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
            tr!("git.git_selection.took_ours_for_file_s", count),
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
            tr!("git.git_selection.took_theirs_for_file_s", count),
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
        if key.bucket == ChangeBucket::Conflicted {
            super::merge_conflicts::open_conflict(self, &repo_root, &key.path, window, cx);
        } else {
            self.open_git_file_in_editor(&repo_root, &key.path, window, cx);
        }
    }
}

#[cfg(test)]
mod tests;
