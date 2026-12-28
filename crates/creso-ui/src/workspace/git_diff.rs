//! Git diffs, hunk apply, and editor gutter marks.

mod first_change;
mod gutter;
mod live;

use std::path::{Path, PathBuf};

use creso_core::TextEncoding;
use creso_git::{GitRepo, HunkApplyMode, ImageDiffBytes, find_hunk_for_line};
use creso_kit::component::diff::{DiffFile, DiffLineRange, DiffMode, DiffSide, DiffState};
use creso_kit::{AppContext, Context, Window};

use super::CresoWorkspace;
use super::git_image_diff::{
    image_diff_content_fingerprint, images_from_diff_bytes, raster_image_format_from_path,
};
use super::git_ops::GitMutationKind;
use super::read_failure::{failure_news, show_failure_news};
use crate::git_panel::ActiveDiffView;
pub(crate) use live::live_diff_content_fingerprint;
use live::{
    LiveDiffApply, LiveDiffRecompute, LiveDiffTarget, apply_hunk_in, decoded_diff,
    live_diff_apply_decision, same_live_diff_target,
};

impl CresoWorkspace {
    /// Encoding of the open tab for `path`, if the file is open.
    pub(super) fn open_tab_encoding(&self, path: &Path) -> Option<TextEncoding> {
        let id = self.tabs.document_id_for_path(path)?;
        self.tabs.document(id).map(creso_core::Document::encoding)
    }

    pub(crate) fn git_open_diff_async(
        &mut self,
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
        let request = self.git.diff_request.begin();
        let diff_mode = self.git.diff_mode;
        let rel_for_git = rel_path.clone();
        let open_as_image = raster_image_format_from_path(Path::new(&rel_path)).is_some();
        let known = self.open_tab_encoding(&repo_root.join(&rel_path));

        cx.spawn_in(window, async move |this, cx| {
            if open_as_image {
                let image_result = cx
                    .background_executor()
                    .spawn(async move { repo.image_diff_bytes(&rel_for_git, staged, untracked) })
                    .await;
                let _ = this.update(cx, |ws, cx| {
                    if !ws.git.diff_request.is_current(request) {
                        return;
                    }
                    match image_result {
                        Ok(bytes) if bytes.is_empty() || bytes.sides_equal() => {
                            ws.set_info(tr!("git.git_diff.no_differences_for", rel_path));
                        }
                        Ok(bytes) => {
                            if let Some(image) = images_from_diff_bytes(&rel_path, bytes.clone()) {
                                ws.present_active_diff(ActiveDiffView {
                                    repo_root,
                                    rel_path,
                                    staged,
                                    untracked,
                                    commit_rev: None,
                                    content_fingerprint: image_diff_content_fingerprint(&bytes),
                                    refresh_failure: None,
                                    hunks: Vec::new(),
                                    encoding: TextEncoding::Utf8,
                                    state: None,
                                    image: Some(image),
                                });
                            } else {
                                ws.set_error(tr!(
                                    "git.git_diff.could_not_decode_image_diff_for",
                                    rel_path
                                ));
                            }
                        }
                        Err(err) => {
                            ws.set_error(tr!("git.git_diff.git_image_diff_failed", err));
                        }
                    }
                    cx.notify();
                });
                return;
            }

            let patch_result = cx
                .background_executor()
                .spawn(async move { decoded_diff(&repo, &rel_for_git, staged, untracked, known) })
                .await;

            let _ = this.update(cx, |ws, cx| {
                if !ws.git.diff_request.is_current(request) {
                    return;
                }
                match patch_result {
                    Ok((patch, _)) if patch.trim().is_empty() => {
                        ws.set_info(tr!("git.git_diff.no_differences_for", rel_path));
                    }
                    Ok((patch, encoding)) => match DiffFile::parse(&patch) {
                        Ok(files) => {
                            let content_fingerprint = live_diff_content_fingerprint(&patch);
                            let hunks = GitRepo::parse_diff_hunks(&patch);
                            let state = cx.new(|cx| DiffState::new(files, cx).with_mode(diff_mode));
                            ws.present_active_diff(ActiveDiffView {
                                repo_root,
                                rel_path,
                                staged,
                                untracked,
                                commit_rev: None,
                                content_fingerprint,
                                refresh_failure: None,
                                hunks,
                                encoding,
                                state: Some(state),
                                image: None,
                            });
                        }
                        Err(err) => ws.set_error(tr!("git.git_diff.could_not_parse_diff", err)),
                    },
                    Err(err) => ws.set_error(tr!("git.git_diff.git_diff_failed", err)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Recomputes the open working-tree / index diff after disk changes.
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
        let rel_for_git = rel_path.clone();
        let known = self.open_tab_encoding(&repo_root.join(&rel_path));

        let refresh_as_image = raster_image_format_from_path(Path::new(&rel_path)).is_some();

        cx.spawn_in(window, async move |this, cx| {
            let (recomputed, encoding) = cx
                .background_executor()
                .spawn(async move {
                    if refresh_as_image {
                        let recompute = match repo.image_diff_bytes(&rel_for_git, staged, untracked)
                        {
                            Ok(bytes) if bytes.is_empty() || bytes.sides_equal() => {
                                LiveDiffRecompute::Gone
                            }
                            Ok(bytes) => LiveDiffRecompute::Image(bytes),
                            Err(err) => LiveDiffRecompute::Unavailable(err.to_string()),
                        };
                        (recompute, TextEncoding::Utf8)
                    } else {
                        match decoded_diff(&repo, &rel_for_git, staged, untracked, known) {
                            Ok((patch, encoding)) if patch.trim().is_empty() => {
                                (LiveDiffRecompute::Gone, encoding)
                            }
                            Ok((patch, encoding)) => (LiveDiffRecompute::Patch(patch), encoding),
                            Err(err) => (
                                LiveDiffRecompute::Unavailable(err.to_string()),
                                TextEncoding::Utf8,
                            ),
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
                    },
                    &recomputed,
                    encoding,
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
        encoding: TextEncoding,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(diff) = self
            .git
            .active_diff
            .as_mut()
            .filter(|diff| same_live_diff_target(diff, target))
        else {
            return;
        };
        let fingerprint = diff.content_fingerprint;
        let reason = recomputed.failure();
        let message = reason.map(|reason| {
            tr!(
                "git.git_diff.the_open_diff_is_out_of_date",
                rel_path = target.rel_path,
                reason
            )
        });
        if let Some(news) = failure_news(&mut diff.refresh_failure, message) {
            if let Some(reason) = reason {
                tracing::warn!(reason, "Could not refresh the open diff");
            }
            show_failure_news(self, news);
            cx.notify();
        }

        match live_diff_apply_decision(fingerprint, recomputed) {
            LiveDiffApply::Keep => {}
            LiveDiffApply::Close => {
                self.git.clear_active_diff();
                self.set_info(tr!(
                    "git.git_diff.no_differences_for",
                    rel_path = target.rel_path
                ));
                cx.notify();
            }
            LiveDiffApply::Replace => match recomputed {
                LiveDiffRecompute::Patch(patch) => {
                    self.replace_live_diff_patch(patch, encoding, cx);
                }
                LiveDiffRecompute::Image(bytes) => {
                    self.replace_live_image_diff(target.rel_path, bytes.clone(), cx);
                }
                LiveDiffRecompute::Unavailable(_) | LiveDiffRecompute::Gone => {}
            },
        }
    }

    fn replace_live_diff_patch(
        &mut self,
        patch: &str,
        encoding: TextEncoding,
        cx: &mut Context<'_, Self>,
    ) {
        let fingerprint = live_diff_content_fingerprint(patch);
        let hunks = GitRepo::parse_diff_hunks(patch);
        match DiffFile::parse(patch) {
            Ok(files) => {
                if let Some(diff) = &mut self.git.active_diff {
                    diff.content_fingerprint = fingerprint;
                    diff.hunks = hunks;
                    diff.encoding = encoding;
                    if let Some(state) = diff.state.clone() {
                        state.update(cx, |state, cx| state.set_files(files, cx));
                    }
                }
                cx.notify();
            }
            Err(err) => {
                self.set_error(tr!("git.git_diff.could_not_parse_diff", err));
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
            self.set_error(tr!(
                "git.git_diff.could_not_decode_image_diff_for",
                rel_path
            ));
        }
        cx.notify();
    }
    pub(crate) fn git_checkout_ours_async(
        &mut self,
        repo_root: PathBuf,
        rel_path: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let msg = tr!("git.git_diff.took_ours", rel_path);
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
        let msg = tr!("git.git_diff.took_theirs", rel_path);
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
        selection: Option<DiffLineRange>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(diff) = &self.git.active_diff else {
            return;
        };
        if diff.untracked || diff.hunks.is_empty() || diff.image.is_some() || diff.state.is_none() {
            self.set_error(String::from(tr!(
                "git.git_diff.no_hunk_available_for_this_view"
            )));
            cx.notify();
            return;
        }

        let hunk = selection.map_or_else(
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
            self.set_error(String::from(tr!(
                "git.git_diff.no_hunk_found_for_selection"
            )));
            cx.notify();
            return;
        };

        let repo_root = diff.repo_root.clone();
        let rel_path = diff.rel_path.clone();
        let encoding = diff.encoding;
        let mode = if discard {
            HunkApplyMode::Discard
        } else if unstage {
            HunkApplyMode::Unstage
        } else {
            HunkApplyMode::Stage
        };
        let verb = match mode {
            HunkApplyMode::Stage => tr!("git.git_diff.staged_hunk"),
            HunkApplyMode::Unstage => tr!("git.git_diff.unstaged_hunk"),
            HunkApplyMode::Discard => tr!("git.git_diff.discarded_hunk"),
        };
        let msg = tr!("git.git_diff.in", verb, rel_path);
        if discard {
            let paths = [rel_path.clone()];
            self.run_git_discard_operation(
                repo_root,
                msg,
                &paths,
                move |repo| apply_hunk_in(&repo, &rel_path, &hunk, mode, encoding),
                window,
                cx,
            );
        } else {
            self.run_git_mutation(
                repo_root,
                msg,
                GitMutationKind::Index,
                None,
                move |repo| apply_hunk_in(&repo, &rel_path, &hunk, mode, encoding),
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
        self.git.clear_active_diff();
        self.focus_active_editor(window, cx);
        cx.notify();
    }
    /// Opens a file from Git in the editor at its first change, or reveals & expands a
    /// directory/submodule folder in the Files Explorer sidebar.
    pub(crate) fn open_git_file_in_editor(
        &mut self,
        repo_root: &Path,
        rel_path: &str,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let full = repo_root.join(rel_path);
        #[expect(
            clippy::disallowed_methods,
            reason = "legacy UI-thread I/O: one stat per open-file action"
        )]
        if full.is_dir() {
            self.reveal_folder_in_explorer(&full, cx);
            return;
        }
        if self.git.conflict_to_show.as_ref() == Some(&full) {
            // Shown at its first conflict once the file is scanned.
            self.preview_file(full, true, None, window, cx);
        } else {
            first_change::open_at_first_change(self, full, window, cx);
        }
    }
    pub(crate) fn git_open_commit_async(
        &mut self,
        repo_root: PathBuf,
        rev: String,
        subject: String,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(repo) = self.git_repo_for_root(&repo_root) else {
            return;
        };
        let request = self.git.diff_request.begin();
        let diff_mode = self.git.diff_mode;
        let rev_for_git = rev.clone();

        cx.spawn_in(window, async move |this, cx| {
            let patch_result = cx
                .background_executor()
                .spawn(async move { repo.commit_show(&rev_for_git) })
                .await;

            let _ = this.update(cx, |ws, cx| {
                if !ws.git.diff_request.is_current(request) {
                    return;
                }
                match patch_result {
                    Ok(patch) if patch.trim().is_empty() => {
                        ws.set_info(tr!("git.git_diff.commit_has_no_file_diff", rev));
                    }
                    Ok(patch) => match DiffFile::parse(&patch) {
                        Ok(files) => {
                            let state = cx.new(|cx| DiffState::new(files, cx).with_mode(diff_mode));
                            ws.present_active_diff(ActiveDiffView {
                                repo_root,
                                rel_path: subject,
                                staged: false,
                                untracked: false,
                                commit_rev: Some(rev),
                                content_fingerprint: live_diff_content_fingerprint(&patch),
                                refresh_failure: None,
                                hunks: Vec::new(),
                                encoding: TextEncoding::Utf8,
                                state: Some(state),
                                image: None,
                            });
                        }
                        Err(err) => {
                            ws.set_error(tr!("git.git_diff.could_not_parse_commit_diff", err));
                        }
                    },
                    Err(err) => ws.set_error(tr!("git.git_diff.git_show_failed", err)),
                }
                cx.notify();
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
