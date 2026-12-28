//! Pilot view section "LEFT BEHIND": issues CresoEdit was working on when it ended.

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use creso_kit::{Context, Div, ParentElement, Styled, div};
use creso_pilot::ActiveRun;
use creso_ui_shared::clock_format::format_unix_time;
use creso_ui_shared::view_helpers::{muted, section_title};

use super::PilotProject;
use super::view::PilotView;

impl PilotView {
    /// `None` when nothing was left behind.
    pub(super) fn render_left_behind(pilot: &PilotProject, cx: &Context<'_, Self>) -> Option<Div> {
        let left = &pilot.left_behind;
        if left.issues.is_empty() {
            return None;
        }
        let rows = left
            .issues
            .iter()
            .map(|run| Self::render_left_behind_row(run, left.returning.contains(&run.issue), cx));
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(section_title(tr!("pilot.view_left_behind.left_behind"), cx))
                .child(muted(
                    tr!("pilot.view_left_behind.cresoedit_ended_while_it_worked_on"),
                    cx,
                ))
                .children(rows),
        )
    }

    fn render_left_behind_row(run: &ActiveRun, returning: bool, cx: &Context<'_, Self>) -> Div {
        let issue = run.issue;
        let url = run.url.clone();
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .truncate()
                    .child(format!("#{issue} {}", run.title)),
            )
            .child(muted(
                tr!(
                    "pilot.view_left_behind.started",
                    unix_time = format_unix_time(run.started_at)
                ),
                cx,
            ))
            .child(
                Button::new(("pilot-left-behind-link", issue))
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::ExternalLink).xsmall())
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            )
            .child(
                Button::new(("pilot-left-behind-return", issue))
                    .xsmall()
                    .icon(Icon::new(LucideIcon::RefreshCw).xsmall())
                    .label(if returning {
                        tr!("pilot.view_left_behind.putting_back")
                    } else {
                        tr!("pilot.view_left_behind.put_back_in_queue")
                    })
                    .tooltip(tr!("pilot.view_left_behind.queue_again_first_in_line_the"))
                    .disabled(returning)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.pilot
                            .update(cx, |pilot, cx| pilot.return_left_behind(issue, cx));
                    })),
            )
    }
}
