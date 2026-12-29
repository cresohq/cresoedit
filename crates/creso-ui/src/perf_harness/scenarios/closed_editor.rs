//! A closed tab gives back the memory of its editor: its text, lines, and syntax tree.

use creso_kit::TestAppContext;

use super::{Harness, OpenFile};

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_closed_tab_does_not_keep_its_editor(cx: &mut TestAppContext) {
    let harness = Harness::boot("closed_editor", OpenFile::Main, cx);
    harness.focus_editor(cx);
    cx.simulate_input(harness.window, "typed ");
    cx.run_until_parked();
    let editor = harness.read_workspace(cx, |ws, _| {
        let slot = ws
            .active_focused_doc_id()
            .and_then(|id| ws.editors.get(&id));
        slot.map(|slot| slot.state.downgrade())
    });
    assert!(
        editor
            .as_ref()
            .is_some_and(|editor| editor.upgrade().is_some())
    );

    harness.update_workspace(cx, |ws, window, cx| {
        let pane = ws.layout.focused_pane();
        if let Some(id) = ws.active_focused_doc_id() {
            ws.request_close_tab_in_pane(pane, id, window, cx);
        }
    });
    cx.run_until_parked();
    assert_eq!(
        harness.read_workspace(cx, |ws, _| ws.active_focused_doc_id()),
        None
    );
    assert!(
        editor.is_some_and(|editor| editor.upgrade().is_none()),
        "something holds the editor"
    );
}
