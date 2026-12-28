use crate::common;

use gpui_kit::component::{
    IndexPath,
    list::{List, ListDelegate, ListItem, ListState},
};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, AppContext, Context, Entity, Modifiers, TestAppContext, Window, div, point, prelude::*,
    px, size,
};

fn table_cell_id(row_ix: usize, col_ix: usize) -> gpui_kit::ElementId {
    gpui_kit::ElementId::from(("table-cell", ((row_ix as u64) << 32) | (col_ix as u64)))
}

/// Right clicks the first cell of `row`, past the row header; the cells
/// themselves are not observed.
fn right_click_row(window: &mut Window, row: usize, cx: &mut App) {
    let position = window.find(("row", row)).bounds().origin + point(px(100.), px(5.));
    right_click_at(window, position, cx);
}

fn right_click_at(window: &mut Window, position: gpui_kit::Point<gpui_kit::Pixels>, cx: &mut App) {
    use gpui_kit::InputEvent as _;
    window.dispatch_event(
        gpui_kit::MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Default::default(),
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
    window.dispatch_event(
        gpui_kit::MouseDownEvent {
            button: gpui_kit::MouseButton::Right,
            position,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input(),
        cx,
    );
    window.dispatch_event(
        gpui_kit::MouseUpEvent {
            button: gpui_kit::MouseButton::Right,
            position,
            modifiers: Default::default(),
            click_count: 1,
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}

struct Choices {
    confirmed: Vec<bool>,
}
impl ListDelegate for Choices {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        2
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        Some(ListItem::new(("choice", ix.row)).child(format!("Choice {}", ix.row)))
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }

    fn confirm(&mut self, secondary: bool, _: &mut Window, _: &mut Context<ListState<Self>>) {
        self.confirmed.push(secondary);
    }
}
struct Picker {
    list: Entity<ListState<Choices>>,
}
impl Render for Picker {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(List::new(&self.list))
    }
}
#[gpui_kit::test]
fn list_click_confirms_as_secondary_with_the_secondary_modifier(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (handle, picker) = common::open_window(cx, Some(size(px(320.), px(240.))), |window, cx| {
        cx.new(|cx| Picker {
            list: cx.new(|cx| ListState::new(Choices { confirmed: vec![] }, window, cx)),
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("choice", 0usize), cx);
        window.click_with_modifiers(("choice", 1usize), Modifiers::secondary_key(cx), cx);
        let list = picker.read(cx).list.clone();
        assert_eq!(list.read(cx).delegate().confirmed, [false, true]);
    })
    .unwrap();
}

gpui_kit::actions!(collections_test, [Refresh]);

/// Right clicks at `position` and returns the labels of the menu that opens.
fn menu_labels_at(
    handle: gpui_kit::AnyWindowHandle,
    position: impl Fn(&mut Window) -> gpui_kit::Point<gpui_kit::Pixels>,
    cx: &mut TestAppContext,
) -> Vec<String> {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let position = position(window);
        right_click_at(window, position, cx);
    })
    .unwrap();
    cx.run_until_parked();
    let labels = cx
        .update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let labels = ["Refresh", "Open row 0", "Open row 1", "Open row 2"]
                .into_iter()
                .filter(|label| {
                    window.try_find("popup-menu").is_some()
                        && window
                            .within("popup-menu")
                            .try_find_by_label(label)
                            .is_some()
                })
                .map(String::from)
                .collect();
            if window.try_find("popup-menu").is_some() {
                window.within("popup-menu").press("escape", cx);
            }
            labels
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_none());
    })
    .unwrap();
    labels
}

fn row_point(window: &mut Window) -> gpui_kit::Point<gpui_kit::Pixels> {
    window.find(("row", 1usize)).bounds().origin + point(px(100.), px(5.))
}
fn header_point(window: &mut Window) -> gpui_kit::Point<gpui_kit::Pixels> {
    window.find(("row", 0usize)).bounds().origin + point(px(100.), px(-10.))
}
fn below_rows_point(window: &mut Window) -> gpui_kit::Point<gpui_kit::Pixels> {
    window.find(("row", 2usize)).bounds().bottom_left() + point(px(100.), px(60.))
}
