//! Git Changes list selection, range select, and context-menu actions.

use std::collections::HashSet;

use creso_git::RepoSummary;
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{ClickEvent, Context, Pixels, Point, Window};

use super::CresoWorkspace;
use crate::actions::{
    GitDiscardSelected, GitOpenSelected, GitOursSelected, GitStageSelected, GitTheirsSelected,
    GitUnstageSelected,
};
use crate::git_panel::{ChangeBucket, GitChangeKey, PendingDiscard};

/// Flatten a repo summary into the Changes-list display order.
///
/// Regular files keep their bucket sections first; submodule entries are
/// appended last so the Changes tab always shows them at the bottom.
pub(super) fn ordered_git_keys(summary: &RepoSummary) -> Vec<GitChangeKey> {
    let mut keys = Vec::new();
    let mut push_bucket = |entries: &[creso_git::StatusEntry], bucket: ChangeBucket| {
        for entry in entries.iter().filter(|entry| !entry.is_submodule) {
            keys.push(GitChangeKey {
                path: entry.path.clone(),
                bucket,
            });
        }
    };
    push_bucket(&summary.conflicted, ChangeBucket::Conflicted);
    push_bucket(&summary.staged, ChangeBucket::Staged);
    push_bucket(&summary.unstaged, ChangeBucket::Unstaged);
    push_bucket(&summary.untracked, ChangeBucket::Untracked);

    let mut push_submodules = |entries: &[creso_git::StatusEntry], bucket: ChangeBucket| {
        for entry in entries.iter().filter(|entry| entry.is_submodule) {
            keys.push(GitChangeKey {
                path: entry.path.clone(),
                bucket,
            });
        }
    };
    push_submodules(&summary.conflicted, ChangeBucket::Conflicted);
    push_submodules(&summary.staged, ChangeBucket::Staged);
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
        key: GitChangeKey,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.sidebar_focus_handle.focus(window, cx);
        let mods = event.modifiers();
        if mods.shift {
            self.select_git_range_to(key);
            cx.notify();
            return;
        }
        if mods.platform {
            if self.git_selected.contains(&key) {
                self.git_selected.remove(&key);
            } else {
                self.git_selected.insert(key.clone());
            }
            if self.git_selection_anchor.is_none() {
                self.git_selection_anchor = Some(key);
            }
            cx.notify();
            return;
        }

        self.git_selected.clear();
        self.git_selected.insert(key.clone());
        self.git_selection_anchor = Some(key.clone());

        let is_staged = key.bucket == ChangeBucket::Staged;
        let is_untracked = key.bucket == ChangeBucket::Untracked;
        if key.bucket == ChangeBucket::Conflicted {
            self.git_open_conflict_async(key.path, window, cx);
        } else {
            self.git_open_diff_async(key.path, is_staged, is_untracked, window, cx);
        }
        cx.notify();
    }
    pub(super) fn select_git_range_to(&mut self, target: GitChangeKey) {
        let Some(summary) = &self.git_summary else {
            self.git_selected.clear();
            self.git_selected.insert(target);
            return;
        };
        let ordered = ordered_git_keys(summary);
        let (selected, anchor) =
            select_git_key_range(&ordered, self.git_selection_anchor.as_ref(), &target);
        self.git_selected = selected;
        self.git_selection_anchor = Some(anchor);
    }

    pub(crate) fn open_git_changes_context_menu(
        &mut self,
        key: &GitChangeKey,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        // NativeMenu dispatches actions via `Window::dispatch_action` on the focused handle;
        // focus the sidebar first so Git context-menu actions always route on the first click.
        self.sidebar_focus_handle.focus(window, cx);
        if !self.git_selected.contains(key) {
            self.git_selected.clear();
            self.git_selected.insert(key.clone());
            self.git_selection_anchor = Some(key.clone());
        }
        cx.notify();

        let buckets: HashSet<ChangeBucket> = self.git_selected.iter().map(|k| k.bucket).collect();
        let count = self.git_selected.len().max(1);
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
    pub(super) fn collect_git_selection(&self) -> Vec<GitChangeKey> {
        let mut keys: Vec<GitChangeKey> = self.git_selected.iter().cloned().collect();
        keys.sort_by(|a, b| a.path.cmp(&b.path));
        keys
    }
    /// Handles clicking `+` or `−` on a row: acts on all compatible selected rows when the clicked
    /// row is part of the selection, otherwise only on the clicked row.
    pub(crate) fn git_toggle_stage_row_async(
        &mut self,
        clicked: &GitChangeKey,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let targets = resolve_git_row_action_targets(clicked, &self.git_selected);
        let paths: Vec<String> = targets.into_iter().map(|k| k.path).collect();
        if paths.is_empty() {
            return;
        }
        if clicked.bucket == ChangeBucket::Staged {
            self.git_unstage_paths_async(paths, window, cx);
        } else {
            self.git_stage_paths_async(paths, window, cx);
        }
    }

    /// Handles clicking `↶` (discard) on a row: prompts for all compatible selected rows when the
    /// clicked row is part of the selection, otherwise just the clicked row.
    pub(crate) fn git_request_discard_row(
        &mut self,
        clicked: &GitChangeKey,
        cx: &mut Context<'_, Self>,
    ) {
        let items: Vec<(String, bool)> =
            resolve_git_row_action_targets(clicked, &self.git_selected)
                .into_iter()
                .filter(|k| matches!(k.bucket, ChangeBucket::Unstaged | ChangeBucket::Untracked))
                .map(|k| (k.path, k.bucket == ChangeBucket::Untracked))
                .collect();
        if items.is_empty() {
            return;
        }
        self.pending_discard = Some(PendingDiscard { items });
        cx.notify();
    }

    fn git_stage_paths_async(
        &mut self,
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
        self.git_selected.clear();
        self.run_git_mutation(
            msg,
            true,
            false,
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
        self.git_selected.clear();
        self.run_git_mutation(
            msg,
            true,
            false,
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

    pub(super) fn on_git_stage_selected(
        &mut self,
        _: &GitStageSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let paths: Vec<String> = self
            .collect_git_selection()
            .into_iter()
            .filter(|k| matches!(k.bucket, ChangeBucket::Unstaged | ChangeBucket::Untracked))
            .map(|k| k.path)
            .collect();
        self.git_stage_paths_async(paths, window, cx);
    }
    pub(super) fn on_git_unstage_selected(
        &mut self,
        _: &GitUnstageSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let paths: Vec<String> = self
            .collect_git_selection()
            .into_iter()
            .filter(|k| k.bucket == ChangeBucket::Staged)
            .map(|k| k.path)
            .collect();
        self.git_unstage_paths_async(paths, window, cx);
    }
    pub(super) fn on_git_discard_selected(
        &mut self,
        _: &GitDiscardSelected,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let items: Vec<(String, bool)> = self
            .collect_git_selection()
            .into_iter()
            .filter(|k| matches!(k.bucket, ChangeBucket::Unstaged | ChangeBucket::Untracked))
            .map(|k| (k.path, k.bucket == ChangeBucket::Untracked))
            .collect();
        if items.is_empty() {
            return;
        }
        self.pending_discard = Some(PendingDiscard { items });
        cx.notify();
    }
    pub(super) fn on_git_ours_selected(
        &mut self,
        _: &GitOursSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let paths: Vec<String> = self
            .collect_git_selection()
            .into_iter()
            .filter(|k| k.bucket == ChangeBucket::Conflicted)
            .map(|k| k.path)
            .collect();
        if paths.is_empty() {
            return;
        }
        let count = paths.len();
        self.git_selected.clear();
        self.run_git_file_operation(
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
        let paths: Vec<String> = self
            .collect_git_selection()
            .into_iter()
            .filter(|k| k.bucket == ChangeBucket::Conflicted)
            .map(|k| k.path)
            .collect();
        if paths.is_empty() {
            return;
        }
        let count = paths.len();
        self.git_selected.clear();
        self.run_git_file_operation(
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
        let Some(key) = self.collect_git_selection().into_iter().next() else {
            return;
        };
        self.open_git_file_in_editor(&key.path, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use creso_git::{FileChangeKind, RepoSummary, StatusEntry};

    use super::{ordered_git_keys, resolve_git_row_action_targets, select_git_key_range};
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
    fn ordered_keys_append_submodules_after_regular_files() {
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
                key("app.rs", ChangeBucket::Staged),
                key("main.rs", ChangeBucket::Unstaged),
                key("vendor/lib", ChangeBucket::Staged),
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
}
