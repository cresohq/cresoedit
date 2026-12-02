//! Git diffs, conflict views, hunk apply, and editor gutter marks.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_core::{Document, DocumentId};
use creso_git::{
    GitRepo, GutterChangeKind, HunkApplyMode, ImageDiffBytes, compute_gutter_marks,
    find_hunk_for_line,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::diff::{DiffEvent, DiffFile, DiffMode, DiffSide, DiffState};
use gpui_kit::component::input::GutterDecoration;
use gpui_kit::{AppContext, Context, Entity, Subscription, Window};

use super::CresoWorkspace;
use super::git_image_diff::{
    image_diff_content_fingerprint, images_from_diff_bytes, raster_image_format_from_path,
};
use crate::git_panel::ActiveDiffView;

/// Fingerprint of the patch or conflict text shown in the live diff pane.
pub(crate) fn live_diff_content_fingerprint(content: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

/// Recomputed working-tree / index / conflict content for an open live diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LiveDiffRecompute {
    /// Transient read/diff failure — keep the current pane.
    Unavailable,
    /// Path no longer differs (or conflict file disappeared).
    Gone,
    /// Fresh unified diff patch for staged/unstaged/untracked views.
    Patch(String),
    /// Fresh conflicted working-tree file text.
    Conflict(String),
    /// Fresh before/after raster image bytes.
    Image(ImageDiffBytes),
}

/// How the open live diff should react to a recompute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LiveDiffApply {
    Keep,
    Close,
    Replace,
}

/// Decides whether a live (non-commit) diff pane should update after a recompute.
pub(crate) fn live_diff_apply_decision(
    current_fingerprint: u64,
    source: &LiveDiffRecompute,
) -> LiveDiffApply {
    match source {
        LiveDiffRecompute::Unavailable => LiveDiffApply::Keep,
        LiveDiffRecompute::Gone => LiveDiffApply::Close,
        LiveDiffRecompute::Patch(content) | LiveDiffRecompute::Conflict(content) => {
            if live_diff_content_fingerprint(content) == current_fingerprint {
                LiveDiffApply::Keep
            } else {
                LiveDiffApply::Replace
            }
        }
        LiveDiffRecompute::Image(bytes) => {
            if bytes.is_empty() || bytes.sides_equal() {
                LiveDiffApply::Close
            } else if image_diff_content_fingerprint(bytes) == current_fingerprint {
                LiveDiffApply::Keep
            } else {
                LiveDiffApply::Replace
            }
        }
    }
}

/// Identity of the live (non-commit) diff currently open in the center pane.
#[derive(Debug, Clone, Copy)]
struct LiveDiffTarget<'a> {
    repo_root: &'a Path,
    rel_path: &'a str,
    staged: bool,
    untracked: bool,
    is_conflict: bool,
}

/// Whether an [`ActiveDiffView`] still refers to the same live pane target.
fn same_live_diff_target(diff: &ActiveDiffView, target: LiveDiffTarget<'_>) -> bool {
    diff.commit_rev.is_none()
        && diff.repo_root == target.repo_root
        && diff.rel_path == target.rel_path
        && diff.staged == target.staged
        && diff.untracked == target.untracked
        && diff.is_conflict == target.is_conflict
}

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
                    slot.head_text = head_text.map(|text| match slot.git_blame.as_ref() {
                        Some(blame) if blame.head_text().as_ref() == text => {
                            Arc::clone(blame.head_text())
                        }
                        _ => Arc::<str>::from(text),
                    });
                }
                ws.recompute_editor_gutter_in_memory(doc_id, cx);
            });
        })
        .detach();
    }
    pub(super) fn apply_editor_gutter_marks(
        slot: &super::editor::EditorSlot,
        marks: Vec<creso_git::GutterMark>,
        cx: &mut Context<'_, Self>,
    ) {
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
        Self::apply_editor_gutter_marks(slot, marks, cx);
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
        let diff_mode = self.git.diff_mode;
        let rel_for_git = rel_path.clone();
        let open_as_image = raster_image_format_from_path(Path::new(&rel_path)).is_some();

        cx.spawn_in(window, async move |this, cx| {
            if open_as_image {
                let image_result = cx
                    .background_executor()
                    .spawn(async move { repo.image_diff_bytes(&rel_for_git, staged, untracked) })
                    .await;
                let _ = this.update(cx, |ws, cx| match image_result {
                    Ok(bytes) if bytes.is_empty() || bytes.sides_equal() => {
                        ws.set_info(format!("No differences for {rel_path}"));
                        cx.notify();
                    }
                    Ok(bytes) => {
                        if let Some(image) = images_from_diff_bytes(&rel_path, bytes.clone()) {
                            ws.present_active_diff(ActiveDiffView {
                                repo_root,
                                rel_path,
                                staged,
                                untracked,
                                is_conflict: false,
                                commit_rev: None,
                                content_fingerprint: image_diff_content_fingerprint(&bytes),
                                hunks: Vec::new(),
                                state: None,
                                image: Some(image),
                                _subscription: None,
                            });
                        } else {
                            ws.set_error(format!("Could not decode image diff for {rel_path}"));
                        }
                        cx.notify();
                    }
                    Err(err) => {
                        ws.set_error(format!("Git image diff failed: {err}"));
                        cx.notify();
                    }
                });
                return;
            }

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
                        let content_fingerprint = live_diff_content_fingerprint(&patch);
                        let hunks = GitRepo::parse_diff_hunks(&patch);
                        let state = cx.new(|cx| DiffState::new(files, cx).with_mode(diff_mode));
                        ws.present_active_diff(ActiveDiffView {
                            repo_root,
                            rel_path,
                            staged,
                            untracked,
                            is_conflict: false,
                            commit_rev: None,
                            content_fingerprint,
                            hunks,
                            state: Some(state),
                            image: None,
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
        let diff_mode = self.git.diff_mode;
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
                        let content_fingerprint = live_diff_content_fingerprint(&text);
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
                            content_fingerprint,
                            hunks: Vec::new(),
                            state: Some(state),
                            image: None,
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

    /// Recomputes the open working-tree / index / conflict diff after disk changes.
    ///
    /// Historical commit diffs are left alone. Called from the project watcher alongside
    /// open-editor reloads so agent/background edits update the Git diff pane in place.
    pub(crate) fn refresh_active_diff_async(&self, window: &Window, cx: &Context<'_, Self>) {
        let Some(diff) = &self.git.active_diff else {
            return;
        };
        if diff.commit_rev.is_some() || self.git_repo_is_busy(cx) {
            return;
        }
        let Some(repo) = self.git_repo_for_root(&diff.repo_root) else {
            return;
        };

        let repo_root = diff.repo_root.clone();
        let rel_path = diff.rel_path.clone();
        let staged = diff.staged;
        let untracked = diff.untracked;
        let is_conflict = diff.is_conflict;
        let rel_for_git = rel_path.clone();

        let refresh_as_image = raster_image_format_from_path(Path::new(&rel_path)).is_some();

        cx.spawn_in(window, async move |this, cx| {
            let recomputed = cx
                .background_executor()
                .spawn(async move {
                    if is_conflict {
                        let full = repo.root().join(&rel_for_git);
                        std::fs::read_to_string(full)
                            .map_or(LiveDiffRecompute::Gone, LiveDiffRecompute::Conflict)
                    } else if refresh_as_image {
                        match repo.image_diff_bytes(&rel_for_git, staged, untracked) {
                            Ok(bytes) if bytes.is_empty() || bytes.sides_equal() => {
                                LiveDiffRecompute::Gone
                            }
                            Ok(bytes) => LiveDiffRecompute::Image(bytes),
                            Err(_) => LiveDiffRecompute::Unavailable,
                        }
                    } else {
                        match repo.diff_file(&rel_for_git, staged, untracked) {
                            Ok(patch) if patch.trim().is_empty() => LiveDiffRecompute::Gone,
                            Ok(patch) => LiveDiffRecompute::Patch(patch),
                            Err(_) => LiveDiffRecompute::Unavailable,
                        }
                    }
                })
                .await;

            let _ = this.update(cx, |ws, cx| {
                ws.apply_live_diff_recompute(
                    LiveDiffTarget {
                        repo_root: &repo_root,
                        rel_path: &rel_path,
                        staged,
                        untracked,
                        is_conflict,
                    },
                    &recomputed,
                    cx,
                );
            });
        })
        .detach();
    }

    fn apply_live_diff_recompute(
        &mut self,
        target: LiveDiffTarget<'_>,
        recomputed: &LiveDiffRecompute,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(fingerprint) = self.git.active_diff.as_ref().and_then(|diff| {
            same_live_diff_target(diff, target).then_some(diff.content_fingerprint)
        }) else {
            return;
        };

        match live_diff_apply_decision(fingerprint, recomputed) {
            LiveDiffApply::Keep => {}
            LiveDiffApply::Close => {
                self.git.active_diff = None;
                self.set_info(format!("No differences for {}", target.rel_path));
                cx.notify();
            }
            LiveDiffApply::Replace => match recomputed {
                LiveDiffRecompute::Patch(patch) => {
                    self.replace_live_diff_patch(patch, cx);
                }
                LiveDiffRecompute::Conflict(text) => {
                    self.replace_live_conflict_text(target.rel_path, text, cx);
                }
                LiveDiffRecompute::Image(bytes) => {
                    self.replace_live_image_diff(target.rel_path, bytes.clone(), cx);
                }
                LiveDiffRecompute::Unavailable | LiveDiffRecompute::Gone => {}
            },
        }
    }

    fn replace_live_diff_patch(&mut self, patch: &str, cx: &mut Context<'_, Self>) {
        let fingerprint = live_diff_content_fingerprint(patch);
        let hunks = GitRepo::parse_diff_hunks(patch);
        match DiffFile::parse(patch) {
            Ok(files) => {
                if let Some(diff) = &mut self.git.active_diff {
                    diff.content_fingerprint = fingerprint;
                    diff.hunks = hunks;
                    if let Some(state) = diff.state.clone() {
                        state.update(cx, |state, cx| state.set_files(files, cx));
                    }
                }
                cx.notify();
            }
            Err(err) => {
                self.set_error(format!("Could not parse diff: {err}"));
                cx.notify();
            }
        }
    }

    fn replace_live_conflict_text(
        &mut self,
        rel_path: &str,
        text: &str,
        cx: &mut Context<'_, Self>,
    ) {
        let fingerprint = live_diff_content_fingerprint(text);
        match DiffFile::parse_conflicts(rel_path.to_owned(), text) {
            Ok(file) if file.conflicts().is_empty() => {
                self.git.active_diff = None;
                self.set_info(format!("No differences for {rel_path}"));
                cx.notify();
            }
            Ok(file) => {
                if let Some(diff) = &mut self.git.active_diff {
                    diff.content_fingerprint = fingerprint;
                    diff.hunks = Vec::new();
                    if let Some(state) = diff.state.clone() {
                        state.update(cx, |state, cx| state.set_files(vec![file], cx));
                    }
                }
                cx.notify();
            }
            Err(_) => {
                self.git.active_diff = None;
                self.set_info(format!("No differences for {rel_path}"));
                cx.notify();
            }
        }
    }

    fn replace_live_image_diff(
        &mut self,
        rel_path: &str,
        bytes: ImageDiffBytes,
        cx: &mut Context<'_, Self>,
    ) {
        let fingerprint = image_diff_content_fingerprint(&bytes);
        if let Some(image) = images_from_diff_bytes(rel_path, bytes) {
            if let Some(diff) = &mut self.git.active_diff {
                diff.content_fingerprint = fingerprint;
                diff.hunks = Vec::new();
                diff.state = None;
                diff.image = Some(image);
            }
        } else {
            self.set_error(format!("Could not decode image diff for {rel_path}"));
        }
        cx.notify();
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
        let Some(diff) = &self.git.active_diff else {
            return;
        };
        if diff.is_conflict || diff.untracked || diff.hunks.is_empty() || diff.image.is_some() {
            self.set_error(String::from("No hunk available for this view"));
            cx.notify();
            return;
        }

        let Some(state) = diff.state.as_ref() else {
            self.set_error(String::from("No hunk available for this view"));
            cx.notify();
            return;
        };
        let selected = state.read(cx).selected_lines();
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
                None,
                move |repo| repo.apply_hunk(&rel_path, &hunk, mode),
                window,
                cx,
            );
        }
    }
    pub(crate) fn toggle_diff_mode(&mut self, cx: &mut Context<'_, Self>) {
        self.git.diff_mode = match self.git.diff_mode {
            DiffMode::Split => DiffMode::Unified,
            _ => DiffMode::Split,
        };
        let next = self.git.diff_mode;
        if let Some(diff) = &self.git.active_diff
            && let Some(state) = &diff.state
        {
            state.update(cx, |state, cx| state.set_mode(next, cx));
        }
        cx.notify();
    }
    pub(crate) fn close_diff_view(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.git.active_diff = None;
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
        self.git.active_diff = None;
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
        let diff_mode = self.git.diff_mode;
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
                            content_fingerprint: live_diff_content_fingerprint(&patch),
                            hunks: Vec::new(),
                            state: Some(state),
                            image: None,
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
        self.agent_fullscreen_open = false;
        self.git.active_diff = Some(view);
    }
}

#[cfg(test)]
mod tests {
    use creso_git::ImageDiffBytes;

    use super::super::git_image_diff::image_diff_content_fingerprint;
    use super::{
        LiveDiffApply, LiveDiffRecompute, live_diff_apply_decision, live_diff_content_fingerprint,
    };

    #[test]
    fn fingerprint_changes_when_patch_content_changes() {
        let first = live_diff_content_fingerprint("diff --git a/a b/a\n+one\n");
        let same = live_diff_content_fingerprint("diff --git a/a b/a\n+one\n");
        let second = live_diff_content_fingerprint("diff --git a/a b/a\n+two\n");
        assert_eq!(first, same);
        assert_ne!(first, second);
    }

    #[test]
    fn live_diff_keeps_view_on_transient_errors_and_identical_content() {
        let patch = String::from("diff --git a/a b/a\n+one\n");
        let fingerprint = live_diff_content_fingerprint(&patch);
        assert_eq!(
            live_diff_apply_decision(fingerprint, &LiveDiffRecompute::Unavailable),
            LiveDiffApply::Keep
        );
        assert_eq!(
            live_diff_apply_decision(fingerprint, &LiveDiffRecompute::Patch(patch.clone())),
            LiveDiffApply::Keep
        );
        assert_eq!(
            live_diff_apply_decision(fingerprint, &LiveDiffRecompute::Conflict(patch)),
            LiveDiffApply::Keep
        );
    }

    #[test]
    fn live_diff_closes_when_gone_and_replaces_when_content_changes() {
        let fingerprint = live_diff_content_fingerprint("old");
        assert_eq!(
            live_diff_apply_decision(fingerprint, &LiveDiffRecompute::Gone),
            LiveDiffApply::Close
        );
        assert_eq!(
            live_diff_apply_decision(
                fingerprint,
                &LiveDiffRecompute::Patch(String::from("new patch"))
            ),
            LiveDiffApply::Replace
        );
        assert_eq!(
            live_diff_apply_decision(
                fingerprint,
                &LiveDiffRecompute::Conflict(String::from("new conflict text"))
            ),
            LiveDiffApply::Replace
        );
    }

    #[test]
    fn live_image_diff_keeps_closes_and_replaces() {
        let bytes = ImageDiffBytes {
            old: Some(vec![1, 2, 3]),
            new: Some(vec![4, 5, 6]),
        };
        let fingerprint = image_diff_content_fingerprint(&bytes);
        assert_eq!(
            live_diff_apply_decision(fingerprint, &LiveDiffRecompute::Image(bytes)),
            LiveDiffApply::Keep
        );
        assert_eq!(
            live_diff_apply_decision(
                fingerprint,
                &LiveDiffRecompute::Image(ImageDiffBytes {
                    old: Some(vec![1, 2, 3]),
                    new: Some(vec![7, 8, 9]),
                })
            ),
            LiveDiffApply::Replace
        );
        assert_eq!(
            live_diff_apply_decision(
                fingerprint,
                &LiveDiffRecompute::Image(ImageDiffBytes {
                    old: Some(vec![1]),
                    new: Some(vec![1]),
                })
            ),
            LiveDiffApply::Close
        );
    }
}
