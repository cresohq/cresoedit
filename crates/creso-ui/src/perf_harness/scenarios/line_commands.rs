//! Line commands in a multi-megabyte file (#134): Move Line reads and rewrites only the lines it
//! moves, so each press renders like a keystroke in a small file.

use creso_kit::TestAppContext;
use creso_kit::component::input::Position;

use super::super::fixture::{Harness, OpenFile, check};
use super::STEPS;
use crate::actions::MoveLineDown;

/// Line the moved line starts on.
const START_LINE: usize = 1_000;

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn moving_lines_in_a_large_file(cx: &mut TestAppContext) {
    let harness = Harness::boot("moving_lines_in_a_large_file", OpenFile::Large, cx);
    harness.focus_editor(cx);
    harness.update_focused_editor(cx, |state, window, cx| {
        let row = u32::try_from(START_LINE).unwrap_or(u32::MAX);
        state.set_cursor_position(Position::new(row, 0), window, cx);
    });

    let counts = harness.measure(cx, |cx, window| {
        for _ in 0..STEPS {
            cx.dispatch_action(window, MoveLineDown);
            cx.run_until_parked();
        }
    });

    let text = harness.focused_text(cx);
    let moved = text.lines().nth(START_LINE + STEPS).unwrap_or_default();
    assert!(
        moved.starts_with(&format!("pub fn item_{START_LINE}(")),
        "the line did not move down {STEPS} lines: {moved:?}"
    );
    check("moving_lines_in_a_large_file", &counts);
}
