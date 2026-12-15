//! Tests of the focus invalidation patch in `vendor/gpui-fast` (`window.rs`,
//! `fast/dependencies.rs`, `fast/retained.rs`).
//!
//! Moving focus used to call `window.refresh()`, which bypassed every retained view in the window
//! (for example rebuilding the sidebar and agent dock on every cell edit in a custom editor).
//! Now `Window::focus` and `Window::blur` invalidate only the views whose own focus state or
//! `window.focused(cx)` read changed, while unrelated cached views stay reused.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StyleRefinement, Styled as _, Subscription, TestAppContext, Window,
    div, px,
};

fn slot(height: f32) -> StyleRefinement {
    StyleRefinement::default().w(px(300.0)).h(px(height))
}

struct FocusPane {
    focus: FocusHandle,
    builds: Rc<Cell<usize>>,
    _subs: Vec<Subscription>,
}

impl FocusPane {
    fn new(
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        builds: Rc<Cell<usize>>,
        events: &Rc<RefCell<Vec<&'static str>>>,
    ) -> Self {
        let focus = cx.focus_handle();
        let on_in = events.clone();
        let on_out = events.clone();
        let subs = vec![
            cx.on_focus(&focus, window, move |_, _, _| {
                on_in.borrow_mut().push("focus");
            }),
            cx.on_blur(&focus, window, move |_, _, _| {
                on_out.borrow_mut().push("blur");
            }),
        ];
        Self {
            focus,
            builds,
            _subs: subs,
        }
    }
}

impl Render for FocusPane {
    fn render(&mut self, window: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        self.builds.set(self.builds.get() + 1);
        let focused = self.focus.is_focused(window);
        div()
            .size_full()
            .track_focus(&self.focus)
            .child(if focused { "focused" } else { "idle" })
    }
}

struct Root {
    left: Entity<FocusPane>,
    right: Entity<FocusPane>,
    unrelated: Entity<FocusPane>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size(px(300.0))
            .child(self.left.clone().cached(slot(80.0)))
            .child(self.right.clone().cached(slot(80.0)))
            .child(self.unrelated.clone().cached(slot(80.0)))
    }
}

#[gpui_kit::test]
fn moving_focus_rebuilds_only_affected_cached_views(cx: &mut TestAppContext) {
    let left_builds = Rc::new(Cell::new(0));
    let right_builds = Rc::new(Cell::new(0));
    let unrelated_builds = Rc::new(Cell::new(0));
    let left_events = Rc::new(RefCell::new(Vec::new()));
    let right_events = Rc::new(RefCell::new(Vec::new()));
    let unrelated_events = Rc::new(RefCell::new(Vec::new()));

    let handles = Rc::new(RefCell::new(None));
    let window = cx.add_window(|window, cx| {
        let left = cx.new(|cx| FocusPane::new(window, cx, left_builds.clone(), &left_events));
        let right = cx.new(|cx| FocusPane::new(window, cx, right_builds.clone(), &right_events));
        let unrelated =
            cx.new(|cx| FocusPane::new(window, cx, unrelated_builds.clone(), &unrelated_events));
        *handles.borrow_mut() = Some((
            left.read(cx).focus.clone(),
            right.read(cx).focus.clone(),
            unrelated.read(cx).focus.clone(),
        ));
        Root {
            left,
            right,
            unrelated,
        }
    });
    let mut cx = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();

    let Some((left_focus, right_focus, unrelated_focus)) = handles.borrow_mut().take() else {
        panic!("root view was not created");
    };

    // Initial focus onto `left`.
    cx.update(|window, cx| window.focus(&left_focus, cx));
    cx.run_until_parked();

    let left_before = left_builds.get();
    let right_before = right_builds.get();
    let unrelated_before = unrelated_builds.get();

    // Move focus between `left` and `right` repeatedly.
    for _ in 0..5 {
        cx.update(|window, cx| window.focus(&right_focus, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.focus(&left_focus, cx));
        cx.run_until_parked();
    }

    assert_eq!(
        unrelated_builds.get(),
        unrelated_before,
        "unrelated cached view must not rebuild when focus moves elsewhere"
    );
    assert!(
        left_builds.get() > left_before && right_builds.get() > right_before,
        "views whose focus changed must rebuild"
    );
    assert_eq!(left_events.borrow().last().copied(), Some("focus"));
    assert_eq!(right_events.borrow().last().copied(), Some("blur"));
    assert!(unrelated_events.borrow().is_empty());

    // Blurring drops focus without rebuilding the unrelated view.
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert_eq!(unrelated_builds.get(), unrelated_before);
    assert_eq!(left_events.borrow().last().copied(), Some("blur"));
    cx.update(|window, _| {
        assert!(!left_focus.is_focused(window));
        assert!(!right_focus.is_focused(window));
        assert!(!unrelated_focus.is_focused(window));
    });
}
