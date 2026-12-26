//! Pilot view: "Archive all" with its confirmation, and the archived results.

use creso_core::ClockFormat;
use creso_pilot::{IssueResult, MAX_RESULTS, ResultKind, can_restore, waiting_on_user};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, Styled, div, px,
};
use jiff::ZonedDateTime;

use super::PilotProject;
use super::view::PilotView;
use creso_ui_shared::clock_format::{day_and_time_label, is_12_hour};
use creso_ui_shared::view_helpers::{Tone, badge, card, hint_row, muted};

/// Archived results listed at first and added per "Show older".
pub(super) const ARCHIVE_PAGE: usize = 50;

/// What an archived row shows besides the result itself.
struct ArchivedRow {
    index: usize,
    /// Finish date and time.
    finished: String,
    /// Restoring keeps it in the results list (see [`can_restore`]).
    restorable: bool,
}

/// Badge color of a result.
pub(super) const fn result_tone(kind: ResultKind) -> Tone {
    match kind {
        ResultKind::Merged | ResultKind::PrOpen => Tone::Success,
        ResultKind::Blocked => Tone::Warning,
        ResultKind::Failed => Tone::Danger,
    }
}

impl PilotView {
    /// "Archive all": asks first when a result still needs the user.
    pub(super) fn archive_all(&mut self, cx: &mut Context<'_, Self>) {
        if waiting_on_user(&self.pilot.read(cx).results).is_empty() {
            self.confirm_archive_all(cx);
        } else {
            self.confirming_archive_all = true;
            cx.notify();
        }
    }

    fn confirm_archive_all(&mut self, cx: &mut Context<'_, Self>) {
        self.confirming_archive_all = false;
        self.pilot.update(cx, |pilot, cx| {
            let all = pilot.results.clone();
            pilot.archive_results(all, cx);
        });
        cx.notify();
    }

    /// Button that archives one result row.
    pub(super) fn archive_row_button(
        index: usize,
        result: &IssueResult,
        cx: &Context<'_, Self>,
    ) -> Button {
        let item = result.clone();
        Button::new(("pilot-result-archive", index))
            .xsmall()
            .ghost()
            .icon(Icon::new(LucideIcon::Inbox).xsmall())
            .tooltip(tr!("pilot.view_archive.archive"))
            .on_click(cx.listener(move |view, _, _, cx| {
                let item = item.clone();
                view.pilot
                    .update(cx, |pilot, cx| pilot.archive_results(vec![item], cx));
            }))
    }

    /// "Archived (N)" below the results; lists the archived results, newest first, when open.
    pub(super) fn render_archive(&self, pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
        let mut section = div().flex().flex_col().gap_1();
        let Some(archive) = pilot.archive.loaded() else {
            return section;
        };
        let open = self.archive_open;
        if archive.is_empty() && !open {
            return section;
        }
        section = section.child(
            div().flex().flex_row().child(
                Button::new("pilot-archive-toggle")
                    .xsmall()
                    .ghost()
                    .icon(
                        Icon::new(if open {
                            LucideIcon::ChevronDown
                        } else {
                            LucideIcon::ChevronRight
                        })
                        .xsmall(),
                    )
                    .label(tr!("pilot.view_archive.archived", count = archive.len()))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.archive_open = !view.archive_open;
                        cx.notify();
                    })),
            ),
        );
        if !open {
            return section;
        }
        if archive.is_empty() {
            return section.child(muted(tr!("pilot.view_archive.no_archived_results"), cx));
        }
        let now = ZonedDateTime::now();
        let twelve_hour = is_12_hour(ClockFormat::System);
        let shown = self.archive_shown.min(archive.len());
        for (index, result) in archive.iter().rev().take(shown).enumerate() {
            let row = ArchivedRow {
                index,
                finished: day_and_time_label(result.finished_at, &now, twelve_hour),
                restorable: can_restore(result, &pilot.results, MAX_RESULTS),
            };
            section = section.child(Self::render_archived_row(&row, result, cx));
        }
        let older = archive.len() - shown;
        if older > 0 {
            section = section.child(
                div().flex().flex_row().child(
                    Button::new("pilot-archive-more")
                        .xsmall()
                        .ghost()
                        .label(tr!("pilot.view_archive.show_older", older))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.archive_shown += ARCHIVE_PAGE;
                            cx.notify();
                        })),
                ),
            );
        }
        section
    }

    fn render_archived_row(
        shown: &ArchivedRow,
        result: &IssueResult,
        cx: &Context<'_, Self>,
    ) -> Div {
        let index = shown.index;
        let finished = shown.finished.clone();
        let item = result.clone();
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .text_sm()
            .child(badge(
                creso_i18n::library_text(result.kind.label()),
                result_tone(result.kind),
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .child(format!("#{} {}", result.issue, result.title)),
            )
            .child(muted(result.detail.clone(), cx));
        if result.finished_at > 0 {
            row = row.child(muted(finished, cx));
        }
        row = row.child(
            Button::new(("pilot-archived-restore", index))
                .xsmall()
                .ghost()
                .icon(Icon::new(LucideIcon::Undo2).xsmall())
                .label(tr!("pilot.view_archive.restore"))
                .tooltip(if shown.restorable {
                    tr!("pilot.view_archive.move_back_to_the_results")
                } else {
                    tr!("pilot.view_archive.the_results_list_is_full_of")
                })
                .disabled(!shown.restorable)
                .on_click(cx.listener(move |view, _, _, cx| {
                    let item = item.clone();
                    view.pilot
                        .update(cx, |pilot, cx| pilot.restore_result(item, cx));
                })),
        );
        if let Some(url) = result.url.clone() {
            row = row.child(
                Button::new(("pilot-archived-link", index))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::ExternalLink).xsmall())
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            );
        }
        row
    }

    /// Asks before "Archive all" hides results that still need the user.
    pub(super) fn render_archive_confirm(&self, cx: &Context<'_, Self>) -> AnyElement {
        let waiting = waiting_on_user(&self.pilot.read(cx).results).len();
        let theme = cx.theme();
        div()
            .id("pilot-archive-confirm-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.background.opacity(0.85))
            .occlude()
            .child(
                card(cx)
                    .max_w(px(520.0))
                    .p_4()
                    .gap_2()
                    .shadow_lg()
                    .child(hint_row(
                        LucideIcon::TriangleAlert,
                        tr!("pilot.view_archive.archive_results_that_still_need_you"),
                        cx,
                    ))
                    .child(div().text_sm().child(tr!(
                        "pilot.view_archive.of_the_results_still_need_you",
                        waiting
                    )))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_1()
                            .child(
                                Button::new("pilot-archive-confirm-cancel")
                                    .small()
                                    .ghost()
                                    .label(tr!("common.cancel"))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.confirming_archive_all = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("pilot-archive-confirm-ok")
                                    .small()
                                    .primary()
                                    .label(tr!("pilot.shared.archive_all"))
                                    .on_click(
                                        cx.listener(|view, _, _, cx| view.confirm_archive_all(cx)),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
