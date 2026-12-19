//! Exercise the real editor, timer and asynchronous save with the test executor's clock.
use super::{Harness, OpenFile};
use creso_core::AutosaveTiming;
use gpui_kit::TestAppContext;
use std::time::Duration;

#[gpui_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn delayed_autosave_waits_for_the_last_edit(cx: &mut TestAppContext) {
    let harness = Harness::boot_with(
        "delayed_autosave",
        OpenFile::Main,
        |config| {
            config.autosave = true;
            config.autosave_timing = AutosaveTiming::AfterDelay;
        },
        cx,
    );
    let dirty = |cx: &TestAppContext| {
        harness.read_workspace(cx, |ws, _| {
            ws.active_focused_doc_id()
                .and_then(|id| ws.tabs.document(id))
                .map(|doc| (doc.is_dirty(), ws.show_dirty_indicator(doc)))
        })
    };
    let pause = |cx: &TestAppContext| {
        cx.executor().advance_clock(Duration::from_millis(650));
        cx.run_until_parked();
    };
    cx.simulate_input(harness.window, "a");
    cx.run_until_parked();
    pause(cx);
    cx.simulate_input(harness.window, "b");
    cx.run_until_parked();
    pause(cx);
    assert_eq!(dirty(cx), Some((true, true)));
    pause(cx);
    assert_eq!(dirty(cx), Some((false, false)));
    cx.simulate_input(harness.window, "c");
    cx.run_until_parked();
    harness.update_workspace(cx, |ws, _, cx| ws.toggle_autosave(cx));
    pause(cx);
    pause(cx);
    assert_eq!(dirty(cx), Some((true, true)));
}
