//! Pilot view section: the manual test list, with selectable headings and Markdown notes.

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::base::SelectableText;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{Icon, Sizable};
use creso_kit::prelude::FluentBuilder as _;
use creso_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement, Styled, Window, div,
};
use creso_pilot::{ManualTestEntry, ManualTestOp, StoreError};

use super::PilotProject;
use super::manual_test_text::ManualTestText;
use super::view::PilotView;
use crate::WindowAction;
use creso_ui_shared::selectable_markdown::MarkdownActions;
use creso_ui_shared::view_helpers::{card, muted, section_title};

impl PilotView {
    /// Opens the manual test list in the editor (created first if missing).
    pub(super) fn open_manual_tests(&self, window: &Window, cx: &Context<'_, Self>) {
        let pilot = self.pilot.read(cx);
        let store = pilot.store.clone();
        let list = pilot.manual_tests.clone();
        let path = store.manual_tests_path();
        let host = self.host.clone();
        let task = cx.background_executor().spawn(async move {
            #[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
            let exists = path.exists();
            if !exists {
                store.save_manual_tests(&list)?;
            }
            Ok::<_, StoreError>(path)
        });
        let pilot = self.pilot.downgrade();
        cx.spawn_in(window, async move |_, cx| match task.await {
            Ok(path) => {
                let _ = cx.update(|window, cx| {
                    host.dispatch(WindowAction::OpenFile(path), window, cx);
                });
            }
            Err(err) => {
                let _ = pilot.update(cx, |pilot, cx| {
                    pilot.error = Some(err.to_string());
                    pilot.changed(cx);
                });
            }
        })
        .detach();
    }

    /// The manual test list, drawn from the display text cached when the list was loaded.
    pub(super) fn render_manual_tests(
        pilot: &PilotProject,
        actions: &MarkdownActions,
        cx: &Context<'_, Self>,
    ) -> Div {
        let list = &pilot.manual_tests;
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .child(section_title(
                tr!(
                    "pilot.manual_tests.manual_tests_open",
                    count = list.open_count()
                ),
                cx,
            ))
            .child(div().flex_1())
            .child(
                Button::new("pilot-tests-open")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::FileText).xsmall())
                    .label(tr!("pilot.manual_tests.open_file"))
                    .on_click(
                        cx.listener(|view, _, window, cx| view.open_manual_tests(window, cx)),
                    ),
            );
        let section = div().flex().flex_col().gap_1().child(header);
        if list.entries.is_empty() {
            return section.child(muted(tr!("pilot.manual_tests.nothing_to_test_yet"), cx));
        }
        section.children(
            list.entries
                .iter()
                .zip(&pilot.manual_test_texts)
                .enumerate()
                .map(|(index, (entry, text))| {
                    Self::manual_test_card(index, entry, text, actions, cx)
                }),
        )
    }

    /// One entry: tested toggle, selectable heading, remove button, and (while untested) the
    /// notes as selectable Markdown with a Copy button on every code block.
    fn manual_test_card(
        index: usize,
        entry: &ManualTestEntry,
        text: &ManualTestText,
        actions: &MarkdownActions,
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
                tr!("pilot.manual_tests.mark_as_not_tested")
            } else {
                tr!("pilot.manual_tests.mark_as_tested")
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
            .tooltip(tr!("common.remove"))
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
                        .child(actions.view(("pilot-test-notes", index), notes)),
                )
            })
    }
}
