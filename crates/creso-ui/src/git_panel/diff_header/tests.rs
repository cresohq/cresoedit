use super::*;
use DiffHeaderAction::{ApplyHunk, BranchFrom, DiscardHunk, OpenInEditor, StageFile, ToggleMode};

#[test]
fn all_actions_inline_when_they_fit() {
    assert_eq!(inline_action_count(&[50.0, 40.0], 120.0, 5.0, 20.0), 2);
}

#[test]
fn all_actions_inline_at_exact_fit() {
    // 55 + 45 = 100: fits without an overflow button.
    assert_eq!(inline_action_count(&[50.0, 40.0], 100.0, 5.0, 20.0), 2);
    assert_eq!(inline_action_count(&[50.0, 41.0], 100.0, 5.0, 20.0), 1);
}

#[test]
fn trailing_actions_overflow_and_reserve_menu_button() {
    // Needs 165; the menu button takes 25, leaving 75 for 55 (first) only.
    assert_eq!(
        inline_action_count(&[50.0, 50.0, 50.0], 100.0, 5.0, 20.0),
        1
    );
    // 130 left after the menu button: two fit.
    assert_eq!(
        inline_action_count(&[50.0, 50.0, 50.0], 155.0, 5.0, 20.0),
        2
    );
}

#[test]
fn nothing_inline_when_space_is_tiny_or_negative() {
    assert_eq!(inline_action_count(&[50.0, 50.0], 30.0, 5.0, 20.0), 0);
    assert_eq!(inline_action_count(&[50.0, 50.0], -40.0, 5.0, 20.0), 0);
}

#[test]
fn no_actions_need_no_space() {
    assert_eq!(inline_action_count(&[], 0.0, 5.0, 20.0), 0);
}

#[test]
fn inline_count_never_exceeds_actions() {
    for available in [-10.0, 0.0, 50.0, 120.0, 400.0, 10_000.0] {
        let count = inline_action_count(&[30.0, 60.0, 10.0, 80.0], available, 6.0, 28.0);
        assert!(count <= 4);
    }
}

const fn text(scope: DiffScope) -> DiffHeaderKind {
    DiffHeaderKind {
        scope,
        split: Some(false),
        image: false,
        has_hunks: true,
    }
}

#[test]
fn working_tree_diff_offers_hunk_and_file_actions() {
    assert_eq!(
        header_actions(text(DiffScope::Unstaged)),
        vec![
            ToggleMode { split: false },
            ApplyHunk { staged: false },
            DiscardHunk,
            StageFile { staged: false },
            OpenInEditor,
        ]
    );
}

#[test]
fn staged_diff_has_no_discard() {
    let kind = DiffHeaderKind {
        split: Some(true),
        ..text(DiffScope::Staged)
    };
    assert_eq!(
        header_actions(kind),
        vec![
            ToggleMode { split: true },
            ApplyHunk { staged: true },
            StageFile { staged: true },
            OpenInEditor,
        ]
    );
}

#[test]
fn diff_without_hunks_has_no_hunk_actions() {
    let kind = DiffHeaderKind {
        has_hunks: false,
        ..text(DiffScope::Unstaged)
    };
    assert_eq!(
        header_actions(kind),
        vec![
            ToggleMode { split: false },
            StageFile { staged: false },
            OpenInEditor
        ]
    );
}

#[test]
fn commit_conflict_untracked_and_image_diffs() {
    assert_eq!(
        header_actions(text(DiffScope::Commit)),
        vec![ToggleMode { split: false }, BranchFrom, OpenInEditor]
    );
    assert_eq!(
        header_actions(text(DiffScope::Conflict)),
        vec![ToggleMode { split: false }, OpenInEditor]
    );
    assert_eq!(
        header_actions(text(DiffScope::Untracked)),
        vec![
            ToggleMode { split: false },
            StageFile { staged: false },
            OpenInEditor
        ]
    );
    let image = DiffHeaderKind {
        split: None,
        image: true,
        ..text(DiffScope::Unstaged)
    };
    assert_eq!(
        header_actions(image),
        vec![StageFile { staged: false }, OpenInEditor]
    );
}

#[test]
fn scope_labels() {
    assert_eq!(DiffScope::Unstaged.label(), "Unstaged");
    assert_eq!(DiffScope::Untracked.label(), "Untracked");
    assert_eq!(DiffScope::Commit.label(), "Commit");
}

#[test]
fn every_label_is_measured() {
    let actions = [
        ToggleMode { split: true },
        ToggleMode { split: false },
        ApplyHunk { staged: true },
        ApplyHunk { staged: false },
        DiscardHunk,
        StageFile { staged: true },
        StageFile { staged: false },
        BranchFrom,
        OpenInEditor,
    ];
    for action in actions {
        assert!(DiffHeaderAction::ALL_LABELS.contains(&action.label()));
    }
}

#[test]
fn measure_shows_everything_until_painted() {
    let measure = DiffHeaderMeasure::default();
    assert_eq!(measure.inline_count(&[DiscardHunk, OpenInEditor]), 2);
}

#[test]
fn measure_moves_actions_out_in_a_narrow_header() {
    let mut measure = DiffHeaderMeasure::default();
    let actions = header_actions(text(DiffScope::Unstaged));
    // Every label 7 px per character, rem 16: buttons are label + 16 px.
    let label_width = |label: &str| label.chars().map(|_| 7.0).sum::<f32>();
    assert!(measure.update(2000.0, 16.0, label_width));
    assert_eq!(measure.inline_count(&actions), actions.len());

    assert!(measure.update(300.0, 16.0, label_width));
    let narrow = measure.inline_count(&actions);
    assert!(narrow < actions.len());

    // A header too narrow for any action still leaves them all in the menu.
    assert!(measure.update(120.0, 16.0, label_width));
    assert_eq!(measure.inline_count(&actions), 0);
}

#[test]
fn measure_reports_no_change_for_same_width() {
    let mut measure = DiffHeaderMeasure::default();
    let mut calls = 0;
    measure.update(500.0, 16.0, |_| {
        calls += 1;
        10.0
    });
    assert_eq!(calls, DiffHeaderAction::ALL_LABELS.len());
    let changed = measure.update(500.2, 16.0, |_| {
        calls += 1;
        10.0
    });
    assert!(!changed);
    assert_eq!(calls, DiffHeaderAction::ALL_LABELS.len());
    assert!(measure.update(500.0, 20.0, |_| 12.0));
}
