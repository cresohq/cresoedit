//! Scrolling up across a long answer whose Markdown is still parsing (#153).
//!
//! The host draws a list the way the timeline does (its `Timeline`, held Markdown states, rows
//! prepared ahead, wheel guard), with fixed-height rows around one chat message. The window is
//! opened and drawn without running the background executor, so the long body's parse is still
//! pending when the wheel arrives: the timing of a chat restored at startup and scrolled at once.

use std::rc::Rc;

use creso_agents::{ChatMessage, ChatMessageRole};
use gpui_kit::base::text::MAX_SYNC_FULL_REPLACE_BYTES;
use gpui_kit::component::text::TextView;
use gpui_kit::{
    AnyElement, AppContext as _, Context, IntoElement, ListOffset, ParentElement, Pixels, Render,
    ScrollDelta, ScrollEvent, Styled, TestAppContext, VisualTestContext, Window, WindowHandle,
    WindowOptions, div, list, point, px,
};

use super::markdown_rows::RowMessage;
use super::{PREPARED_ROWS_ABOVE, Timeline};

const VIEWPORT: f32 = 300.0;
/// The message header the host draws above a body.
const HEADER: f32 = 40.0;

enum Row {
    Fixed(f32),
    Message(Box<ChatMessage>),
}

struct Host {
    timeline: Timeline,
    rows: Rc<Vec<Row>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        self.timeline.sync_message_count(self.rows.len());
        let rows = self.rows.clone();
        let markdown = self.timeline.1.markdown.clone();
        div()
            .w(px(400.0))
            .h(px(VIEWPORT))
            .relative()
            .child(
                list(self.timeline.0.clone(), move |index, _, cx| {
                    let message_at = |row: usize| match rows.get(row) {
                        Some(Row::Message(msg)) => Some(RowMessage {
                            msg,
                            thinking_expanded: false,
                            editing: false,
                        }),
                        _ => None,
                    };
                    let prepared = index.saturating_sub(PREPARED_ROWS_ABOVE)..index + 1;
                    let updates = markdown.borrow().updates(prepared, message_at);
                    markdown.borrow_mut().apply(updates, cx);
                    let states = rows.get(index).and_then(|row| match row {
                        Row::Message(msg) => Some((&**msg, markdown.borrow().states(msg.id))),
                        Row::Fixed(_) => None,
                    });
                    render_row(rows.get(index), states)
                })
                .size_full(),
            )
            .child(self.timeline.1.guard.element(self.timeline.0.clone()))
    }
}

fn render_row(row: Option<&Row>, states: Option<(&ChatMessage, super::HeldStates)>) -> AnyElement {
    match (row, states) {
        (Some(Row::Fixed(height)), _) => div().h(px(*height)).into_any_element(),
        (Some(Row::Message(_)), Some((msg, states))) => {
            let body = states.first().map_or_else(
                || TextView::markdown(("message", msg.id), msg.text.clone()),
                |(_, state)| TextView::new(state),
            );
            div()
                .child(div().h(px(HEADER)))
                .child(body)
                .into_any_element()
        }
        _ => div().into_any_element(),
    }
}

fn assistant(id: u64, text: String) -> ChatMessage {
    ChatMessage {
        id,
        role: ChatMessageRole::Assistant,
        text,
        thinking: String::new(),
        tool_calls: Vec::new(),
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: false,
    }
}

/// Opens the host and draws its first frame without running background tasks.
#[expect(clippy::panic, reason = "the test fails when its window does not open")]
fn open(rows: Vec<Row>, cx: &TestAppContext) -> (WindowHandle<Host>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let rows = Rc::new(rows);
    let opened = cx.update(|cx| {
        cx.open_window(WindowOptions::default(), |_, cx| {
            cx.new(|_| Host {
                timeline: Timeline::new(),
                rows,
            })
        })
    });
    let window = match opened {
        Ok(window) => window,
        Err(err) => panic!("could not open the test window: {err}"),
    };
    let mut window_cx = VisualTestContext::from_window(window.into(), cx);
    window_cx.update(|window, cx| window.draw(cx).clear(cx));
    (window, window_cx)
}

fn scroll_top(window: WindowHandle<Host>, cx: &VisualTestContext) -> ListOffset {
    window
        .read_with(cx, |host, _| host.timeline.0.logical_scroll_top())
        .unwrap_or_default()
}

fn item_height(window: WindowHandle<Host>, index: usize, cx: &VisualTestContext) -> Pixels {
    window
        .read_with(cx, |host, _| host.timeline.0.bounds_for_item(index))
        .ok()
        .flatten()
        .map_or(px(0.0), |bounds| bounds.size.height)
}

#[gpui_kit::test]
fn scrolling_up_into_a_long_answer_that_is_still_parsing_does_not_skip_it(cx: &TestAppContext) {
    let answer = "A paragraph of a long answer, wrapped over a few lines in the narrow list.\n\n"
        .repeat(MAX_SYNC_FULL_REPLACE_BYTES / 60);
    let rows = vec![
        Row::Fixed(600.0),
        Row::Message(Box::new(assistant(1, answer))),
        Row::Fixed(100.0),
        Row::Fixed(VIEWPORT),
    ];
    let (window, mut cx) = open(rows, cx);
    // Pinned to the bottom: the last row fills the viewport, and the answer above the row
    // before it was laid out in the leading overdraw while its body was still parsing.
    assert_eq!(
        scroll_top(window, &cx),
        ListOffset {
            item_ix: 3,
            offset_in_item: px(0.0)
        }
    );

    // One wheel step up, 50 px further than the 100 px row: it ends in the answer.
    cx.simulate_event(ScrollEvent {
        position: point(px(200.0), px(VIEWPORT / 2.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(150.0))),
        ..ScrollEvent::default()
    });
    cx.run_until_parked();

    let top = scroll_top(window, &cx);
    let answer_height = item_height(window, 1, &cx);
    assert!(
        answer_height > px(1000.0),
        "the answer was measured with its parsed body: {answer_height:?}"
    );
    assert_eq!(
        top,
        ListOffset {
            item_ix: 1,
            offset_in_item: answer_height - px(50.0),
        },
        "the step landed 50 px above the end of the answer"
    );
}

#[gpui_kit::test]
fn a_short_answer_has_its_final_height_in_the_first_frame(cx: &TestAppContext) {
    let rows = vec![
        Row::Fixed(VIEWPORT),
        Row::Message(Box::new(assistant(
            1,
            String::from("Done. **All** tests pass."),
        ))),
    ];
    let (window, cx) = open(rows, cx);
    let first = item_height(window, 1, &cx);
    assert!(
        first > px(HEADER),
        "the body is drawn in the first frame: {first:?}"
    );
    cx.run_until_parked();
    assert_eq!(item_height(window, 1, &cx), first);
}
