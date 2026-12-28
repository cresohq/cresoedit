//! Tests of the patches in `kit/creso-kit-engine` and `kit/creso-kit-component`.
//!
//! The vendored crates' own suites need files from their upstream repositories, so the patches
//! are tested here, through the public GPUI Kit API. This file covers the press handling (#155):
//! a press and its release draw only what shows the pressed state, and the managed tooltips of
//! buttons still stay dismissed after a press until the pointer leaves. `scroll_state` covers
//! the scroll state of a list inside a cached view, `gutter_menu` the gutter right-click of
//! `kit/creso-kit-base`, `highlighter_timeout` Tree-sitter parser recovery after a timed-out
//! synchronous parse in `kit/creso-kit-component`, `menu_scroll` whether a popup menu opens on its
//! checked item, and `native_menu_pointer` the pointer that a native menu re-reads when it
//! closes. `overscroll_return` covers how far a list stretched past its end has to be pulled
//! back before it scrolls again, `speech_levels` how high the dictation waveform draws a quiet
//! or loud microphone, and `speech_tail` the moment a dictation keeps recording after it is
//! stopped. `overdue_tasks` covers tasks that a busy macOS run loop leaves waiting while a window
//! animates. `offscreen_blocks` covers the long chat answers
//! of which only the blocks in view are laid out, and `a11y_updates` the accessibility tree
//! updates that hold only what changed. `scroll_layers` covers the memory of scrolled content that
//! an idle window gives back.
#![expect(
    clippy::panic,
    reason = "a test fails when its window or elements are missing"
)]

mod a11y_updates;
mod editor_upgrade;
mod focus_retained;
mod gutter_menu;
mod highlighter_timeout;
mod menu_scroll;
mod native_menu_pointer;
mod offscreen_blocks;
mod overdue_tasks;
mod overscroll_return;
mod scroll_layers;
mod scroll_state;
mod speech_levels;
mod speech_tail;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use creso_kit::component::WindowExt as _;
use creso_kit::component::button::Button;
use creso_kit::{
    AnyView, AnyWindowHandle, AppContext as _, Context, Entity, InteractiveElement as _,
    IntoElement, Modifiers, MouseButton, ParentElement as _, Pixels, Point, Render,
    StatefulInteractiveElement as _, Styled as _, TestAppContext, VisualTestContext, Window, div,
    point, px,
};

/// The root view: an element that listens for clicks around the child views.
struct Outer {
    children: Vec<AnyView>,
    builds: Rc<Cell<usize>>,
}

impl Render for Outer {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        self.builds.set(self.builds.get() + 1);
        div()
            .id("outer")
            .size(px(400.0))
            .on_click(|_, _, _| {})
            .children(self.children.iter().cloned())
    }
}

/// A plain element that listens for clicks and hover, with an active style or not.
struct Pressable {
    active_style: bool,
    clicks: Rc<Cell<usize>>,
    hovered: Rc<RefCell<Vec<bool>>>,
    builds: Rc<Cell<usize>>,
}

impl Render for Pressable {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        self.builds.set(self.builds.get() + 1);
        let clicks = self.clicks.clone();
        let hovered = self.hovered.clone();
        let pressable = div()
            .id("pressable")
            .w(px(50.0))
            .h(px(20.0))
            .bg(creso_kit::black())
            .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
            .on_hover(move |is_hovered, _, _| hovered.borrow_mut().push(*is_hovered));
        if self.active_style {
            div().child(pressable.active(|style| style.bg(creso_kit::white())))
        } else {
            div().child(pressable)
        }
    }
}

/// A view that reads the window state of the component layer as it renders, as views with
/// dialogs do.
struct ReadsWindowState(Rc<Cell<usize>>);

impl Render for ReadsWindowState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.0.set(self.0.get() + 1);
        let dialog = window.has_active_dialog(cx);
        div()
            .h(px(20.0))
            .child(if dialog { "dialog" } else { "none" })
    }
}

/// A button with a tooltip, removed by its click when `removes_on_click`.
struct TooltipButton {
    shown: bool,
    removes_on_click: bool,
    builds: Rc<Cell<usize>>,
}

impl Render for TooltipButton {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.builds.set(self.builds.get() + 1);
        let button = self.shown.then(|| {
            Button::new("tooltip-button")
                .w(px(80.0))
                .h(px(30.0))
                .label("Press")
                .tooltip("A tip")
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.removes_on_click {
                        this.shown = false;
                        cx.notify();
                    }
                }))
        });
        div().h(px(40.0)).children(button)
    }
}

fn open(
    children: impl FnOnce(&mut creso_kit::App) -> Vec<AnyView>,
    cx: &mut TestAppContext,
) -> (VisualTestContext, Rc<Cell<usize>>) {
    cx.update(|cx| {
        creso_kit::init(cx);
        // The tooltip tests count painted quads, not fade frames.
        cx.set_reduce_motion(true);
    });
    let builds = Rc::new(Cell::new(0));
    let builds_for_window = builds.clone();
    let window: AnyWindowHandle = cx
        .add_window(|window, cx| {
            let children = children(cx);
            let view = cx.new(|_| Outer {
                children,
                builds: builds_for_window,
            });
            creso_kit::base::Root::new(view, window, cx)
        })
        .into();
    let mut window_cx = VisualTestContext::from_window(window, cx);
    window_cx.update(|window, _| window.refresh());
    window_cx.run_until_parked();
    (window_cx, builds)
}

// The 80×30 button follows a 20px reader row. Debug selectors disappear in release builds.
fn tooltip_center() -> Point<Pixels> {
    point(px(40.0), px(35.0))
}

fn move_to(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_mouse_move(position, None, Modifiers::default());
}

fn press(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
}

fn release(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
}

struct PressableFixture {
    cx: VisualTestContext,
    outer: Rc<Cell<usize>>,
    pressable: Rc<Cell<usize>>,
    clicks: Rc<Cell<usize>>,
    hovered: Rc<RefCell<Vec<bool>>>,
    at: Point<Pixels>,
}

impl PressableFixture {
    fn open(active_style: bool, cx: &mut TestAppContext) -> Self {
        let pressable = Rc::new(Cell::new(0));
        let clicks = Rc::new(Cell::new(0));
        let hovered = Rc::new(RefCell::new(Vec::new()));
        let (mut cx, outer) = open(
            {
                let (builds, clicks, hovered) =
                    (pressable.clone(), clicks.clone(), hovered.clone());
                move |cx| {
                    let view = cx.new(|_| Pressable {
                        active_style,
                        clicks,
                        hovered,
                        builds,
                    });
                    vec![view.into()]
                }
            },
            cx,
        );
        // The 50×20 pressable is the only child at the window origin.
        let at = point(px(25.0), px(10.0));
        move_to(&mut cx, at);
        Self {
            cx,
            outer,
            pressable,
            clicks,
            hovered,
            at,
        }
    }

    fn builds(&self) -> (usize, usize) {
        (self.outer.get(), self.pressable.get())
    }
}

#[creso_kit::test]
fn a_click_without_an_active_style_builds_no_view(cx: &mut TestAppContext) {
    let mut fixture = PressableFixture::open(false, cx);
    let builds = fixture.builds();

    press(&mut fixture.cx, fixture.at);
    release(&mut fixture.cx, fixture.at);

    assert_eq!(fixture.clicks.get(), 1, "the click reached its listener");
    assert_eq!(fixture.builds(), builds, "no view was built again");
}

#[creso_kit::test]
fn a_press_with_an_active_style_builds_only_its_own_view(cx: &mut TestAppContext) {
    let mut fixture = PressableFixture::open(true, cx);
    let (outer, pressable) = fixture.builds();

    press(&mut fixture.cx, fixture.at);
    assert_eq!(
        fixture.builds(),
        (outer, pressable + 1),
        "the press shows the pressed style"
    );
    release(&mut fixture.cx, fixture.at);
    assert_eq!(
        fixture.builds(),
        (outer, pressable + 2),
        "the release takes it off"
    );
    assert_eq!(fixture.clicks.get(), 1);
}

/// A hover listener hears the pointer leave as it moves while a press is held, even over its
/// element. The release draws no frame, so it tells the listener the pointer is over it again.
#[creso_kit::test]
fn a_release_tells_a_hover_listener_the_pointer_is_over_it_again(cx: &mut TestAppContext) {
    let mut fixture = PressableFixture::open(false, cx);
    assert_eq!(*fixture.hovered.borrow(), [true]);

    press(&mut fixture.cx, fixture.at);
    let nudged = point(fixture.at.x + px(1.0), fixture.at.y);
    fixture
        .cx
        .simulate_mouse_move(nudged, Some(MouseButton::Left), Modifiers::default());
    assert_eq!(
        *fixture.hovered.borrow(),
        [true, false],
        "held by the press"
    );

    release(&mut fixture.cx, nudged);
    assert_eq!(*fixture.hovered.borrow(), [true, false, true]);
    assert_eq!(fixture.clicks.get(), 1);
}

fn open_tooltip_button(
    removes_on_click: bool,
    cx: &mut TestAppContext,
) -> (VisualTestContext, Entity<TooltipButton>, Rc<Cell<usize>>) {
    let reader = Rc::new(Cell::new(0));
    let button = Rc::new(RefCell::new(None));
    let (cx, _) = open(
        {
            let (reader, button) = (reader.clone(), button.clone());
            move |cx| {
                let view = cx.new(|_| TooltipButton {
                    shown: true,
                    removes_on_click,
                    builds: Rc::new(Cell::new(0)),
                });
                *button.borrow_mut() = Some(view.clone());
                vec![cx.new(|_| ReadsWindowState(reader)).into(), view.into()]
            }
        },
        cx,
    );
    let Some(button) = button.borrow_mut().take() else {
        panic!("the button view was not made");
    };
    (cx, button, reader)
}

/// Lets any tooltip delay run out and counts the quads of the frame drawn after it.
fn quads_after_wait(cx: &mut VisualTestContext) -> usize {
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.update(|window, _| window.painted_quads().len())
}

#[creso_kit::test]
fn a_press_on_a_button_with_a_tooltip_dismisses_it_without_drawing_other_views(
    cx: &mut TestAppContext,
) {
    let (mut cx, _, reader) = open_tooltip_button(false, cx);
    let at = tooltip_center();
    let away = point(px(390.0), px(390.0));
    let without_tooltip = quads_after_wait(&mut cx);
    move_to(&mut cx, at);
    let with_tooltip = quads_after_wait(&mut cx);
    assert!(
        with_tooltip > without_tooltip,
        "the hovered button shows its tooltip"
    );

    let reads = reader.get();
    press(&mut cx, at);
    let nudged = point(at.x + px(1.0), at.y);
    cx.simulate_mouse_move(nudged, Some(MouseButton::Left), Modifiers::default());
    release(&mut cx, nudged);
    assert_eq!(
        reader.get(),
        reads,
        "a view reading the window state was not built"
    );

    move_to(&mut cx, point(at.x + px(2.0), at.y));
    assert!(
        quads_after_wait(&mut cx) < with_tooltip,
        "the press keeps the tooltip dismissed"
    );

    move_to(&mut cx, away);
    quads_after_wait(&mut cx);
    move_to(&mut cx, at);
    assert_eq!(
        quads_after_wait(&mut cx),
        with_tooltip,
        "coming back shows it again"
    );
}

/// A button that a click removed never hears the pointer leave, so its press ends when the
/// pointer moves away, or a button shown again at the same place would lose its tooltip.
#[creso_kit::test]
fn a_press_on_a_removed_button_ends_when_the_pointer_moves_away(cx: &mut TestAppContext) {
    let (mut cx, button, _) = open_tooltip_button(true, cx);
    let at = tooltip_center();
    move_to(&mut cx, at);
    let with_tooltip = quads_after_wait(&mut cx);

    cx.simulate_click(at, Modifiers::default());
    quads_after_wait(&mut cx);
    move_to(&mut cx, point(px(390.0), px(390.0)));
    quads_after_wait(&mut cx);

    cx.update(|_, cx| {
        button.update(cx, |button, cx| {
            button.shown = true;
            cx.notify();
        });
    });
    quads_after_wait(&mut cx);
    move_to(&mut cx, at);
    assert_eq!(
        quads_after_wait(&mut cx),
        with_tooltip,
        "the button shown again has its tooltip"
    );
}

/// Moving the pointer elsewhere in the window must not rebuild a retained view that contains a
/// managed tooltip whose bounds did not change (`kit/creso-kit-component/src/tooltip.rs`).
#[creso_kit::test]
fn moving_the_pointer_does_not_rebuild_a_view_with_a_tooltip(cx: &mut TestAppContext) {
    let (mut cx, button, _) = open_tooltip_button(false, cx);
    let builds = cx.read_entity(&button, |view, _| view.builds.clone());
    // Settle one frame so `TooltipLifetime::last_bounds` is recorded.
    move_to(&mut cx, point(px(300.0), px(300.0)));
    cx.run_until_parked();
    let settled = builds.get();

    move_to(&mut cx, point(px(350.0), px(350.0)));
    cx.run_until_parked();
    assert_eq!(
        builds.get(),
        settled,
        "a static managed tooltip must not record an ambient pointer dependency"
    );
}
