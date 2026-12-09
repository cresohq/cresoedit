//! Opening a disclosure in the newest message while the timeline follows the bottom.
//!
//! The host draws fixed-height rows through the timeline's list. A row that grows stands for a
//! tool call, subagent, or thinking block being expanded.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{
    AppContext as _, Context, IntoElement, ParentElement, Pixels, Render, Styled, TestAppContext,
    VisualTestContext, Window, WindowHandle, WindowOptions, div, list, px,
};

use super::Timeline;

const VIEWPORT: f32 = 300.0;

struct Host {
    timeline: Timeline,
    heights: Rc<RefCell<Vec<f32>>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        self.timeline
            .sync_message_count(self.heights.borrow().len());
        let heights = self.heights.clone();
        div().w(px(400.0)).h(px(VIEWPORT)).child(
            list(self.timeline.0.clone(), move |index, _, _| {
                let height = heights.borrow().get(index).copied().unwrap_or_default();
                div().h(px(height)).into_any_element()
            })
            .size_full(),
        )
    }
}

#[expect(clippy::panic, reason = "the test fails when its window does not open")]
fn open(heights: Vec<f32>, cx: &TestAppContext) -> (WindowHandle<Host>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let heights = Rc::new(RefCell::new(heights));
    let opened = cx.update(|cx| {
        cx.open_window(WindowOptions::default(), |_, cx| {
            cx.new(|_| Host {
                timeline: Timeline::new(),
                heights,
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

/// Where the top of row `index` is drawn, relative to the window.
fn row_top(window: WindowHandle<Host>, index: usize, cx: &VisualTestContext) -> Option<Pixels> {
    window
        .read_with(cx, |host, _| host.timeline.0.bounds_for_item(index))
        .ok()
        .flatten()
        .map(|bounds| bounds.origin.y)
}

/// Grows row `index` to `height`, as a click on its disclosure does, and draws the next frame.
fn expand(
    window: WindowHandle<Host>,
    index: usize,
    height: f32,
    hold: bool,
    cx: &mut VisualTestContext,
) {
    let _ = window.update(cx, |host, _, cx| {
        if hold {
            host.timeline.hold_position();
        }
        if let Some(row) = host.heights.borrow_mut().get_mut(index) {
            *row = height;
        }
        host.timeline.0.remeasure_items(index..index + 1);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui_kit::test]
fn a_disclosure_opened_at_the_bottom_opens_downward(cx: &TestAppContext) {
    // Pinned to the bottom: the 100 px tool row starts 50 px into the viewport, above the reply.
    let (window, mut cx) = open(vec![600.0, 100.0, 150.0], cx);
    assert_eq!(row_top(window, 1, &cx), Some(px(50.0)));

    expand(window, 1, 400.0, true, &mut cx);

    assert_eq!(
        row_top(window, 1, &cx),
        Some(px(50.0)),
        "the opened row stays where it was clicked and grows downward"
    );
    let following = window
        .read_with(&cx, |host, _| host.timeline.0.is_following_tail())
        .unwrap_or(true);
    assert!(
        !following,
        "new content no longer scrolls the opened row away"
    );
}

#[gpui_kit::test]
fn without_holding_the_bottom_pushes_the_opened_row_up(cx: &TestAppContext) {
    // What the disclosures did before: the row's header moved up and out of view.
    let (window, mut cx) = open(vec![600.0, 100.0, 150.0], cx);
    expand(window, 1, 400.0, false, &mut cx);
    let top = row_top(window, 1, &cx).unwrap_or(px(0.0));
    assert!(top < px(0.0), "the header left the viewport: {top:?}");
}
