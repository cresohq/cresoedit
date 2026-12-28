//! Workspace actions for the center-pane diff viewer.

use std::{cell::RefCell, rc::Rc};

use creso_kit::component::diff::DiffLineRange;
use creso_kit::{App, Context, Div, Entity, IntoElement, Window};

use super::ActiveDiffView;
use super::diff_header::{DiffHeaderAction, DiffHeaderMeasure};
use crate::window_chrome::{diff_title_drag, left_corner, right_corner};
use crate::window_frame::{HeldCorners, WindowFrame};
use crate::workspace::CresoWorkspace;
use creso_ui_git::git_panel::diff_view::{self, DiffHeaderChrome, DiffPaneAction, DiffVersion};

impl CresoWorkspace {
    pub(crate) fn render_diff_pane(
        diff: &ActiveDiffView,
        header_measure: &Rc<RefCell<DiffHeaderMeasure>>,
        corners: HeldCorners,
        frame: &Entity<WindowFrame>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let workspace = cx.weak_entity();
        let host = move |action, window: &mut Window, cx: &mut App| {
            let _ = workspace.update(cx, |ws, cx| {
                match action {
                    DiffPaneAction::Close => ws.close_diff_view(window, cx),
                    DiffPaneAction::Inline(action) => {
                        let selection = ws.diff_line_selection(cx);
                        ws.run_diff_header_action(action, selection, window, cx);
                    }
                    DiffPaneAction::Overflow {
                        action,
                        selection,
                        version,
                    } => {
                        // A live refresh can replace the hunks while the menu is open.
                        if matches!(
                            action,
                            DiffHeaderAction::ApplyHunk { .. } | DiffHeaderAction::DiscardHunk
                        ) && !ws
                            .git
                            .active_diff
                            .as_ref()
                            .is_some_and(|diff| DiffVersion::of(diff) == version)
                        {
                            ws.set_info(String::from(tr!(
                                "git.diff_view.diff_changed_select_the_hunk_again"
                            )));
                            cx.notify();
                            return;
                        }
                        ws.run_diff_header_action(action, selection, window, cx);
                    }
                }
            });
        };
        let chrome = DiffHeaderChrome {
            leading: left_corner(corners.left, frame, cx).map(IntoElement::into_any_element),
            title_drag: diff_title_drag().map(IntoElement::into_any_element),
            trailing: right_corner(corners.right, frame, cx).map(IntoElement::into_any_element),
        };
        diff_view::render_diff_pane(diff, header_measure, chrome, &host, cx)
    }

    /// Runs a header action on the diff that is open.
    fn run_diff_header_action(
        &mut self,
        action: DiffHeaderAction,
        selection: Option<DiffLineRange>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(diff) = &self.git.active_diff else {
            return;
        };
        let repo_root = diff.repo_root.clone();
        let rel_path = diff.rel_path.clone();
        let commit_rev = diff.commit_rev.clone();
        match action {
            DiffHeaderAction::ToggleMode { .. } => self.toggle_diff_mode(cx),
            DiffHeaderAction::ApplyHunk { staged } => {
                self.git_apply_selected_hunk_async(staged, false, selection, window, cx);
            }
            DiffHeaderAction::DiscardHunk => {
                self.git_apply_selected_hunk_async(false, true, selection, window, cx);
            }
            DiffHeaderAction::StageFile { staged: true } => {
                self.git_unstage_file_async(repo_root, &rel_path, window, cx);
            }
            DiffHeaderAction::StageFile { staged: false } => {
                self.git_stage_file_async(repo_root, rel_path, window, cx);
            }
            DiffHeaderAction::BranchFrom => {
                if let Some(rev) = commit_rev {
                    self.open_create_branch(repo_root, Some(rev), window, cx);
                }
            }
            DiffHeaderAction::OpenInEditor => {
                self.open_git_file_in_editor(&repo_root, &rel_path, window, cx);
            }
        }
    }

    fn diff_line_selection(&self, cx: &App) -> Option<DiffLineRange> {
        self.git
            .active_diff
            .as_ref()?
            .state
            .as_ref()?
            .read(cx)
            .selected_lines()
    }
}
