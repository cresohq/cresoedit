//! Tests of the scroll layer patch in `kit/creso-kit-engine` (`fast/layers/idle_drop.rs`).
//!
//! A window kept the content and the tiles of what was scrolled until it had drawn 120 more
//! frames, and an idle window draws none. Now it drops them a few seconds after the last scroll,
//! once, and draws at most one frame for that.

use std::time::Duration;

use creso_kit::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, ListAlignment, ListState,
    ParentElement as _, Render, ScrollDelta, ScrollEvent, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, TestAppContext, TouchPhase, VisualTestContext,
    Window, div, list, point, px,
};

/// Longer than a window waits after the last scroll.
const IDLE: Duration = Duration::from_secs(4);

/// A chat-like list, and next to it a scroll container that keeps its content in tiles.
struct Page {
    list: ListState,
    handle: ScrollHandle,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .flex()
            .w(px(400.0))
            .h(px(200.0))
            .bg(creso_kit::white())
            .child(
                div().w(px(200.0)).h_full().child(
                    list(self.list.clone(), |row, _, _| {
                        div()
                            .h(px(20.0))
                            .child(format!("row {row}"))
                            .into_any_element()
                    })
                    .size_full(),
                ),
            )
            .child(
                div()
                    .id("scroller")
                    .w(px(200.0))
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.handle)
                    .children((0..100).map(|row| {
                        div()
                            .h(px(20.0))
                            .flex_shrink_0()
                            .bg(creso_kit::rgb(0x10_0000 + row))
                    })),
            )
    }
}

const LIST: f32 = 50.0;
const CONTAINER: f32 = 250.0;

struct Fixture {
    cx: VisualTestContext,
    list: ListState,
    handle: ScrollHandle,
}

impl Fixture {
    fn open(cx: &mut TestAppContext) -> Self {
        let list = ListState::new(500, ListAlignment::Top, px(0.0)).measure_all();
        let handle = ScrollHandle::new();
        let page = Page {
            list: list.clone(),
            handle: handle.clone(),
        };
        let (cx, _) = super::open(move |cx| vec![cx.new(|_| page).into()], cx);
        Self { cx, list, handle }
    }

    /// Scrolls down by 20 px a frame under `x`, as a swipe whose fingers stay down, so that no
    /// frame depends on the real time that passed since the last step.
    fn scroll(&mut self, x: f32, steps: usize) {
        for _ in 0..steps {
            self.cx.simulate_event(ScrollEvent {
                position: point(px(x), px(100.0)),
                delta: ScrollDelta::Pixels(point(px(0.0), px(-20.0))),
                touch_phase: TouchPhase::Started,
                ..ScrollEvent::default()
            });
            self.cx.run_until_parked();
        }
    }

    fn wait(&self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
    }

    /// How many layers hold content, and how many frames were drawn.
    fn state(&mut self) -> (usize, u64) {
        self.cx
            .update(|window, _| (window.held_scroll_layers(), window.drawn_frames()))
    }

    /// The row at the top of the list, and how far the container is scrolled.
    fn positions(&self) -> (usize, f32) {
        (
            self.list.logical_scroll_top().item_ix,
            self.handle.offset().y.as_f32(),
        )
    }

    /// What the window shows, without the order numbers that depend on how it was drawn.
    fn painted(&mut self) -> Vec<String> {
        let mut quads = self.cx.update(|window, _| {
            let quads = window.painted_quads();
            quads
                .iter()
                .map(|quad| format!("{:?} {:?}", quad.bounds, quad.background))
                .collect::<Vec<_>>()
        });
        quads.sort();
        quads
    }
}

#[creso_kit::test]
fn an_idle_window_drops_its_layers_once_and_sleeps(cx: &mut TestAppContext) {
    for (what, x) in [("a list", LIST), ("a scroll container", CONTAINER)] {
        let mut page = Fixture::open(cx);
        page.scroll(x, 6);
        let (held, frames) = page.state();
        assert_eq!(held, 1, "{what} scrolls with a layer");

        page.wait(IDLE);
        assert_eq!(
            page.state(),
            (0, frames + 1),
            "{what}: dropped with one frame"
        );
        for _ in 0..5 {
            page.wait(Duration::from_secs(60));
        }
        assert_eq!(page.state(), (0, frames + 1), "{what}: the window sleeps");
    }
}

#[creso_kit::test]
fn a_pause_while_scrolling_keeps_the_layers(cx: &mut TestAppContext) {
    let mut page = Fixture::open(cx);
    page.scroll(LIST, 6);
    for _ in 0..4 {
        page.wait(Duration::from_secs(2));
        page.scroll(LIST, 1);
        assert_eq!(page.state().0, 1, "2 s are a pause, however often");
    }
    // The timer that began with the first scroll counts from the last one.
    page.wait(Duration::from_millis(2900));
    assert_eq!(page.state().0, 1);
    page.wait(Duration::from_millis(200));
    assert_eq!(page.state().0, 0);
}

#[creso_kit::test]
fn scrolling_after_the_drop_works_as_before(cx: &mut TestAppContext) {
    let mut page = Fixture::open(cx);
    for round in 1..=3_u8 {
        page.scroll(LIST, 5);
        page.scroll(CONTAINER, 5);
        assert_eq!(page.state().0, 2, "round {round}: both have layers again");
        let expected = (5 * usize::from(round), -100.0 * f32::from(round));
        assert_eq!(page.positions(), expected, "round {round}");

        page.wait(IDLE);
        assert_eq!(page.state().0, 0, "round {round}: dropped again");
        assert_eq!(page.positions(), expected, "nothing moved");
        // The same content as a window drawn from scratch.
        let dropped = page.painted();
        page.cx.update(|window, _| window.refresh());
        page.cx.run_until_parked();
        assert_eq!(dropped, page.painted(), "round {round}");
    }
}

#[creso_kit::test]
fn layers_can_be_dropped_at_once(cx: &mut TestAppContext) {
    let mut page = Fixture::open(cx);
    page.scroll(LIST, 6);
    let (_, frames) = page.state();
    page.cx.update(|window, _| window.drop_scroll_layers());
    page.cx.run_until_parked();
    assert_eq!(page.state(), (0, frames + 1), "with the next frame");

    // Neither another drop nor the timer of the scroll draws again.
    page.cx.update(|window, _| window.drop_scroll_layers());
    page.wait(IDLE);
    assert_eq!(page.state(), (0, frames + 1));
}
