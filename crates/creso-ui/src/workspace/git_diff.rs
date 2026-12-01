//! Git diffs, conflict views, hunk apply, and editor gutter marks.

use std::path::{Path, PathBuf};

use creso_core::{Document, DocumentId};
use creso_git::{
    GitRepo, GutterChangeKind, HunkApplyMode, compute_gutter_marks, find_hunk_for_line,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::diff::{DiffEvent, DiffFile, DiffMode, DiffSide, DiffState};
use gpui_kit::component::input::GutterDecoration;
use gpui_kit::{AppContext, Context, Entity, Subscription, Window};

use super::CresoWorkspace;
use crate::git_panel::ActiveDiffView;

impl CresoWorkspace {
    pub(super) fn refresh_all_editor_gutters(&self, window: &Window, cx: &Context<'_, Self>) {
        let doc_ids: Vec<DocumentId> = self.tabs.documents().iter().map(Document::id).collect();
        for doc_id in doc_ids {
            self.refresh_editor_gutter_async(doc_id, window, cx);
        }
    }
    pub(super) fn refresh_editor_gutter_async(
        &self,
        doc_id: DocumentId,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(path) = self.tabs.document(doc_id).and_then(Document::path) else {
            return;
        };
        let Some(repo) = self.git_repo_for_file_path(path) else {
            return;
        };
        let Some(rel_path) = repo.relative_path(path) else {
            return;
        };

        cx.spawn_in(window, async move |this, cx| {
            let head_text = cx
                .background_executor()
                .spawn(async move { repo.head_file_content(&rel_path).ok().flatten() })
                .await;

            let _ = this.update(cx, |ws, cx| {
                if let Some(slot) = ws.editors.get_mut(&doc_id) {
                    slot.head_text = head_text;
                }
                ws.recompute_editor_gutter_in_memory(doc_id, cx);
            });
        })
        .detach();
    }
    pub(super) fn recompute_editor_gutter_in_memory(
        &self,
        doc_id: DocumentId,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };
        let Some(head_text) = slot.head_text.as_deref() else {
            slot.git_gutter.clear(cx);
            return;
        };

        let current_text = slot.state.read(cx).value().to_string();
        let marks = compute_gutter_marks(head_text, &current_text);

        let theme = cx.theme();
        let added_color = theme.success;
        let modified_color = theme.info;
        let deleted_color = theme.danger;

        let decorations: Vec<GutterDecoration> = marks
            .into_iter()
            .map(|mark| {
                let color = match mark.kind {
                    GutterChangeKind::Added => added_color,
                    GutterChangeKind::Modified => modified_color,
                    GutterChangeKind::Deleted => deleted_color,
                };
                GutterDecoration::new(mark.byte_range).with_color(color)
            })
            .collect();

        slot.git_gutter.set(decorations, cx);
    }
    pub(crate) fn git_open_diff_async(
        &self,
        repo_root: PathBuf,
        rel_path: String,
        staged: bool,
        untracked: bool,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(repo) = self.git_repo_for_root(&repo_root) else {
            return;
        };
        let diff_mode = self.diff_mode;
        let rel_for_git = rel_path.clone();

        cx.spawn_in(window, async move |this, cx| {
            let patch_result = cx
                .background_executor()
                .spawn(async move { repo.diff_file(&rel_for_git, staged, untracked) })
                .await;

            let _ = this.update(cx, |ws, cx| match patch_result {
                Ok(patch) if patch.trim().is_empty() => {
                    ws.set_info(format!("No differences for {rel_path}"));
                    cx.notify();
                }
                Ok(patch) => match DiffFile::parse(&patch) {
                    Ok(files) => {
                        let hunks = GitRepo::parse_diff_hunks(&patch);
                        let state = cx.new(|cx| DiffState::new(files, cx).with_mode(diff_mode));
                        ws.present_active_diff(ActiveDiffView {
                            repo_root,
                            rel_path,
                            staged,
                            untracked,
                            is_conflict: false,
                            commit_rev: None,
                            hunks,
                            state,
                            _subscription: None,
                        });
                        cx.notify();
                    }
                    Err(err) => {
                        ws.set_error(format!("Could not parse diff: {err}"));
                        cx.notify();
                    }
                },
                Err(err) => {
                    ws.set_error(format!("Git diff failed: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(crate) fn git_open_conflict_async(
        &self,
        repo_root: PathBuf,
        rel_path: String,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(repo) = self.git_repo_for_root(&repo_root) else {
            return;
        };
        let diff_mode = self.diff_mode;
        let rel_for_read = rel_path.clone();

        cx.spawn_in(window, async move |this, cx| {
            let read_result = cx
                .background_executor()
                .spawn(async move {
                    let full = repo.root().join(&rel_for_read);
                    std::fs::read_to_string(full).map_err(creso_git::GitError::from)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| match read_result {
                Ok(text) => match DiffFile::parse_conflicts(rel_path.clone(), &text) {
                    Ok(file) => {
                        let state =
                            cx.new(|cx| DiffState::new(vec![file], cx).with_mode(diff_mode));
                        let subscription =
                            Self::subscribe_conflict_diff(&state, repo_root.clone(), window, cx);
                        ws.present_active_diff(ActiveDiffView {
                            repo_root,
                            rel_path,
                            staged: false,
                            untracked: false,
                            is_conflict: true,
                            commit_rev: None,
                            hunks: Vec::new(),
                            state,
                            _subscription: Some(subscription),
                        });
                        cx.notify();
                    }
                    Err(err) => {
                        ws.set_error(format!("Could not parse conflicts: {err}"));
                        cx.notify();
                    }
                },
                Err(err) => {
                    ws.set_error(format!("Could not read conflicted file: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn subscribe_conflict_diff(
        state: &Entity<DiffState>,
        repo_root: PathBuf,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> Subscription {
        cx.subscribe_in(
            state,
            window,
            move |this, state, event: &DiffEvent, window, cx| {
                let DiffEvent::ConflictResolved(path, _) = event else {
                    return;
                };
                let Some(text) = state.read(cx).resolved_text(path) else {
                    return;
                };
                let rel_path = path.to_string();
                this.git_write_resolved_conflict_async(
                    repo_root.clone(),
                    rel_path,
                    text,
                    window,
                    cx,
                );
            },
        )
    }
    pub(crate) fn git_write_resolved_conflict_async(
        &mut self,
        repo_root: PathBuf,
        rel_path: String,
        content: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = format!("Resolved conflict: {rel_path}");
        self.run_git_file_operation(
            repo_root,
            msg,
            move |repo| repo.write_and_stage(&rel_path, &content),
            window,
            cx,
        );
    }
    pub(crate) fn git_checkout_ours_async(
        &mut self,
        repo_root: PathBuf,
        rel_path: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = format!("Took ours: {rel_path}");
        self.run_git_file_operation(
            repo_root,
            msg,
            move |repo| repo.checkout_ours(&rel_path),
            window,
            cx,
        );
    }
    pub(crate) fn git_checkout_theirs_async(
        &mut self,
        repo_root: PathBuf,
        rel_path: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = format!("Took theirs: {rel_path}");
        self.run_git_file_operation(
            repo_root,
            msg,
            move |repo| repo.checkout_theirs(&rel_path),
            window,
            cx,
        );
    }
    /// Stages, unstages, or discards the hunk under the current line selection
    /// (falls back to the first hunk when nothing is selected).
    pub(crate) fn git_apply_selected_hunk_async(
        &mut self,
        unstage: bool,
        discard: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(diff) = &self.active_diff else {
            return;
        };
        if diff.is_conflict || diff.untracked || diff.hunks.is_empty() {
            self.set_error(String::from("No hunk available for this view"));
            cx.notify();
            return;
        }

        let selected = diff.state.read(cx).selected_lines();
        let hunk = selected.map_or_else(
            || diff.hunks.first().cloned(),
            |range| {
                let on_new_side = range.side() == DiffSide::Modified;
                let line = u32::try_from(range.start()).unwrap_or(1);
                find_hunk_for_line(&diff.hunks, on_new_side, line)
                    .or_else(|| diff.hunks.first())
                    .cloned()
            },
        );

        let Some(hunk) = hunk else {
            self.set_error(String::from("No hunk found for selection"));
            cx.notify();
            return;
        };

        let repo_root = diff.repo_root.clone();
        let rel_path = diff.rel_path.clone();
        let mode = if discard {
            HunkApplyMode::Discard
        } else if unstage {
            HunkApplyMode::Unstage
        } else {
            HunkApplyMode::Stage
        };
        let verb = match mode {
            HunkApplyMode::Stage => "Staged hunk",
            HunkApplyMode::Unstage => "Unstaged hunk",
            HunkApplyMode::Discard => "Discarded hunk",
        };
        let msg = format!("{verb} in {rel_path}");
        if discard {
            let paths = [rel_path.clone()];
            self.run_git_discard_operation(
                repo_root,
                msg,
                &paths,
                move |repo| repo.apply_hunk(&rel_path, &hunk, mode),
                window,
                cx,
            );
        } else {
            self.run_git_mutation(
                repo_root,
                msg,
                true,
                false,
                move |repo| repo.apply_hunk(&rel_path, &hunk, mode),
                window,
                cx,
            );
        }
    }
    pub(crate) fn toggle_diff_mode(&mut self, cx: &mut Context<'_, Self>) {
        self.diff_mode = match self.diff_mode {
            DiffMode::Split => DiffMode::Unified,
            _ => DiffMode::Split,
        };
        let next = self.diff_mode;
        if let Some(diff) = &self.active_diff {
            diff.state.update(cx, |state, cx| state.set_mode(next, cx));
        }
        cx.notify();
    }
    pub(crate) fn close_diff_view(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.active_diff = None;
        self.focus_active_editor(window, cx);
        cx.notify();
    }
    /// Opens a file from Git in the editor, or reveals & expands a directory/submodule folder in
    /// the Files Explorer sidebar.
    pub(crate) fn open_git_file_in_editor(
        &mut self,
        repo_root: &Path,
        rel_path: &str,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let full = repo_root.join(rel_path);
        if full.is_dir() {
            self.reveal_folder_in_explorer(&full, cx);
            return;
        }
        self.active_diff = None;
        self.preview_file(full, true, None, window, cx);
    }
    pub(crate) fn git_open_commit_async(
        &self,
        repo_root: PathBuf,
        rev: String,
        subject: String,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(repo) = self.git_repo_for_root(&repo_root) else {
            return;
        };
        let diff_mode = self.diff_mode;
        let rev_for_git = rev.clone();

        cx.spawn_in(window, async move |this, cx| {
            let patch_result = cx
                .background_executor()
                .spawn(async move { repo.commit_show(&rev_for_git) })
                .await;

            let _ = this.update(cx, |ws, cx| match patch_result {
                Ok(patch) if patch.trim().is_empty() => {
                    ws.set_info(format!("Commit {rev} has no file diff"));
                    cx.notify();
                }
                Ok(patch) => match DiffFile::parse(&patch) {
                    Ok(files) => {
                        let state = cx.new(|cx| DiffState::new(files, cx).with_mode(diff_mode));
                        ws.present_active_diff(ActiveDiffView {
                            repo_root,
                            rel_path: subject,
                            staged: false,
                            untracked: false,
                            is_conflict: false,
                            commit_rev: Some(rev),
                            hunks: Vec::new(),
                            state,
                            _subscription: None,
                        });
                        cx.notify();
                    }
                    Err(err) => {
                        ws.set_error(format!("Could not parse commit diff: {err}"));
                        cx.notify();
                    }
                },
                Err(err) => {
                    ws.set_error(format!("git show failed: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Shows a Git diff/conflict in the center pane, leaving the AI Agents
    /// fullscreen workspace so the diff is visible (same as opening a file).
    fn present_active_diff(&mut self, view: ActiveDiffView) {
        self.agents.fullscreen_open = false;
        self.active_diff = Some(view);
    }
}
