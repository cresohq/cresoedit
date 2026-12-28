//! Tests of the `PopupMenu::scroll_to_checked` patch in `kit/creso-kit-component` (#527).
//!
//! A scrollable menu opens scrolled to its first checked item, the way a picker opens on its
//! current value. A command menu whose checked rows are setting toggles (Git → More Actions)
//! turns that off, so it opens at its first command.

use creso_kit::base::test_support::find;
use creso_kit::component::menu::{PopupMenu, PopupMenuItem};
use creso_kit::{
    Context, ElementId, Entity, IntoElement, ParentElement as _, Pixels, Render, Styled as _,
    TestAppContext, Window, div, px,
};

/// More items than a menu shows before it scrolls, with one checked near the end.
const ITEMS: usize = 40;
const CHECKED: usize = 35;

struct MenuHost {
    menu: Entity<PopupMenu>,
}

impl Render for MenuHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().flex().items_start().child(self.menu.clone())
    }
}

/// Where the first item sits in the window once a menu at the window's top has opened.
fn first_item_top(cx: &mut TestAppContext, scroll_to_checked: bool) -> Pixels {
    let (_, cx) = cx.add_window_view(|window, cx| {
        let menu = PopupMenu::build(window, cx, |menu, _, _| {
            (0..ITEMS).fold(menu.scroll_to_checked(scroll_to_checked), |menu, ix| {
                menu.item(PopupMenuItem::new(format!("Item {ix}")).checked(ix == CHECKED))
            })
        });
        MenuHost { menu }
    });
    // The menu measures its items on the first frame and scrolls on a later one.
    for _ in 0..6 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    cx.update(|window, _| {
        let Some(first) = find(window, &[], &ElementId::from(0_usize)) else {
            panic!("the first item was not drawn");
        };
        let Some(checked) = find(window, &[], &ElementId::from(CHECKED)) else {
            panic!("the checked item was not drawn");
        };
        assert!(
            checked.bounds().top() > first.bounds().top(),
            "items keep their order"
        );
        first.bounds().top()
    })
}

#[creso_kit::test]
fn a_command_menu_opens_at_its_first_item(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let commands = first_item_top(cx, false);
    assert!(
        commands >= px(0.0),
        "the first command is in view, not scrolled away ({commands:?})"
    );
}

#[creso_kit::test]
fn a_picker_still_opens_on_its_checked_item(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let picker = first_item_top(cx, true);
    assert!(
        picker < px(0.0),
        "the checked item is scrolled to the top, above it the first item is not ({picker:?})"
    );
}
