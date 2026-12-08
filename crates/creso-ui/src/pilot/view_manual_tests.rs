//! Pilot view section: the manual test list, with selectable headings and Markdown notes.

use creso_pilot::{ManualTestEntry, ManualTestOp};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::base::SelectableText;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement, Styled, WeakEntity, div,
};

use super::PilotProject;
use super::manual_test_text::ManualTestText;
use super::view::PilotView;
use crate::pull_requests::ui::{card, muted, section_title};
use crate::selectable_markdown::selectable_markdown_view;
use crate::workspace::CresoWorkspace;

impl PilotView {
    /// The manual test list, drawn from the display text cached when the list was loaded.
    pub(super) fn render_manual_tests(
        pilot: &PilotProject,
        ws: &WeakEntity<CresoWorkspace>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let list = &pilot.manual_tests;
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .child(section_title(
                format!("MANUAL TESTS ({} open)", list.open_count()),
                cx,
            ))
            .child(div().flex_1())
            .child(
                Button::new("pilot-tests-open")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::FileText).xsmall())
                    .label("Open file")
                    .on_click(
                        cx.listener(|view, _, window, cx| view.open_manual_tests(window, cx)),
                    ),
            );
        let section = div().flex().flex_col().gap_1().child(header);
        if list.entries.is_empty() {
            return section.child(muted("Nothing to test yet.", cx));
        }
        section.children(
            list.entries
                .iter()
                .zip(&pilot.manual_test_texts)
                .enumerate()
                .map(|(index, (entry, text))| Self::manual_test_card(index, entry, text, ws, cx)),
        )
    }

    /// One entry: tested toggle, selectable heading, remove button, and (while untested) the
    /// notes as selectable Markdown with a Copy button on every code block.
    fn manual_test_card(
        index: usize,
        entry: &ManualTestEntry,
        text: &ManualTestText,
        ws: &WeakEntity<CresoWorkspace>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let tested = entry.tested;
        let toggle_heading = entry.heading.clone();
        let remove_heading = entry.heading.clone();
        let toggle = Button::new(("pilot-test-toggle", index))
            .xsmall()
            .ghost()
            .icon(
                Icon::new(if tested {
                    LucideIcon::CircleCheck
                } else {
                    LucideIcon::Square
                })
                .xsmall(),
            )
            .tooltip(if tested {
                "Mark as not tested"
            } else {
                "Mark as tested"
            })
            .on_click(cx.listener(move |view, _, _, cx| {
                let op = ManualTestOp::SetTested {
                    index,
                    heading: toggle_heading.clone(),
                    tested: !tested,
                };
                view.pilot
                    .update(cx, |pilot, cx| pilot.edit_manual_tests(op, cx));
            }));
        let remove = Button::new(("pilot-test-remove", index))
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::Trash).xsmall())
            .tooltip("Remove")
            .on_click(cx.listener(move |view, _, _, cx| {
                let op = ManualTestOp::Remove {
                    index,
                    heading: remove_heading.clone(),
                };
                view.pilot
                    .update(cx, |pilot, cx| pilot.edit_manual_tests(op, cx));
            }));
        let heading = div()
            .flex_1()
            .min_w_0()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .when(tested, Styled::line_through)
            .debug_selector(move || format!("pilot-test-heading-{index}"))
            .child(SelectableText::new(
                ("pilot-test-heading", index),
                text.heading.clone(),
            ));
        card(cx)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(toggle)
                    .child(heading)
                    .child(remove),
            )
            .when_some(text.notes.clone().filter(|_| !tested), |card, notes| {
                card.child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .debug_selector(move || format!("pilot-test-notes-{index}"))
                        .child(selectable_markdown_view(
                            ("pilot-test-notes", index),
                            notes,
                            ws,
                        )),
                )
            })
    }
}
