//! Tests of the gutter right-click patch in `kit/creso-kit-base` (`input/base/state.rs`, #300).
//!
//! A right-click on the line numbers opens the menu for the row beside it, in the pane that was
//! clicked, and keeps the selection: Copy Path with Line names that row without moving the caret.

use std::cell::RefCell;
use std::rc::Rc;

use creso_kit::component::input::{Editor, EditorState, GutterColumn, InputHitArea};
use creso_kit::component::native_menu::NativeMenu;
use creso_kit::{
    AppContext as _, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement as _,
    Pixels, Point, Render, Styled as _, TestAppContext, VisualTestContext, Window, div, point, px,
};

use crate::workspace::editor_context_menu::gutter_row;

/// The pane (0 = left, 1 = right) and gutter row of every menu opened.
type Opened = Rc<RefCell<Vec<(usize, Option<usize>)>>>;

/// Two editors side by side, like a vertical split.
struct Split {
    editors: [Entity<EditorState>; 2],
    opened: Opened,
}

impl Render for Split {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        let panes = self.editors.iter().enumerate().map(|(pane, state)| {
            let read = state.clone();
            let opened = self.opened.clone();
            div()
                .w(px(300.0))
                .h(px(200.0))
                .child(Editor::new(state).context_menu(move |_, _, cx| {
                    let row = gutter_row(read.read(cx).context_menu_hit());
                    opened.borrow_mut().push((pane, row));
                    NativeMenu::new()
                }))
        });
        div().flex().flex_row().size_full().children(panes)
    }
}

/// A point on the line numbers of `editor`, beside zero-based row `row`.
fn line_number_point(editor: &EditorState, row: usize) -> Point<Pixels> {
    let Some(bounds) = editor.row_bounds(row) else {
        panic!("row {row} was not laid out");
    };
    let y = bounds.center().y;
    let on_line_numbers = |x: f32| {
        matches!(
            editor.hit_test(point(px(x), y)).map(|hit| hit.area),
            Some(InputHitArea::Gutter {
                column: Some(GutterColumn::LineNumbers),
                ..
            })
        )
    };
    let Some(x) = (0..1200_u16)
        .map(|x| f32::from(x) * 0.5)
        .find(|&x| on_line_numbers(x))
    else {
        panic!("no line numbers beside row {row}");
    };
    point(px(x), y)
}

fn right_click(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_mouse_down(position, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(position, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
}

#[creso_kit::test]
fn a_gutter_right_click_names_the_row_of_the_clicked_pane(cx: &mut TestAppContext) {
    cx.update(creso_kit::init);
    let opened: Opened = Rc::default();
    let text = "first\nsecond\nthird\nfourth\nfifth";
    let (split, cx) = cx.add_window_view(|window, cx| {
        let mut editor = |cx: &mut Context<'_, Split>| {
            cx.new(|cx| EditorState::new(window, cx).default_value(text))
        };
        Split {
            editors: [editor(cx), editor(cx)],
            opened: opened.clone(),
        }
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let [left, right] = split.read_with(cx, |split, _| split.editors.clone());
    // The right pane selects text on its last line and scrolls to it, the left one stays put.
    right.update(cx, |state, cx| state.set_selected_range(27..30, cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let left_selection = left.read_with(cx, |state, _| state.selected_range());

    let on_right = right.read_with(cx, |state, _| line_number_point(state, 3));
    right_click(cx, on_right);
    let on_left = left.read_with(cx, |state, _| line_number_point(state, 1));
    right_click(cx, on_left);

    assert!(on_right.x > on_left.x, "{on_right:?} {on_left:?}");
    assert_eq!(*opened.borrow(), vec![(1, Some(3)), (0, Some(1))]);
    assert_eq!(
        right.read_with(cx, |state, _| state.selected_range()),
        27..30
    );
    assert_eq!(
        left.read_with(cx, |state, _| state.selected_range()),
        left_selection
    );
}
