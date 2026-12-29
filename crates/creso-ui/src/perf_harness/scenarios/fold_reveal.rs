//! Search hits and jumps into folded lines open the folds around them (#730).
//!
//! These check the folds, the caret, and the scroll position in a real workspace window; they do
//! not count renders, so they have no baseline entry.

use creso_kit::TestAppContext;
use creso_kit::component::input::{FoldRange, Position, RopeExt as _};

use super::super::fixture::{Harness, OpenFile};
use crate::actions::GoBack;

/// First lines of the outer folds; each hides an inner fold that starts ten lines further down.
const OUTER: [usize; 3] = [100, 300, 500];
/// 0-based line in the inner fold of the second outer fold.
const HIDDEN: usize = 315;

/// The long file with everything folded: `100..=180` around `110..=130`, and so on.
fn folded_file(scenario: &str, cx: &TestAppContext) -> Harness {
    let harness = Harness::boot(scenario, OpenFile::Long, cx);
    fold_everything(&harness, cx);
    assert_eq!(folds(&harness, cx), [100, 110, 300, 310, 500, 510]);
    harness
}

fn fold_everything(harness: &Harness, cx: &TestAppContext) {
    harness.update_focused_editor(cx, |state, _, cx| {
        let folds = OUTER.into_iter().flat_map(|start| {
            [
                FoldRange::new(start, start + 80),
                FoldRange::new(start + 10, start + 30),
            ]
        });
        state.apply_highlighter_fold_candidates(folds.collect(), cx);
        state.fold_all(cx);
    });
}

/// First lines of the closed folds.
fn folds(harness: &Harness, cx: &TestAppContext) -> Vec<usize> {
    let mut starts = Vec::new();
    harness.update_focused_editor(cx, |state, _, _| {
        let folded = state.display_map().folded_ranges();
        starts = folded.iter().map(|fold| fold.start_line).collect();
    });
    starts
}

/// Checks that `line` is drawn and lies inside the viewport.
fn assert_shown(harness: &Harness, cx: &TestAppContext, line: usize) {
    harness.update_focused_editor(cx, |state, _, _| {
        let start = state.text().line_start_offset(line);
        let bounds = state.range_to_bounds(&(start..start + 1));
        let viewport = state.input_bounds();
        assert!(
            bounds.is_some_and(|bounds| {
                bounds.top() >= viewport.top() && bounds.bottom() <= viewport.bottom()
            }),
            "line {line} is at {bounds:?}, outside {viewport:?}"
        );
    });
}

fn caret_line(harness: &Harness, cx: &TestAppContext) -> usize {
    let mut line = 0;
    harness.update_focused_editor(cx, |state, _, _| line = state.cursor_position().line);
    usize::try_from(line).unwrap_or_default()
}

/// The text of `line` up to its end, which the fixture numbers uniquely.
fn line_text(harness: &Harness, cx: &TestAppContext, line: usize) -> String {
    let text = harness.focused_text(cx);
    text.lines().nth(line).unwrap_or_default().to_owned()
}

fn open_find(harness: &Harness, cx: &TestAppContext) {
    harness.update_workspace(cx, |workspace, window, cx| {
        if let Some(id) = workspace.active_focused_doc_id() {
            workspace.open_file_find(id, window, cx);
        }
    });
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_typed_search_opens_the_folds_around_its_hit(cx: &mut TestAppContext) {
    let harness = folded_file("fold_reveal_typing", cx);
    let hidden = line_text(&harness, cx, HIDDEN);
    open_find(&harness, cx);
    // Pasted at once: a shorter query would have its own first hit.
    cx.write_to_clipboard(creso_kit::ClipboardItem::new_string(hidden));
    cx.dispatch_action(harness.window, creso_kit::component::input::Paste);
    cx.run_until_parked();
    assert_eq!(folds(&harness, cx), [100, 110, 500, 510]);
    assert_shown(&harness, cx, HIDDEN);

    // Folded again, Enter shows the only hit once more, and so does Shift+Enter.
    for keys in ["enter", "shift-enter"] {
        harness.update_focused_editor(cx, |state, _, cx| state.fold_all(cx));
        cx.simulate_keystrokes(harness.window, keys);
        cx.run_until_parked();
        assert_eq!(folds(&harness, cx), [100, 110, 500, 510], "{keys}");
        assert_shown(&harness, cx, HIDDEN);
    }

    // Opening the bar with the last query is no search step.
    harness.update_focused_editor(cx, |state, _, cx| state.fold_all(cx));
    open_find(&harness, cx);
    assert_eq!(folds(&harness, cx).len(), 6);
}

/// Each letter has its own first hit; only the folds around the last one stay open.
#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn typing_letter_by_letter_leaves_one_hit_open(cx: &mut TestAppContext) {
    let harness = folded_file("fold_reveal_letters", cx);
    // Line 120 is hidden in the first folds, line 315 in the second ones, line 5 in none
    // but above the place where the search starts.
    harness.update_focused_editor(cx, |state, window, cx| {
        let edits = [(120, "// q"), (315, "// qx"), (5, "// qxy")].map(|(line, text)| {
            let start = state.text().line_start_offset(line);
            (start..start + text.len(), text.to_owned())
        });
        let mut edits = edits.to_vec();
        edits.sort_by_key(|(range, _)| range.start);
        state.apply_edits(&edits, window, cx);
        state.set_scroll_y_f64(
            -10.0 * f64::from(state.line_height().unwrap_or_default()),
            cx,
        );
    });
    fold_everything(&harness, cx);
    let mut scroll = 0.0;
    harness.update_focused_editor(cx, |state, _, _| scroll = state.scroll_y_f64());
    assert!(scroll < 0.0);
    open_find(&harness, cx);

    cx.simulate_input(harness.window, "q");
    cx.run_until_parked();
    assert_eq!(folds(&harness, cx), [300, 310, 500, 510]);
    assert_shown(&harness, cx, 120);
    cx.simulate_input(harness.window, "x");
    cx.run_until_parked();
    assert_eq!(folds(&harness, cx), [100, 110, 500, 510]);
    assert_shown(&harness, cx, HIDDEN);
    // Back to the first hit, from the same start.
    cx.simulate_keystrokes(harness.window, "backspace");
    cx.run_until_parked();
    assert_eq!(folds(&harness, cx), [300, 310, 500, 510]);
    // Without a hidden hit, everything is as before the search.
    cx.simulate_input(harness.window, "?");
    cx.run_until_parked();
    assert_eq!(folds(&harness, cx).len(), 6);
    harness.update_focused_editor(cx, |state, _, _| {
        assert!((state.scroll_y_f64() - scroll).abs() < 0.5);
    });

    // A step keeps its folds open, whatever is typed next.
    cx.simulate_keystrokes(harness.window, "backspace enter");
    cx.run_until_parked();
    let stepped = folds(&harness, cx);
    assert!(stepped.len() < 6);
    cx.simulate_input(harness.window, "?");
    cx.run_until_parked();
    assert_eq!(folds(&harness, cx), stepped);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_hit_on_the_first_line_of_a_fold_opens_nothing(cx: &mut TestAppContext) {
    let harness = folded_file("fold_reveal_first_line", cx);
    let first = line_text(&harness, cx, 300);
    open_find(&harness, cx);
    cx.write_to_clipboard(creso_kit::ClipboardItem::new_string(first));
    cx.dispatch_action(harness.window, creso_kit::component::input::Paste);
    cx.simulate_keystrokes(harness.window, "enter");
    cx.run_until_parked();
    assert_eq!(folds(&harness, cx).len(), 6);
    assert_shown(&harness, cx, 300);

    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.jump_to_line_in_active_editor(301, 1, window, cx);
    });
    assert_eq!(folds(&harness, cx).len(), 6);
    assert_eq!(caret_line(&harness, cx), 300);
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn jumps_open_the_folds_around_their_target(cx: &mut TestAppContext) {
    let harness = folded_file("fold_reveal_jumps", cx);
    // `:line`, `@symbol`, and the outline.
    harness.update_workspace(cx, |workspace, window, cx| {
        workspace.jump_to_line_in_active_editor(HIDDEN + 1, 1, window, cx);
    });
    assert_eq!(folds(&harness, cx), [100, 110, 500, 510]);
    assert_eq!(caret_line(&harness, cx), HIDDEN);
    assert_shown(&harness, cx, HIDDEN);

    // Between the inner fold and the end of the outer one: the inner fold stays closed. Go to
    // Definition, references, problems, and Project Search open a file this way.
    let path = harness.read_workspace(cx, |workspace, _| {
        let id = workspace.active_focused_doc_id()?;
        Some(workspace.tabs.document(id)?.path()?.to_path_buf())
    });
    harness.update_workspace(cx, |workspace, window, cx| {
        let path = path.unwrap_or_default();
        workspace.open_file_at_location_selecting(path, 551, 1, 3, window, cx);
    });
    assert_eq!(folds(&harness, cx), [100, 110, 510]);
    assert_shown(&harness, cx, 550);

    // Go Back to a place that was folded in the meantime.
    harness.update_focused_editor(cx, |state, window, cx| {
        state.fold_all(cx);
        state.set_cursor_position(Position::new(0, 0), window, cx);
    });
    cx.dispatch_action(harness.window, GoBack);
    cx.run_until_parked();
    assert_eq!(folds(&harness, cx), [100, 110, 500, 510]);
    assert_eq!(caret_line(&harness, cx), HIDDEN);
    assert_shown(&harness, cx, HIDDEN);
}
