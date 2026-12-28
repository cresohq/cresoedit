// Modified for creso-kit; see kit/ORIGIN.md.
use gpui::{AppContext, Empty, ListOffset, TestAppContext, px, size};

use super::{
    DiffFile, DiffLinePosition, DiffLineRange, DiffMode, DiffSide, DiffState, document::fixture,
    state::DisplayRow,
};

fn document(original: &str, modified: &str) -> DiffFile {
    fixture::modified("review.txt", original, modified)
}

fn context_document() -> DiffFile {
    let original = (1..=30)
        .map(|line| format!("line {line}\n"))
        .collect::<String>();
    let modified = original.replace("line 15\n", "changed 15\n");
    document(&original, &modified)
}

#[gpui::test]
fn unified_changes_keep_deletions_before_additions_and_source_selection(cx: &mut TestAppContext) {
    let state = cx.new(|cx| {
        DiffState::new(
            [document(
                "head\nold one\nold two\ntail\n",
                "head\nnew one\nnew two\nnew three\ntail\n",
            )],
            cx,
        )
    });
    state.update(cx, |state, cx| {
        assert_eq!(state.mode(), DiffMode::Unified);
        state.set_mode(DiffMode::Split, cx);
        state.set_context_lines(None, cx);
        state.set_selected_lines(
            DiffLineRange::new("review.txt", DiffSide::Original, 2, 3),
            cx,
        );
        state.list().scroll_to(ListOffset {
            item_ix: 2,
            offset_in_item: px(0.),
        });
        state.set_mode(DiffMode::Unified, cx);
        assert_eq!(state.list().logical_scroll_top().item_ix, 4);
        let changes = state
            .rows()
            .iter()
            .filter_map(|row| match row {
                DisplayRow::Code {
                    original,
                    modified,
                    changed: true,
                    ..
                } => Some((*original, *modified)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            changes,
            [
                (Some(1), None),
                (Some(2), None),
                (None, Some(1)),
                (None, Some(2)),
                (None, Some(3))
            ]
        );
        assert_eq!(
            state.selected_lines(),
            Some(DiffLineRange::new("review.txt", DiffSide::Original, 2, 3))
        );
        assert_eq!(state.selected_text(cx), "old one\nold two\n");

        state.set_mode(DiffMode::Split, cx);
        assert_eq!(state.list().logical_scroll_top().item_ix, 2);
        let changes = state
            .rows()
            .iter()
            .filter_map(|row| match row {
                DisplayRow::Code {
                    original,
                    modified,
                    changed: true,
                    ..
                } => Some((*original, *modified)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            changes,
            [(Some(1), Some(1)), (Some(2), Some(2)), (None, Some(3))]
        );
        assert_eq!(state.selected_text(cx), "old one\nold two\n");
    });
}

#[gpui::test]
fn context_disclosures_reveal_source_ranges_without_retargeting_selection(cx: &mut TestAppContext) {
    let state = cx.new(|cx| DiffState::new([context_document()], cx));
    state.update(cx, |state, cx| {
        state.set_mode(DiffMode::Split, cx);
        state.set_context_lines(Some(1), cx);
        let folds = state
            .rows()
            .iter()
            .filter_map(|row| match row {
                DisplayRow::Fold { pairs, .. } => Some(pairs.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(folds, [0..13, 16..30]);

        state.set_selected_lines(
            DiffLineRange::new("review.txt", DiffSide::Modified, 14, 16),
            cx,
        );
        state.list().scroll_to(ListOffset {
            item_ix: 3,
            offset_in_item: px(0.),
        });
        state.expand_fold(0, folds[0].clone(), super::state::FoldExpansion::All, cx);
        assert_eq!(state.list().logical_scroll_top().item_ix, 15);
        assert!(matches!(
            state.rows().get(1),
            Some(DisplayRow::Code {
                original: Some(0),
                modified: Some(0),
                changed: false,
                ..
            })
        ));
        assert_eq!(
            state
                .rows()
                .iter()
                .filter(|row| matches!(row, DisplayRow::Fold { .. }))
                .count(),
            1
        );
        assert_eq!(state.selected_text(cx), "line 14\nchanged 15\nline 16\n");

        state.scroll_to_line(
            DiffLinePosition::new("review.txt", DiffSide::Original, 30),
            cx,
        );
        assert_eq!(state.list().logical_scroll_top().item_ix, 30);
        assert!(
            !state
                .rows()
                .iter()
                .any(|row| matches!(row, DisplayRow::Fold { .. }))
        );
        state.collapse_unchanged(cx);
        assert_eq!(state.context_lines(), Some(1));
        assert_eq!(
            state.selected_lines(),
            Some(DiffLineRange::new("review.txt", DiffSide::Modified, 14, 16))
        );
        state.expand_unchanged(cx);
        assert_eq!(state.rows().len(), 31);
        assert!(
            !state
                .rows()
                .iter()
                .any(|row| matches!(row, DisplayRow::Fold { .. }))
        );

        // Rebuilt source maps must distinguish deletion and addition rows in
        // Unified, then point both source sides back to the paired Split row.
        state.set_mode(DiffMode::Unified, cx);
        for side in [DiffSide::Original, DiffSide::Modified] {
            state.scroll_to_line(DiffLinePosition::new("review.txt", side, 15), cx);
            let row = &state.rows()[state.list().logical_scroll_top().item_ix];
            assert!(match (side, row) {
                (
                    DiffSide::Original,
                    DisplayRow::Code {
                        original: Some(14),
                        modified: None,
                        ..
                    },
                ) => true,
                (
                    DiffSide::Modified,
                    DisplayRow::Code {
                        original: None,
                        modified: Some(14),
                        ..
                    },
                ) => true,
                _ => false,
            });
        }
        state.set_mode(DiffMode::Split, cx);
        for side in [DiffSide::Original, DiffSide::Modified] {
            state.scroll_to_line(DiffLinePosition::new("review.txt", side, 15), cx);
            assert_eq!(state.list().logical_scroll_top().item_ix, 15);
        }

        // An unavailable source line must not alter the current disclosure state.
        let count = state.rows().len();
        state.scroll_to_line(
            DiffLinePosition::new("review.txt", DiffSide::Original, usize::MAX),
            cx,
        );
        assert_eq!(state.rows().len(), count);
        state.set_context_lines(Some(0), cx);
        assert_eq!(state.rows().len(), 4);
        assert_eq!(state.selected_text(cx), "line 14\nchanged 15\nline 16\n");
    });
}

#[gpui::test]
fn user_line_selection_extends_on_one_side_and_replacement_resets(cx: &mut TestAppContext) {
    // This fixture needs a Window for focus and selection cleanup, but never
    // renders Component content. Rendered pointer/key paths live in Kit tests.
    let window = cx.open_window(size(px(640.), px(480.)), |_, _| Empty);
    let state = cx.new(|cx| {
        DiffState::new(
            [document(
                "old one\r\nold two\r\nold three",
                "new one\r\nnew two\r\nnew three",
            )],
            cx,
        )
    });
    cx.update_window(window.into(), |_, window, cx| {
        state.update(cx, |state, cx| {
            state.click_line(
                DiffLinePosition::new("review.txt", DiffSide::Original, 2),
                false,
                window,
                cx,
            );
            assert!(state.selection().has_local_selection(cx));
            // Base clears local participation synchronously, before its queued
            // notification reaches DiffState. Copy must stop immediately while
            // the retained gutter anchor still supports a subsequent extension.
            state.selection().set_local_selection(false, cx);
            assert_eq!(state.selected_text(cx), "");
            state.keyboard_select(1, true, window, cx);
            assert_eq!(
                state.selected_lines(),
                Some(DiffLineRange::new("review.txt", DiffSide::Original, 2, 3))
            );
            assert_eq!(state.selected_text(cx), "old two\r\nold three");
            state.keyboard_select(-1, true, window, cx);
            assert_eq!(
                state.selected_lines(),
                Some(DiffLineRange::new("review.txt", DiffSide::Original, 2, 2))
            );
            // Unified rows follow patch order, so Shift-click crosses sides.
            state.click_line(
                DiffLinePosition::new("review.txt", DiffSide::Modified, 3),
                true,
                window,
                cx,
            );
            assert_eq!(
                state.selected_lines(),
                Some(
                    DiffLineRange::new("review.txt", DiffSide::Original, 2, 3)
                        .with_end_side(DiffSide::Modified)
                )
            );
            assert_eq!(
                state.selected_text(cx),
                "old two\r\nold three\nnew one\r\nnew two\r\nnew three"
            );
            // Split columns are separate; changing side starts a new selection.
            state.set_mode(DiffMode::Split, cx);
            state.click_line(
                DiffLinePosition::new("review.txt", DiffSide::Original, 1),
                false,
                window,
                cx,
            );
            state.click_line(
                DiffLinePosition::new("review.txt", DiffSide::Modified, 3),
                true,
                window,
                cx,
            );
            assert_eq!(
                state.selected_lines(),
                Some(DiffLineRange::new("review.txt", DiffSide::Modified, 3, 3))
            );
            state.select_all(window, cx);
            assert_eq!(state.selected_text(cx), "new one\r\nnew two\r\nnew three");
            state.set_files(
                [fixture::document(Some(("replacement", "one\ntwo\n")), None)],
                cx,
            );
            assert!(state.selected_lines().is_none());
            assert!(!state.selection().has_local_selection(cx));
            assert_eq!(state.selected_text(cx), "");
            assert_eq!(state.list().logical_scroll_top().item_ix, 0);
            assert_eq!(
                state.files()[0].original_path().unwrap().as_str(),
                "replacement"
            );
        });
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        state.update(cx, |state, cx| {
            state.keyboard_select(1, true, window, cx);
            assert_eq!(
                state.selected_lines(),
                Some(DiffLineRange::new("replacement", DiffSide::Original, 1, 1))
            );
            state.keyboard_select(-1, true, window, cx);
            assert_eq!(
                state.selected_lines(),
                Some(DiffLineRange::new("replacement", DiffSide::Original, 1, 1))
            );
        });
    })
    .unwrap();
}

#[gpui::test]
fn patch_navigation_and_selection_use_supplied_source_coordinates(cx: &mut TestAppContext) {
    let document = DiffFile::parse(
        "--- a/review.txt\n+++ b/review.txt\n@@ -100,2 +100,2 @@ first\n context 100\n-old 101\n+new 101\n@@ -200,2 +200,2 @@ second\n context 200\n-old 201\n+new 201\n",
    )
    .unwrap()
    .remove(0);
    let state = cx.new(|cx| DiffState::new([document], cx));
    let window = cx.open_window(size(px(640.), px(480.)), |_, _| Empty);
    cx.update_window(window.into(), |_, window, cx| {
        state.update(cx, |state, cx| {
            assert_eq!(
                state
                    .rows()
                    .iter()
                    .filter(|row| matches!(row, DisplayRow::Hunk { .. }))
                    .count(),
                2
            );
            assert!(
                !state
                    .rows()
                    .iter()
                    .any(|row| matches!(row, DisplayRow::Fold { .. }))
            );
            state.keyboard_select(1, false, window, cx);
            assert_eq!(state.selected_lines().unwrap().start(), 100);
            state.keyboard_select(1, true, window, cx);
            state.keyboard_select(1, true, window, cx);
            assert_eq!(
                state.selected_lines(),
                Some(DiffLineRange::new(
                    "review.txt",
                    DiffSide::Modified,
                    100,
                    200
                ))
            );
            assert_eq!(
                state.selected_text(cx),
                "context 100\nnew 101\ncontext 200\n"
            );
            let top = state.list().logical_scroll_top();
            state.scroll_to_line(
                DiffLinePosition::new("review.txt", DiffSide::Modified, 150),
                cx,
            );
            assert_eq!(state.list().logical_scroll_top().item_ix, top.item_ix);
            assert_eq!(
                state.list().logical_scroll_top().offset_in_item,
                top.offset_in_item
            );
        });
    })
    .unwrap();
}
