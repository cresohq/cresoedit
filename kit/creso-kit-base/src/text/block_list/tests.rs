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

/// A list of 2000 items, one block, between 300 paragraphs on each side. Too long to be parsed at once.
fn long_document() -> String {
    let paragraphs = |name: &str| -> String {
        (0..300)
            .map(|ix| format!("{name} {ix} with some more words\n\n"))
            .collect()
    };
    let items: String = (0..2000)
        .map(|ix| format!("- Item {ix} {}\n", "words that wrap ".repeat(ix % 9)))
        .collect();
    format!("{}{items}\n{}", paragraphs("Before"), paragraphs("After"))
}

/// Draws an empty view before `text` is parsed, like the app does for a long text.
fn open_at<'a>(
    text: &str,
    target: Option<&str>,
    cx: &'a mut TestAppContext,
) -> (Entity<TextViewState>, &'a mut VisualTestContext) {
    cx.update(crate::init);
    let (root, cx) = cx.add_window_view(|_, cx| {
        Reader(cx.new(|cx| TextViewState::markdown("", cx).scrollable(rems(60.), rems(0.))))
    });
    settle(cx);
    let state = root.read_with(cx, |root, _| root.0.clone());
    state.update(cx, |view, cx| {
        view.set_text(text, cx);
        assert!(view.is_parsing());
        if let Some(target) = target {
            view.scroll_to_source(text.find(target).unwrap(), cx);
        }
    });
    settle(cx);
    (state, cx)
}

fn scroll_to(state: &Entity<TextViewState>, text: &str, target: &str, cx: &mut VisualTestContext) {
    let offset = text.find(target).unwrap();
    state.update(cx, |view, cx| view.scroll_to_source(offset, cx));
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
}

/// What is copied after a drag over the viewport, without the start of the first line: a drag from
/// the marker of a list item selects nothing.
fn visible_text(cx: &mut VisualTestContext) -> String {
    let left = MouseButton::Left;
    let modifiers = Modifiers::default();
    cx.simulate_mouse_down(point(px(40.), px(1.)), left, modifiers);
    cx.simulate_mouse_move(point(px(318.), px(158.)), left, modifiers);
    cx.simulate_mouse_up(point(px(318.), px(158.)), left, modifiers);
    cx.update(|window, cx| crate::TextSelection::selected_text(window, cx))
}

#[gpui::test]
fn a_text_parsed_after_the_first_frame_opens_at_its_start(cx: &mut TestAppContext) {
    let (_, cx) = open_at(&long_document(), None, cx);
    let visible = visible_text(cx);
    assert!(visible.contains("Before 1 "), "{visible:?}");
}

#[gpui::test]
fn scrolls_to_a_source_position_before_and_after_the_parse(cx: &mut TestAppContext) {
    let text = long_document();
    let (state, cx) = open_at(&text, Some("Before 200 "), cx);
    let visible = visible_text(cx);
    assert!(visible.contains(" 200 with"), "{visible:?}");
    for (target, shown) in [
        ("- Item 1500 ", " 1500 words"),
        ("- Item 3 ", " 3 words"),
        ("After 150 ", " 150 with"),
        ("- Item 1999 ", " 1999 words"),
        ("Before 0 ", "Before 1 "),
    ] {
        scroll_to(&state, &text, target, cx);
        settle(cx);
        cx.update(|window, cx| crate::TextSelection::clear(window, cx));
        let visible = visible_text(cx);
        assert!(visible.contains(shown), "{target}: {visible:?}");
    }
}
