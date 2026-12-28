//! CresoEdit patch (#502): narrow table columns keep their widest line on
//! one line at every `rem_size` and scale factor.

use gpui::{
    Context, Entity, IntoElement, ParentElement as _, Pixels, Render, Styled as _, TestApp, Window,
    div, px,
};

use super::{CELL_PAD_PX, device_ceil, table_column_max_width};
use crate::text::inline::test_fonts::{BODY, WideMonoTextSystem};
use crate::text::inline::uniform_list_tests::record_painted_lines;
use crate::text::{TextView, TextViewState};

#[test]
fn the_default_padding_follows_the_rem_size_rounded_up_to_device_pixels() {
    let style = crate::text::TextViewStyle::default();
    for (rem_size, scale_factor, expected) in [
        (16., 1., 24.),
        (16., 1.25, 24.),
        (17.6, 1., 28.),
        (17.6, 2., 27.),
        (14.4, 1., 22.),
        (20., 1.25, 30.4),
    ] {
        let padding = super::table_cell_padding_x(&style, px(rem_size), scale_factor);
        assert!(
            (padding - expected).abs() < 1e-4,
            "rem {rem_size} at {scale_factor}x: {padding} != {expected}"
        );
    }
}

#[test]
fn a_column_leaves_its_text_at_least_its_measured_width() {
    for scale_factor in [1., 1.25, 1.5, 2.] {
        for text in [0., 7.3, 23.5, 40., 48.01, 131.999] {
            for padding in [22., 24., 27., 28.] {
                let padding = device_ceil(padding, scale_factor);
                let max =
                    table_column_max_width(text + CELL_PAD_PX + 1., 1., padding, scale_factor);
                // What layout leaves the text: the column less the padding
                // as drawn (rounded to device pixels, at most `padding`).
                let content = max - padding;
                assert!(
                    content >= text + 1. / scale_factor - 1e-4,
                    "{text} at {scale_factor}x with {padding}: {content}"
                );
                let device = max * scale_factor;
                assert!(
                    (device - device.round()).abs() < 1e-3,
                    "{max} is not a whole device pixel at {scale_factor}x"
                );
            }
        }
    }
}

struct TableView {
    state: Entity<TextViewState>,
    rem_size: Pixels,
}

impl Render for TableView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(self.rem_size);
        div()
            .w(px(900.))
            .font_family(BODY)
            .child(TextView::new(&self.state))
    }
}

/// Short bold issue numbers, short numbers, and one-letter headers in a
/// table with plenty of room: none of them may wrap mid-token, at any zoom
/// (`rem_size`) and scale factor.
#[test]
fn narrow_columns_render_their_cells_on_one_line() {
    const SOURCE: &str = "\
| # | Title | n |
|---|---|---|
| **#157** | Keep tables tidy | 7 |
| **#293** | Fix wrapping | 12 |
| **#311** | Short | 311 |
";
    let mut app = TestApp::with_text_system(std::sync::Arc::new(WideMonoTextSystem));
    app.update(crate::init);
    for rem_size in [14.4, 16., 17.6, 20.] {
        for scale_factor in [1., 1.25, 2.] {
            let state = app.new_entity(|cx| TextViewState::markdown(SOURCE, cx));
            app.run_until_parked();
            let mut window = app.open_window(|_, _| TableView {
                state,
                rem_size: px(rem_size),
            });
            window.simulate_scale_factor_change(scale_factor);
            let lines = record_painted_lines(|| {
                // The scale change drew the window; draw it from scratch.
                window.update(|_, window, _| window.refresh());
                window.draw();
            });
            for cell in ["#157", "#293", "#311", "#", "n", "7", "12", "311"] {
                assert!(
                    lines.iter().any(|(text, _)| text == cell),
                    "{cell} painted at rem {rem_size}, {scale_factor}x: {lines:?}"
                );
            }
            let wrapped = lines
                .iter()
                .filter(|(_, wrapped)| *wrapped)
                .map(|(text, _)| text.as_str())
                .collect::<Vec<_>>();
            assert!(
                wrapped.is_empty(),
                "rem {rem_size}, {scale_factor}x: {wrapped:?} wrapped"
            );
        }
    }
}
