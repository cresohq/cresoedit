//! Editor integration checks for the GPUI Kit 1.0 upgrade:
//! - horizontal navigation and selection on a long unwrapped monospace line (> 2 KB)
//! - `InputEditsEvent` + `LineFeedTracker` + `Document::sync_rope` saving CRLF bytes intact.
#![expect(
    clippy::disallowed_methods,
    reason = "unit tests read and write temporary files in a temp directory"
)]

use std::cell::RefCell;
use std::rc::Rc;

use creso_core::{Document, DocumentId, LineEnding, ReadOnlyPolicy};
use creso_kit::component::input::{Editor, EditorState, InputEditsEvent, InputEvent};
use creso_kit::{
    AppContext as _, Context, Entity, Focusable as _, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, TestAppContext, Window, div, px,
};

use crate::workspace::editor_sync::LineFeedTracker;

struct EditorHost {
    editor: Entity<EditorState>,
    _subscriptions: Vec<Subscription>,
}

impl Render for EditorHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .w(px(640.0))
            .h(px(240.0))
            .child(Editor::new(&self.editor).h_full())
    }
}

#[creso_kit::test]
fn long_line_horizontal_navigation_and_selection(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let long_line = "0123456789".repeat(600);
    let expected_len = long_line.len();
    let (host, cx) = cx.add_window_view(|window, cx| {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .soft_wrap(false)
                .default_value(long_line)
        });
        EditorHost {
            editor,
            _subscriptions: Vec::new(),
        }
    });
    let editor = host.read_with(cx, |host, _| host.editor.clone());
    cx.update(|window, cx| {
        editor.read(cx).focus_handle(cx).focus(window, cx);
        window.draw(cx).clear(cx);
    });

    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    assert_eq!(
        editor.read_with(cx, |state, _| state.selected_range()),
        expected_len..expected_len,
        "End moves the caret to the end of a 6 KB unwrapped line"
    );

    for _ in 0..5 {
        cx.simulate_keystrokes("shift-left");
    }
    cx.run_until_parked();
    assert_eq!(
        editor.read_with(cx, |state, _| state.selected_range()),
        (expected_len - 5)..expected_len
    );
    assert_eq!(
        editor.read_with(cx, |state, _| state.selected_text().to_string()),
        "56789"
    );

    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    assert_eq!(
        editor.read_with(cx, |state, _| state.selected_range()),
        0..0,
        "Home returns the caret to column 0"
    );

    for _ in 0..5 {
        cx.simulate_keystrokes("shift-right");
    }
    cx.run_until_parked();
    assert_eq!(
        editor.read_with(cx, |state, _| state.selected_range()),
        0..5
    );
    assert_eq!(
        editor.read_with(cx, |state, _| state.selected_text().to_string()),
        "01234"
    );
}

#[creso_kit::test]
fn crlf_edit_and_save_preserves_crlf_on_disk(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let dir = match tempfile::tempdir() {
        Ok(dir) => dir,
        Err(err) => panic!("tempdir failed: {err}"),
    };
    let path = dir.path().join("crlf.txt");
    if let Err(err) = std::fs::write(&path, b"first\r\nsecond\r\nthird\r\n") {
        panic!("write fixture failed: {err}");
    }
    let mut doc = match Document::from_file(DocumentId::new(1), path.clone()) {
        Ok(doc) => doc,
        Err(err) => panic!("Document::from_file failed: {err}"),
    };
    assert_eq!(doc.line_ending(), LineEnding::Crlf);

    let tracker = Rc::new(RefCell::new(LineFeedTracker::default()));
    let events = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let initial_rope = doc.rope().clone();
    let (host, cx) = cx.add_window_view({
        let tracker = Rc::clone(&tracker);
        let events = Rc::clone(&events);
        move |window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).default_rope(initial_rope));
            let sub_edits = cx.subscribe(&editor, {
                let tracker = Rc::clone(&tracker);
                let events = Rc::clone(&events);
                move |_, _, event: &InputEditsEvent, _| {
                    events.borrow_mut().push("edits");
                    let mut tracker = tracker.borrow_mut();
                    for (edit, rope_after) in event.edits() {
                        tracker.record_edit(rope_after, edit.start_byte, edit.new_end_byte);
                    }
                }
            });
            let sub_change = cx.subscribe(&editor, {
                let events = Rc::clone(&events);
                move |_, _, event: &InputEvent, _| {
                    if matches!(event, InputEvent::Change) {
                        events.borrow_mut().push("change");
                    }
                }
            });
            EditorHost {
                editor,
                _subscriptions: vec![sub_edits, sub_change],
            }
        }
    });
    let editor = host.read_with(cx, |host, _| host.editor.clone());
    cx.update(|window, cx| {
        editor.read(cx).focus_handle(cx).focus(window, cx);
        window.draw(cx).clear(cx);
    });

    cx.simulate_input("!");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    assert!(
        events.borrow().windows(2).any(|w| w == ["edits", "change"]),
        "InputEditsEvent must precede InputEvent::Change: {:?}",
        events.borrow()
    );
    let known_lf_only = tracker.borrow().known_lf_only();
    assert!(
        known_lf_only,
        "typing plain text and Enter keeps the rope provably LF-only"
    );

    let rope = editor.read_with(cx, |state, _| state.text().clone());
    doc.sync_rope(rope, known_lf_only);
    let snapshot = doc.text_snapshot();
    if let Err(err) = snapshot.save_to(
        &path,
        doc.line_ending(),
        doc.encoding(),
        ReadOnlyPolicy::Overwrite,
    ) {
        panic!("save_to failed: {err}");
    }

    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) => panic!("read saved file failed: {err}"),
    };
    assert_eq!(
        bytes, b"!\r\nfirst\r\nsecond\r\nthird\r\n",
        "saved bytes must preserve CRLF on existing and newly inserted lines"
    );
}
