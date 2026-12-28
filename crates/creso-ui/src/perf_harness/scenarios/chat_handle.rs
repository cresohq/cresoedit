//! What the chat uses in place of the workspace's `WeakEntity` and `Context` (`creso-ui-chat`):
//! an update reaches the workspace, tells its observers, and fails once the workspace is gone.

use std::cell::Cell;
use std::rc::Rc;

use creso_kit::TestAppContext;

use super::super::fixture::{Harness, OpenFile};

#[creso_kit::test]
#[ignore = "run through scripts/perf-check.sh"]
fn a_chat_handle_reaches_the_workspace_until_it_is_gone(cx: &mut TestAppContext) {
    let harness = Harness::boot("chat_handle", OpenFile::Main, cx);
    let handle = harness.read_workspace(cx, |ws, _| ws.chat_wiring.state.handle().clone());
    let notified = Rc::new(Cell::new(0));
    harness.update_workspace(cx, |_, _, cx| {
        let notified = Rc::clone(&notified);
        cx.observe_self(move |_, _| notified.set(notified.get() + 1))
            .detach();
    });
    notified.set(0);

    let shown = cx.update(|cx| {
        handle.update_in(cx, |chat, _, cx| {
            chat.show_info(String::from("from the chat"));
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(shown.is_ok(), "the workspace is open");
    assert_eq!(notified.get(), 1, "one notification for one notify");
    let notice = cx.read(|cx| handle.read(cx, |chat| chat.notice().map(str::to_owned)));
    assert_eq!(notice, Ok(Some(String::from("from the chat"))));

    let closed = cx.update(|cx| {
        harness
            .window
            .update(cx, |_, window, _| window.remove_window())
    });
    assert!(closed.is_ok(), "the window was open");
    cx.run_until_parked();
    let mut ran = false;
    let after = cx.update(|cx| handle.update_in(cx, |_, _, _| ran = true));
    assert!(after.is_err(), "a closed window still takes updates");
    assert!(!ran, "the update ran without a window");
}
