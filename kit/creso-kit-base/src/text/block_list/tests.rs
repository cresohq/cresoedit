use crate::text::{TextView, TextViewState};
use gpui::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement as _,
    Render, ScrollDelta, ScrollEvent, Styled as _, TestAppContext, VisualTestContext, Window, div,
    point, px, rems,
};

struct Reader(Entity<TextViewState>);

impl Render for Reader {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(320.))
            .h(px(160.))
            .overflow_hidden()
            .child(crate::TextSelectionLayer)
            .child(TextView::new(&self.0).size_full().selectable(true))
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<TextViewState>, &mut VisualTestContext) {
    let text = (0..200)
        .map(|ix| format!("Paragraph {ix}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    cx.update(crate::init);
    let (root, cx) = cx.add_window_view(|_, cx| {
        Reader(cx.new(|cx| TextViewState::markdown(&text, cx).scrollable(rems(60.), rems(0.))))
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    (root.read_with(cx, |root, _| root.0.clone()), cx)
}

#[gpui::test]
fn a_wheel_drag_and_copy_span_blocks_that_left_the_viewport(cx: &mut TestAppContext) {
    let (state, cx) = open(cx);
    let left = MouseButton::Left;
    let modifiers = Modifiers::default();
    cx.simulate_mouse_down(point(px(2.), px(8.)), left, modifiers);
    let end = point(px(180.), px(110.));
    cx.simulate_mouse_move(end, left, modifiers);
    for _ in 0..8 {
        cx.simulate_event(ScrollEvent {
            position: end,
            delta: ScrollDelta::Pixels(point(px(0.), px(-100.))),
            ..Default::default()
        });
        cx.simulate_mouse_move(end, left, modifiers);
    }
    cx.simulate_mouse_up(end, left, modifiers);
    let selected = cx.update(|window, cx| crate::TextSelection::selected_text(window, cx));
    for ix in 1..=15 {
        assert!(
            selected.contains(&format!("Paragraph {ix}\n")),
            "{selected:?}"
        );
    }
    state.update(cx, |view, cx| view.select_all(cx));
    cx.run_until_parked();
    assert!(state.read_with(cx, |view, _| view.selected_text().contains("Paragraph 199")));
}

#[gpui::test]
fn reveal_then_replace_a_scrolled_document(cx: &mut TestAppContext) {
    let (state, cx) = open(cx);
    state.update(cx, |view, cx| {
        let text = view.rendered_text();
        let start = text.as_str().find("Paragraph 180").unwrap();
        view.reveal_range(start..start, cx).unwrap();
    });
    cx.run_until_parked();
    state.read_with(cx, |view, _| {
        assert!(view.bounds().top() < px(-1000.));
        assert!(view.pending_reveal.is_none());
    });
    state.update(cx, |view, cx| view.set_text("Short", cx));
    cx.run_until_parked();
    state.read_with(cx, |view, _| {
        assert_eq!(view.bounds().top(), px(0.));
        assert_eq!(view.selection_adapter.text_bounds().len(), 1);
    });
}
