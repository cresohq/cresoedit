//! Layout of a settings row in a headless window.

use creso_kit::{
    Bounds, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    Styled as _, TestAppContext, Window, div, px, rems,
};

use super::{button_group, setting_field, setting_field_with_button, settings_footer_layout};
use crate::settings_modal::section::{ROW_TEXT_MIN_REMS, setting_row_layout};

const TITLE: &str = "Ollama host";
const LONG_STATUS: &str = "Ollama is not reachable at http://127.0.0.1:9. Start it (for example with `ollama serve`) or check the host in Settings → Providers.";

/// Width of the text fields in these tests.
const FIELD_REMS: f32 = 14.0;

/// What a test row has as its control.
#[derive(Clone, Copy)]
enum Control {
    Text(&'static str),
    Field,
    FieldWithButton,
    Choices,
}

/// Labels of the choices in [`Control::Choices`].
const CHOICES: [(&str, &str); 5] = [
    ("Error", "choice-error"),
    ("Warn", "choice-warn"),
    ("Info", "choice-info"),
    ("Debug", "choice-debug"),
    ("Trace", "choice-trace"),
];

impl Control {
    fn render(self) -> Div {
        let field = || {
            setting_field(FIELD_REMS, div().w_full().h(rems(2.0)))
                .debug_selector(|| String::from("field"))
        };
        match self {
            Self::Text(text) => div().child(text),
            Self::Field => field(),
            Self::FieldWithButton => setting_field_with_button(
                field(),
                div()
                    .debug_selector(|| String::from("button"))
                    .child("Apply"),
            ),
            Self::Choices => {
                CHOICES
                    .into_iter()
                    .fold(button_group(), |group, (label, selector)| {
                        group.child(
                            div()
                                .debug_selector(move || String::from(selector))
                                .px_2()
                                .child(label),
                        )
                    })
            }
        }
    }
}

/// A row of `width`.
struct Row {
    width: Pixels,
    control: Control,
}

impl Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().flex().flex_col().items_start().child(
            setting_row_layout(
                div().debug_selector(|| String::from("text")).child(TITLE),
                div()
                    .debug_selector(|| String::from("control"))
                    .child(self.control.render()),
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
    field: Option<Bounds<Pixels>>,
    button: Option<Bounds<Pixels>>,
    choices: Vec<Bounds<Pixels>>,
    /// [`ROW_TEXT_MIN_REMS`] in pixels.
    text_min: Pixels,
}

fn layout(width: f32, control: &'static str, cx: &mut TestAppContext) -> Option<Layout> {
    row_layout(width, Control::Text(control), cx)
}

fn row_layout(width: f32, control: Control, cx: &mut TestAppContext) -> Option<Layout> {
    let width = px(width);
    let (_, cx) = cx.add_window_view(|_, _| Row { width, control });
    cx.run_until_parked();
    let text_min = cx.update(|window, _| rems(ROW_TEXT_MIN_REMS).to_pixels(window.rem_size()));
    Some(Layout {
        row: cx.debug_bounds("row")?,
        text: cx.debug_bounds("text")?,
        control: cx.debug_bounds("control")?,
        field: cx.debug_bounds("field"),
        button: cx.debug_bounds("button"),
        choices: CHOICES
            .iter()
            .filter_map(|(_, selector)| cx.debug_bounds(selector))
            .collect(),
        text_min,
    })
}

#[creso_kit::test]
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

#[creso_kit::test]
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

#[creso_kit::test]
fn a_field_keeps_its_width_in_a_wide_row(cx: &mut TestAppContext) {
    for control in [Control::Field, Control::FieldWithButton] {
        let found = row_layout(600.0, control, cx);
        assert!(found.is_some_and(|found| {
            let rem = found.text_min / ROW_TEXT_MIN_REMS;
            found.field.is_some_and(|field| {
                field.size.width == rem * FIELD_REMS
                    && field.left() > found.text.right()
                    && found.button.is_none_or(|button| {
                        button.left() > field.right() && button.right() == found.row.right()
                    })
            })
        }));
    }
}

#[creso_kit::test]
fn a_field_is_never_wider_than_its_row(cx: &mut TestAppContext) {
    for width in [200.0, 120.0] {
        for control in [Control::Field, Control::FieldWithButton] {
            let found = row_layout(width, control, cx);
            assert!(
                found.is_some_and(|found| {
                    found.field.is_some_and(|field| {
                        field.size.width == found.row.size.width
                            && field.right() <= found.row.right()
                            && found.button.is_none_or(|button| {
                                button.top() >= field.bottom()
                                    && button.right() <= found.row.right()
                            })
                    })
                }),
                "at a width of {width}"
            );
        }
    }
}

#[creso_kit::test]
fn choices_stay_on_one_line_in_a_wide_row(cx: &mut TestAppContext) {
    let found = row_layout(600.0, Control::Choices, cx);
    assert!(found.is_some_and(|found| {
        found.choices.len() == CHOICES.len()
            && found.choices.iter().all(|choice| {
                choice.top() == found.control.top() && choice.left() > found.text.right()
            })
    }));
}

#[creso_kit::test]
fn choices_wrap_inside_a_narrow_row(cx: &mut TestAppContext) {
    for width in [200.0, 120.0] {
        let found = row_layout(width, Control::Choices, cx);
        assert!(
            found.is_some_and(|found| {
                let lines = found
                    .choices
                    .iter()
                    .filter(|choice| choice.left() == found.row.left())
                    .count();
                found.choices.len() == CHOICES.len()
                    && lines > 1
                    && found.choices.iter().all(|choice| {
                        choice.left() >= found.row.left() && choice.right() <= found.row.right()
                    })
            }),
            "at a width of {width}"
        );
    }
}

/// A footer of `width`.
struct Footer {
    width: Pixels,
}

impl Render for Footer {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().flex().flex_col().items_start().child(
            settings_footer_layout(
                div()
                    .debug_selector(|| String::from("open"))
                    .px_3()
                    .child("Open config.toml in editor"),
                div()
                    .debug_selector(|| String::from("done"))
                    .px_3()
                    .child("Done (Esc)"),
            )
            .debug_selector(|| String::from("footer"))
            .w(self.width),
        )
    }
}

fn footer_layout(
    width: f32,
    cx: &mut TestAppContext,
) -> Option<(Bounds<Pixels>, Bounds<Pixels>, Bounds<Pixels>)> {
    let width = px(width);
    let (_, cx) = cx.add_window_view(|_, _| Footer { width });
    cx.run_until_parked();
    Some((
        cx.debug_bounds("footer")?,
        cx.debug_bounds("open")?,
        cx.debug_bounds("done")?,
    ))
}

#[creso_kit::test]
fn done_stays_right_of_open_in_a_wide_footer(cx: &mut TestAppContext) {
    let found = footer_layout(600.0, cx);
    assert!(found.is_some_and(|(footer, open, done)| {
        open.left() == footer.left()
            && done.right() == footer.right()
            && done.center().y == open.center().y
    }));
}

#[creso_kit::test]
fn done_moves_below_open_in_a_narrow_footer(cx: &mut TestAppContext) {
    for width in [150.0, 60.0] {
        let found = footer_layout(width, cx);
        assert!(
            found.is_some_and(|(footer, open, done)| {
                let done_is_below_open = done.top() >= open.bottom();
                done_is_below_open
                    && open.right() <= footer.right()
                    && done.right() == footer.right()
                    && done.left() >= footer.left()
            }),
            "at a width of {width}"
        );
    }
}
