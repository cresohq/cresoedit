//! Pilot view section "NOW": one card per running issue with its own Stop button.
//!
//! Cards show when a run started (not a ticking clock), so a running Pilot redraws the view only
//! when a run changes.

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{Disableable as _, Icon, Sizable};
use creso_kit::{Context, Div, FontWeight, ParentElement, Styled, Window, div};
use creso_pilot::{FleetEvent, FleetMode, RunStep};

use super::PilotProject;
use super::fleet_view::{can_stop_run, idle_text};
use super::project::CurrentRun;
use super::view::PilotView;
use crate::{WindowAction, automation};
use creso_ui_shared::clock_format::format_unix_time;
use creso_ui_shared::view_helpers::{card, hint_row, muted, section_title};

impl PilotView {
    /// Opens the run's chat in the fullscreen workspace.
    pub(super) fn open_chat(&self, chat_id: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        let project = self.pilot.read(cx).project.clone();
        let local_id =
            automation::host(cx).and_then(|host| host.active_chat(&project, chat_id, cx));
        if let Some(local_id) = local_id {
            self.host
                .dispatch(WindowAction::ShowChat(local_id), window, cx);
        }
    }

    pub(super) fn render_runs(pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
        let count = pilot.runs.len();
        let title = if count > 1 {
            tr!("pilot.view_runs.now_issues", count)
        } else {
            String::from(tr!("pilot.view_runs.now"))
        };
        let mut section = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_title(title, cx));
        if pilot.runs.is_empty() {
            let notice = pilot
                .stop_notice
                .as_ref()
                .filter(|_| pilot.fleet.mode() == FleetMode::Idle)
                .map(|reason| hint_row(LucideIcon::Info, reason.to_string(), cx));
            let text = idle_text(pilot.fleet.mode(), pilot.fleet.is_picking());
            return section.children(notice).child(muted(text, cx));
        }
        for (issue, run) in &pilot.runs {
            let Some(state) = pilot.fleet.run(*issue) else {
                continue;
            };
            let retry_at = pilot.retry_due.at(*issue);
            section = section.child(Self::render_run(run, state.step, count, retry_at, cx));
        }
        section
    }

    fn render_run(
        run: &CurrentRun,
        step: RunStep,
        count: usize,
        retry_at: Option<u64>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let number = run.issue.number;
        let waiting_reason = run
            .waiting_reason
            .as_ref()
            .filter(|_| step == RunStep::Waiting)
            .map(|reason| hint_row(LucideIcon::Info, reason.to_string(), cx));
        let mut status = creso_i18n::library_text(step.label()).to_owned();
        if let Some(at) = retry_at.filter(|_| step == RunStep::Waiting) {
            status.push_str(" · ");
            status.push_str(&tr!(
                "pilot.view_runs.retry_at",
                time = format_unix_time(at)
            ));
        }
        if count > 1 {
            status.push_str(" · ");
            status.push_str(&tr!("pilot.view_runs.slot", slot = run.slot));
        }
        let provider = run.entry.as_ref().map_or_else(
            || {
                run.provider
                    .map_or_else(|| String::from("—"), |p| p.display_name().to_owned())
            },
            |entry| {
                let mut label = entry.provider.display_name().to_owned();
                if let Some(model) = entry.model.as_deref().filter(|m| !m.is_empty()) {
                    label.push_str(" · ");
                    label.push_str(model);
                }
                label
            },
        );
        let url = run.issue.url.clone();
        let chat_id = run.chat_id.clone();
        card(cx)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(format!("#{number} {}", run.issue.title)),
                    )
                    .child(
                        Button::new(("pilot-open-chat", number))
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::Bot).xsmall())
                            .label(tr!("pilot.view_runs.open_chat"))
                            .disabled(chat_id.is_none())
                            .on_click(cx.listener(move |view, _, window, cx| {
                                if let Some(chat_id) = chat_id.clone() {
                                    view.open_chat(&chat_id, window, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new(("pilot-open-issue", number))
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::ExternalLink).xsmall())
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                    .child(
                        Button::new(("pilot-stop-issue", number))
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::Square).xsmall())
                            .label(tr!("pilot.shared.stop"))
                            .tooltip(tr!("pilot.view_runs.give_only_this_issue_back_to"))
                            .disabled(!can_stop_run(step))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.pilot.update(cx, |pilot, cx| {
                                    pilot.dispatch(FleetEvent::StopIssue(number), cx);
                                });
                            })),
                    ),
            )
            .child(muted(
                tr!(
                    "pilot.view_runs.branch_since",
                    status,
                    provider,
                    branch = run.branch,
                    unix_time = format_unix_time(run.started_at)
                ),
                cx,
            ))
            .children(waiting_reason)
    }
}
