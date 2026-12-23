//! Layout of a settings row in a headless window.

use gpui_kit::{
    Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    Styled as _, TestAppContext, Window, div, px, rems,
};

use super::{ROW_TEXT_MIN_REMS, setting_row_layout};

const TITLE: &str = "Ollama host";
const LONG_STATUS: &str = "Ollama is not reachable at http://127.0.0.1:9. Start it (for example with `ollama serve`) or check the host in Settings → Providers.";

/// A row of `width` whose control is a line of text.
struct Row {
    width: Pixels,
    control: &'static str,
}

impl Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().flex().flex_col().items_start().child(
            setting_row_layout(
                div().debug_selector(|| String::from("text")).child(TITLE),
                div()
                    .debug_selector(|| String::from("control"))
                    .child(self.control),
            )
            .debug_selector(|| String::from("row"))
            .w(self.width),
        )
    }
}

struct Layout {
    row: Bounds<Pixels>,
    text: Bounds<Pixels>,
    control: Bounds<Pixels>,
    /// [`ROW_TEXT_MIN_REMS`] in pixels.
    text_min: Pixels,
}

fn layout(width: f32, control: &'static str, cx: &mut TestAppContext) -> Option<Layout> {
    let width = px(width);
    let (_, cx) = cx.add_window_view(|_, _| Row { width, control });
    cx.run_until_parked();
    let text_min = cx.update(|window, _| rems(ROW_TEXT_MIN_REMS).to_pixels(window.rem_size()));
    Some(Layout {
        row: cx.debug_bounds("row")?,
        text: cx.debug_bounds("text")?,
        control: cx.debug_bounds("control")?,
        text_min,
    })
}

#[gpui_kit::test]
fn a_control_that_fits_stays_right_of_the_text(cx: &mut TestAppContext) {
    let found = layout(600.0, "Apply", cx);
    assert!(found.is_some_and(
        |Layout {
             row, text, control, ..
         }| {
            let gap = control.left() - text.right();
            gap > px(0.0)
                && text.left() == row.left()
                && control.right() == row.right()
                && text.center().y == control.center().y
        }
    ));
}

#[gpui_kit::test]
fn a_long_control_wraps_below_the_text(cx: &mut TestAppContext) {
    let one_line = layout(600.0, "Apply", cx).map(|found| found.control.size.height);
    for width in [600.0, 200.0, 120.0] {
        let found = layout(width, LONG_STATUS, cx);
        assert!(
            found.is_some_and(|found| {
                found.text.size.width >= found.text_min.min(found.row.size.width)
                    && found.control.top() >= found.text.bottom()
                    && found.control.right() <= found.row.right()
                    && Some(found.control.size.height) > one_line
            }),
            "at a width of {width}"
        );
    }
}
