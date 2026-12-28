// Modified for creso-kit; see kit/ORIGIN.md.
use crate::common;

use creso_kit::component::{
    IndexPath, Selectable,
    list::{List, ListDelegate, ListState},
};
use creso_kit::test::{TestSupportExt, TestWindowExt};
use creso_kit::{
    AnyElement, App, AppContext, Context, Entity, Modifiers, TestAppContext, Window, div,
    prelude::*, px, size,
};

#[derive(IntoElement)]
struct Choice(AnyElement);

impl Selectable for Choice {
    fn selected(self, _: bool) -> Self {
        self
    }

    fn is_selected(&self) -> bool {
        false
    }
}

impl RenderOnce for Choice {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.0
    }
}

struct Choices {
    confirmed: Vec<bool>,
}
impl ListDelegate for Choices {
    type Item = Choice;

    fn items_count(&self, _: usize, _: &App) -> usize {
        2
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        Some(Choice(
            div()
                .id(("choice", ix.row))
                .test_support()
                .child(format!("Choice {}", ix.row))
                .into_any_element(),
        ))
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
#[creso_kit::test]
fn list_click_confirms_as_secondary_with_the_secondary_modifier(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let (handle, picker) = common::open_window(cx, Some(size(px(320.), px(240.))), |_, cx| {
        cx.new(|cx| Picker {
            list: cx.new(|cx| ListState::new(Choices { confirmed: vec![] }, cx)),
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

creso_kit::actions!(collections_test, [Refresh]);
