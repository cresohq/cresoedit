//! Layout of the Settings header in a headless window.

use creso_kit::{
    Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    Styled as _, TestAppContext, Window, div, px, rems,
};

use super::{Parts, SEARCH_MIN_REMS, is_compact};

/// Padding and border of the card on both sides.
const CARD_PADDING_REMS: f32 = 2.125;

/// The header of a card that is `card_rems` wide, with stand-ins for the controls.
struct Header {
    card_rems: f32,
    lookup: bool,
}

impl Render for Header {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        let part = |name: &'static str, width: f32| {
            div()
                .debug_selector(move || name.to_owned())
                .flex_shrink_0()
                .w(rems(width))
                .h(rems(2.0))
                .into_any_element()
        };
        let search = div()
            .debug_selector(|| String::from("search"))
            .w_full()
            .h(rems(2.0));
        let parts = Parts {
            title: div()
                .debug_selector(|| String::from("title"))
                .child("Settings"),
            search: Some(search.into_any_element()),
            lookup: self.lookup.then(|| part("lookup", 6.5)),
            modified: Some(part("modified", 5.0)),
            close: part("close", 1.5),
        };
        div().flex().flex_col().items_start().child(
            parts
                .layout(is_compact(self.card_rems, self.lookup))
                .debug_selector(|| String::from("header"))
                .w(rems(self.card_rems - CARD_PADDING_REMS)),
        )
    }
}

struct Layout {
    header: Bounds<Pixels>,
    title: Bounds<Pixels>,
    search: Bounds<Pixels>,
    lookup: Option<Bounds<Pixels>>,
    modified: Bounds<Pixels>,
    close: Bounds<Pixels>,
    rem: Pixels,
}

fn layout(card_rems: f32, lookup: bool, cx: &mut TestAppContext) -> Option<Layout> {
    let (_, cx) = cx.add_window_view(|_, _| Header { card_rems, lookup });
    cx.run_until_parked();
    Some(Layout {
        header: cx.debug_bounds("header")?,
        title: cx.debug_bounds("title")?,
        search: cx.debug_bounds("search")?,
        lookup: cx.debug_bounds("lookup"),
        modified: cx.debug_bounds("modified")?,
        close: cx.debug_bounds("close")?,
        rem: cx.update(|window, _| window.rem_size()),
    })
}

#[creso_kit::test]
fn the_header_is_one_row_in_a_wide_card(cx: &mut TestAppContext) {
    for (card, lookup) in [(60.0, false), (60.0, true), (33.0, false), (40.5, true)] {
        let found = layout(card, lookup, cx);
        assert!(
            found.is_some_and(|found| {
                found.search.left() > found.title.right()
                    && found.search.right() < found.modified.left()
                    && found.search.center().y == found.close.center().y
                    && found.search.size.width >= found.rem * SEARCH_MIN_REMS
                    && found.close.right() <= found.header.right() + px(0.5)
                    && found.lookup.is_some() == lookup
            }),
            "card of {card} rem, lookup {lookup}"
        );
    }
}

#[creso_kit::test]
fn the_search_has_its_own_row_in_a_narrow_card(cx: &mut TestAppContext) {
    // 14.1 rem is a window of 480 px at 200 %.
    for (card, lookup) in [(14.1, false), (14.1, true), (32.9, false), (40.4, true)] {
        let found = layout(card, lookup, cx);
        assert!(
            found.is_some_and(|found| {
                let one_line = found.title.center().y == found.close.center().y
                    && found.modified.center().y == found.close.center().y;
                one_line
                    && found.search.top() >= found.close.bottom()
                    && found.search.left() == found.header.left()
                    && found.search.size.width >= found.rem * SEARCH_MIN_REMS
                    && (lookup || found.search.right() == found.header.right())
                    && found.close.right() <= found.header.right() + px(0.5)
                    && found.lookup.is_some() == lookup
                    && found.lookup.is_none_or(|lookup| {
                        lookup.right() <= found.header.right() + px(0.5)
                            && (lookup.left() >= found.search.right()
                                || lookup.top() >= found.search.bottom())
                    })
            }),
            "card of {card} rem, lookup {lookup}"
        );
    }
}
