//! Go to Definition, Find References, and Rename Symbol answered by a real extension process
//! (the SDK's TODO Lint example).
use creso_kit::component::input::{GoToDefinition, Position};

use super::extension_fixture::{Extension, Fixture, wait};
use super::extension_steps::stop_and_wait;
use super::*;
use crate::language_tools::navigation::definition::HOVER_DELAY;
use crate::language_tools::navigation::{FindReferences, RenameSymbol};

/// Line (0-based) of `let total: usize = counts.values().sum();` in the fixture's `main.rs`.
const USE_LINE: u32 = 13;
/// Column inside `counts` on that line.
const USE_COLUMN: u32 = 24;

fn caret(h: &Harness, cx: &TestAppContext) -> u32 {
    h.read_workspace(cx, |ws, cx| {
        ws.active_focused_doc_id()
            .and_then(|id| ws.editors.get(&id))
            .map_or(0, |slot| slot.state.read(cx).cursor_position().line)
    })
}

fn overlay(h: &Harness, cx: &TestAppContext) -> Option<&'static str> {
    h.read_workspace(cx, |ws, _| {
        crate::language_tools::perf::navigation_overlay(ws)
    })
}

fn place_caret(h: &Harness, cx: &TestAppContext) {
    h.update_focused_editor(cx, |state, window, cx| {
        state.set_cursor_position(Position::new(USE_LINE, USE_COLUMN), window, cx);
    });
}

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn navigating_through_an_extension(cx: &mut TestAppContext) {
    let _fixture = Fixture::install(&[Extension::Navigation]);
    let name = "navigating_through_an_extension";
    let h = Harness::boot(name, OpenFile::Main, cx);
    wait(cx, "the language tool", || {
        h.read_workspace(cx, |ws, _| {
            crate::language_tools::perf::focused_offers_navigation(ws)
        })
    });
    h.focus_editor(cx);
    place_caret(&h, cx);
    assert_eq!(caret(&h, cx), USE_LINE, "the caret did not move");
    let counts = h.measure(cx, |cx, window| {
        for round in 0..5 {
            // Go to Definition jumps to the first use of the word.
            cx.dispatch_action(window, GoToDefinition);
            // The request waits its hover delay on the test clock before it asks.
            cx.executor().advance_clock(HOVER_DELAY);
            wait(cx, "the definition", || caret(&h, cx) != USE_LINE);
            place_caret(&h, cx);

            // Find References opens a list of every use.
            cx.dispatch_action(window, FindReferences);
            wait(cx, "the references", || {
                overlay(&h, cx) == Some("references")
            });
            h.update_workspace(cx, crate::workspace::CresoWorkspace::dismiss_modal);
            assert_eq!(overlay(&h, cx), None);

            // Rename asks for a name, previews the edits, and applies them.
            cx.dispatch_action(window, RenameSymbol);
            wait(cx, "the name input", || {
                overlay(&h, cx) == Some("rename-input")
            });
            cx.simulate_input(window, &format!("c{round}"));
            cx.simulate_keystrokes(window, "enter");
            wait(cx, "the preview", || {
                overlay(&h, cx) == Some("rename-preview")
            });
            cx.simulate_keystrokes(window, "enter");
            wait(cx, "the rename", || overlay(&h, cx).is_none());
        }
    });
    let text = h.focused_text(cx);
    assert!(
        text.contains("c4") && !text.contains("counts"),
        "the rename did not apply:\n{text}"
    );
    stop_and_wait(&h, cx, &["example.todo-lint"]);
    check(name, &counts);
}
