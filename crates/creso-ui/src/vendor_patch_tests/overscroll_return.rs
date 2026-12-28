//! Tests of the overscroll patch in `kit/creso-kit-base` (`Physics::pull` in `scroll_bounce.rs`).
//!
//! A trackpad gesture that kept pushing past the end of a bouncing list (the Git diff preview)
//! stored all of its travel, although the edge stops stretching after a few dozen pixels. The
//! list stayed at its end, and the same gesture then had to travel the whole distance back
//! before the list scrolled again.

use creso_kit::base::ScrollBounce;
use creso_kit::{
    AppContext as _, Context, IntoElement, ListAlignment, ListState, ParentElement as _, Render,
    ScrollDelta, ScrollEvent, Styled as _, TestAppContext, TouchPhase, VisualTestContext, Window,
    div, list, point, px,
};

const ROWS: usize = 200;
const ROW_HEIGHT: f32 = 20.0;

struct BouncingList {
    list: ListState,
}

impl Render for BouncingList {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().w(px(300.0)).h(px(300.0)).child(ScrollBounce::new(
            "bounce",
            &self.list,
            list(self.list.clone(), |ix, _, _| {
                div()
                    .h(px(ROW_HEIGHT))
                    .child(format!("row {ix}"))
                    .into_any_element()
            })
            .size_full(),
        ))
    }
}

fn open(cx: &mut TestAppContext) -> (VisualTestContext, ListState) {
    let list = ListState::new(ROWS, ListAlignment::Top, px(0.0)).measure_all();
    let (mut cx, _) = super::open(
        {
            let list = list.clone();
            move |cx| vec![cx.new(|_| BouncingList { list }).into()]
        },
        cx,
    );
    // The shared fixture turns motion off, which also turns the bounce off.
    cx.update(|window, cx| {
        cx.set_reduce_motion(false);
        window.refresh();
    });
    cx.run_until_parked();
    (cx, list)
}

fn wheel(cx: &mut VisualTestContext, dy: f32, phase: TouchPhase) {
    cx.simulate_event(ScrollEvent {
        position: point(px(100.0), px(100.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(dy))),
        touch_phase: phase,
        ..Default::default()
    });
    cx.run_until_parked();
}

fn offset(list: &ListState) -> f32 {
    list.scroll_px_offset_for_scrollbar().y.as_f32()
}

#[creso_kit::test]
fn a_list_pushed_far_past_its_end_scrolls_back_soon(cx: &mut TestAppContext) {
    let (mut cx, list) = open(cx);
    let end = -list.max_offset_for_scrollbar().y.as_f32();
    assert!(end < -1000.0, "the list scrolls, to {end}");

    // One gesture, the finger never lifts: down to the end, then 20 000 px further.
    wheel(&mut cx, 0.0, TouchPhase::Started);
    for _ in 0..250 {
        wheel(&mut cx, -100.0, TouchPhase::Moved);
    }
    assert_eq!(offset(&list), end, "the list stays at its end");

    // Back up in the same gesture: the stretch is undone within a few thousand pixels, not
    // the 20 000 the finger pushed past the end.
    for _ in 0..50 {
        wheel(&mut cx, 100.0, TouchPhase::Moved);
    }
    assert!(
        offset(&list) > end + 1000.0,
        "scrolled back from {end} to {}",
        offset(&list)
    );
}
