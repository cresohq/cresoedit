//! Pilot view section "LEFT BEHIND": issues CresoEdit was working on when it ended.

use creso_pilot::ActiveRun;
use creso_ui_shared::clock_format::format_unix_time;
use creso_ui_shared::view_helpers::{muted, section_title};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::{Context, Div, ParentElement, Styled, div};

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
                .child(section_title("LEFT BEHIND", cx))
                .child(muted(
                    "CresoEdit ended while it worked on these issues. Work in their worktrees and branches was kept.",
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
                format!("started {}", format_unix_time(run.started_at)),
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
                        "Putting back…"
                    } else {
                        "Put back in queue"
                    })
                    .tooltip("Queue again, first in line: the next Play continues the kept work")
                    .disabled(returning)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.pilot
                            .update(cx, |pilot, cx| pilot.return_left_behind(issue, cx));
                    })),
            )
    }
}
