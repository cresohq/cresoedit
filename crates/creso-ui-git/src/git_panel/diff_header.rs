//! Header actions of the Git diff preview and how many of them fit next to the title.
//!
//! The header shows the file title on the left and the actions on the right, with the close
//! button last. In a narrow pane the trailing actions move into an overflow menu (`…`) so the
//! close button and every action stay reachable. [`inline_action_count`] decides the split;
//! [`DiffHeaderMeasure`] keeps the header width and label widths measured during the last paint,
//! so a render can make the decision without a window.

use std::collections::HashMap;

use super::ActiveDiffView;

/// Left and right padding of the header row (`px_3`), each side.
pub const HEADER_PADDING_X_REMS: f32 = 0.75;
/// Space between the title block and the actions (`mr_2`).
pub const TITLE_GAP_REMS: f32 = 0.5;
/// Space between header buttons (`gap_1p5`).
pub const ACTION_GAP_REMS: f32 = 0.375;
/// Left and right padding inside a header button (`px_2`), each side.
pub const BUTTON_PADDING_X_REMS: f32 = 0.5;
/// Font size of the header text (`text_xs`).
pub const TEXT_REMS: f32 = 0.75;
/// Fixed width of the overflow menu button.
pub const OVERFLOW_BUTTON_REMS: f32 = 1.75;
/// Width the title keeps before actions move into the overflow menu.
pub const TITLE_MIN_REMS: f32 = 8.0;
/// Label of the close button.
pub const CLOSE_LABEL: &str = "×";

/// One header action besides the close button, in the order the header shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffHeaderAction {
    /// Switches between split and unified view; the label names the current view.
    ToggleMode { split: bool },
    /// Stages (or unstages, in a staged diff) the selected hunk.
    ApplyHunk { staged: bool },
    /// Discards the selected hunk of an unstaged diff.
    DiscardHunk,
    /// Stages or unstages the whole file.
    StageFile { staged: bool },
    /// Creates a branch at the commit shown.
    BranchFrom,
    /// Opens the file in the editor.
    OpenInEditor,
}

impl DiffHeaderAction {
    /// Every label an action can show, for measuring.
    pub fn all_labels() -> [&'static str; 10] {
        [
            tr!("git.diff_header.view_split"),
            tr!("git.diff_header.view_unified"),
            tr!("git.diff_header.stage_hunk"),
            tr!("git.diff_header.unstage_hunk"),
            tr!("git.diff_header.discard_hunk"),
            tr!("git.shared.stage"),
            tr!("git.shared.unstage"),
            tr!("git.diff_header.branch_from"),
            tr!("git.diff_header.open_in_editor"),
            CLOSE_LABEL,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ToggleMode { split: true } => tr!("git.diff_header.view_split"),
            Self::ToggleMode { split: false } => tr!("git.diff_header.view_unified"),
            Self::ApplyHunk { staged: true } => tr!("git.diff_header.unstage_hunk"),
            Self::ApplyHunk { staged: false } => tr!("git.diff_header.stage_hunk"),
            Self::DiscardHunk => tr!("git.diff_header.discard_hunk"),
            Self::StageFile { staged: true } => tr!("git.shared.unstage"),
            Self::StageFile { staged: false } => tr!("git.shared.stage"),
            Self::BranchFrom => tr!("git.diff_header.branch_from"),
            Self::OpenInEditor => tr!("git.diff_header.open_in_editor"),
        }
    }

    /// Element id of the inline button.
    pub const fn id(self) -> &'static str {
        match self {
            Self::ToggleMode { .. } => "diff-toggle-mode",
            Self::ApplyHunk { .. } => "diff-hunk-apply",
            Self::DiscardHunk => "diff-hunk-discard",
            Self::StageFile { .. } => "diff-stage-toggle",
            Self::BranchFrom => "diff-commit-branch-from",
            Self::OpenInEditor => "diff-open-in-editor",
        }
    }
}

/// Which changes the diff pane shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffScope {
    Unstaged,
    Staged,
    Untracked,
    Commit,
}

impl DiffScope {
    /// The scope of `diff`; a commit wins over the index state.
    pub const fn of(diff: &ActiveDiffView) -> Self {
        if diff.commit_rev.is_some() {
            Self::Commit
        } else if diff.staged {
            Self::Staged
        } else if diff.untracked {
            Self::Untracked
        } else {
            Self::Unstaged
        }
    }

    /// Label shown next to the title.
    pub fn label(self) -> &'static str {
        match self {
            Self::Unstaged => tr!("git.diff_header.unstaged"),
            Self::Staged => tr!("git.diff_header.staged"),
            Self::Untracked => tr!("git.diff_header.untracked"),
            Self::Commit => tr!("git.shared.commit"),
        }
    }
}

/// What the diff pane shows, which decides the actions its header offers.
#[derive(Debug, Clone, Copy)]
pub struct DiffHeaderKind {
    pub scope: DiffScope,
    /// Current view mode of a text diff (`Some(true)` = split); `None` for image diffs.
    pub split: Option<bool>,
    pub image: bool,
    pub has_hunks: bool,
}

/// The header actions for `kind`, in display order.
pub fn header_actions(kind: DiffHeaderKind) -> Vec<DiffHeaderAction> {
    let mut actions = Vec::with_capacity(6);
    if let Some(split) = kind.split {
        actions.push(DiffHeaderAction::ToggleMode { split });
    }
    let staged = kind.scope == DiffScope::Staged;
    let can_hunk = matches!(kind.scope, DiffScope::Unstaged | DiffScope::Staged)
        && !kind.image
        && kind.has_hunks;
    if can_hunk {
        actions.push(DiffHeaderAction::ApplyHunk { staged });
        if !staged {
            actions.push(DiffHeaderAction::DiscardHunk);
        }
    }
    match kind.scope {
        DiffScope::Unstaged | DiffScope::Staged | DiffScope::Untracked => {
            actions.push(DiffHeaderAction::StageFile { staged });
        }
        DiffScope::Commit => actions.push(DiffHeaderAction::BranchFrom),
    }
    actions.push(DiffHeaderAction::OpenInEditor);
    actions
}

/// How many of the actions (leading ones first) stay inline; the rest go into the overflow menu.
///
/// `available` is the space for the actions and the overflow button; every button takes its
/// width plus `gap` to the next one. When all actions fit, no overflow button is needed;
/// otherwise its width is reserved first.
pub fn inline_action_count(
    widths: &[f32],
    available: f32,
    gap: f32,
    overflow_button: f32,
) -> usize {
    let all: f32 = widths.iter().map(|width| width + gap).sum();
    if all <= available {
        return widths.len();
    }
    let mut left = available - (overflow_button + gap);
    let mut count = 0;
    for width in widths {
        left -= width + gap;
        if left < 0.0 {
            break;
        }
        count += 1;
    }
    count
}

/// Header width and label widths measured while painting the last diff header.
#[derive(Debug, Default)]
pub struct DiffHeaderMeasure {
    /// Rem size the label widths were measured at.
    rem: f32,
    /// Width of the header row; `None` until the header was painted once.
    header_width: Option<f32>,
    /// Button width (label plus padding) per label.
    button_widths: HashMap<&'static str, f32>,
}

impl DiffHeaderMeasure {
    /// Records the painted header width. Labels are measured again (with `label_width`) only when
    /// the rem size changed. Returns whether anything changed.
    pub fn update(
        &mut self,
        header_width: f32,
        rem: f32,
        mut label_width: impl FnMut(&'static str) -> f32,
    ) -> bool {
        let remeasure = (self.rem - rem).abs() > f32::EPSILON
            // Also when the labels changed with the language.
            || !self.button_widths.contains_key(DiffHeaderAction::DiscardHunk.label());
        if remeasure {
            self.rem = rem;
            let padding = 2.0 * BUTTON_PADDING_X_REMS * rem;
            self.button_widths = DiffHeaderAction::all_labels()
                .iter()
                .map(|&label| (label, (label_width(label) + padding).ceil()))
                .collect();
        }
        let resized = self
            .header_width
            .is_none_or(|width| (width - header_width).abs() > 0.5);
        if resized {
            self.header_width = Some(header_width);
        }
        remeasure || resized
    }

    /// How many of `actions` stay inline; all of them until the header was measured.
    pub fn inline_count(&self, actions: &[DiffHeaderAction]) -> usize {
        let Some(header_width) = self.header_width else {
            return actions.len();
        };
        let Some(close) = self.button_widths.get(CLOSE_LABEL) else {
            return actions.len();
        };
        let widths: Option<Vec<f32>> = actions
            .iter()
            .map(|action| self.button_widths.get(action.label()).copied())
            .collect();
        let Some(widths) = widths else {
            return actions.len();
        };
        let rem = self.rem;
        let reserved =
            (HEADER_PADDING_X_REMS + HEADER_PADDING_X_REMS + TITLE_MIN_REMS + TITLE_GAP_REMS) * rem;
        let available = header_width - reserved - close;
        inline_action_count(
            &widths,
            available,
            ACTION_GAP_REMS * rem,
            OVERFLOW_BUTTON_REMS * rem,
        )
    }
}

#[cfg(test)]
mod tests;
