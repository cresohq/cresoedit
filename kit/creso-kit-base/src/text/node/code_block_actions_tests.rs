//! CresoEdit patch (#504): custom code block actions in the top-right corner
//! never cover the first line of code, at every `rem_size`, with or without
//! a language, and in normal and scrolling code blocks.

use gpui::{
    Context, Entity, InteractiveElement as _, IntoElement, Overflow, ParentElement as _, Pixels,
    Render, StyleRefinement, Styled as _, TestApp, Window, div, px, rems,
};

use crate::text::inline::test_fonts::{BODY, WideMonoTextSystem};
use crate::text::{TextView, TextViewState, TextViewStyle};
use crate::{TestSupportExt as _, h_flex};

/// A first line long enough to run under the corner of the block.
const FIRST_LINE: &str = "let first_line_that_runs_all_the_way_to_the_right_edge = 1;";

struct CodeView {
    state: Entity<TextViewState>,
    rem_size: Pixels,
    scroll: bool,
}

impl Render for CodeView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(self.rem_size);
        let mut code_block = StyleRefinement::default();
        if self.scroll {
            code_block.overflow.y = Some(Overflow::Scroll);
            code_block.size.height = Some(px(240.).into());
        }
        div().w(px(480.)).font_family(BODY).child(
            TextView::new(&self.state)
                .style(TextViewStyle::default().with_code_block(code_block))
                // The shape of CresoEdit's actions: an optional `xs` language
                // label and one `xsmall` (1.25rem) Copy button in one row.
                .code_block_actions(|code_block, _, _| {
                    h_flex().gap_1().children(code_block.lang().map(|lang| {
                        div().text_xs().line_height(rems(1.25)).child(lang)
                    }))
                        .child(
                            div()
                                .id("copy")
                                .test_support()
                                .size(rems(1.25))
                                .child(""),
                        )
                }),
        )
    }
}

#[test]
fn the_first_code_line_starts_below_the_actions() {
    let mut app = TestApp::with_text_system(std::sync::Arc::new(WideMonoTextSystem));
    app.update(crate::init);
    for fence in ["```rust", "```text", "```"] {
        let source = format!("{fence}\n{FIRST_LINE}\nsecond();\n```\n");
        for scroll in [false, true] {
            for rem_size in [11.2, 14.4, 16., 17.6, 20., 24.] {
                let state = app.new_entity(|cx| TextViewState::markdown(&source, cx));
                app.run_until_parked();
                let mut window = app.open_window(|_, _| CodeView {
                    state,
                    rem_size: px(rem_size),
                    scroll,
                });
                window.draw();
                app.run_until_parked();
                window.draw();
                let case = format!("{fence} scroll={scroll} rem={rem_size}");
                let (code_top, actions_bottom) = window.update(|_, window, _| {
                    let code = crate::test_support::texts(window)
                        .into_iter()
                        .find(|text| text.text().starts_with(FIRST_LINE))
                        .map(|text| text.bounds().top());
                    let copy = crate::test_support::find(window, &[], &"copy".into())
                        .map(|copy| copy.bounds().bottom());
                    (code, copy)
                });
                let code_top = code_top.unwrap_or_else(|| panic!("{case}: no code painted"));
                let actions_bottom =
                    actions_bottom.unwrap_or_else(|| panic!("{case}: no Copy button painted"));
                assert!(
                    code_top >= actions_bottom,
                    "{case}: first line at {code_top:?} starts above the actions' bottom {actions_bottom:?}"
                );
            }
        }
    }
}
