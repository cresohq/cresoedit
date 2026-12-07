//! Pilot view sections: current issue, queue, results, manual tests.

use std::rc::Rc;

use creso_pilot::{ManualTestOp, PilotProvider, PilotSettings, PilotState, QueueEntry};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Styled, div,
};

use super::PilotProject;
use super::thinking_menu::thinking_button;
use super::view::PilotView;
use super::view_archive::result_tone;
use crate::clock_format::format_unix_time;
use crate::pull_requests::model::Tone;
use crate::pull_requests::ui::{badge, card, hint_row, muted, section_title};

const RESULTS_SHOWN: usize = 20;

const RETRY_TOOLTIP: &str =
    "Queue again, first in line: the agent continues its chat, finishes the issue, and reports";

fn provider_label(entry: &PilotProvider) -> String {
    let mut label = entry.provider.display_name().to_owned();
    if let Some(model) = entry.model.as_deref().filter(|m| !m.is_empty()) {
        label.push_str(" · ");
        label.push_str(model);
    }
    if let Some(thinking) = entry.thinking.as_ref() {
        label.push_str(" · ");
        label.push_str(&thinking.value);
    }
    label
}

impl PilotView {
    pub(super) fn render_current(pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
        let mut section = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_title("NOW", cx));
        let Some(run) = pilot.current.as_ref() else {
            let text = match pilot.state {
                PilotState::Picking => "Picking the next issue…",
                PilotState::Paused => "Paused. Press Play to continue with the next issue.",
                _ => "Not running. Press Play to work through the queue.",
            };
            let notice = pilot
                .stop_notice
                .as_ref()
                .filter(|_| pilot.state == PilotState::Idle)
                .map(|reason| hint_row(LucideIcon::Info, reason.to_string(), cx));
            return section.children(notice).child(muted(text, cx));
        };
        let waiting_reason = run
            .waiting_reason
            .as_ref()
            .filter(|_| matches!(pilot.state, PilotState::Waiting { .. }))
            .map(|reason| hint_row(LucideIcon::Info, reason.to_string(), cx));
        let phase = match pilot.state {
            PilotState::Working { phase, .. } => phase.label().to_owned(),
            PilotState::Waiting { .. } => pilot.retry_at.map_or_else(
                || String::from("Waiting for a provider"),
                |at| format!("Waiting for a provider · retry at {}", format_unix_time(at)),
            ),
            other => other.label().to_owned(),
        };
        let provider = run
            .provider
            .map_or_else(|| String::from("—"), |p| p.display_name().to_owned());
        let url = run.issue.url.clone();
        let chat_id = run.chat_id.clone();
        section = section.child(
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
                                .child(format!("#{} {}", run.issue.number, run.issue.title)),
                        )
                        .child(
                            Button::new("pilot-open-chat")
                                .xsmall()
                                .ghost()
                                .icon(Icon::new(LucideIcon::Bot).xsmall())
                                .label("Open chat")
                                .disabled(chat_id.is_none())
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    if let Some(chat_id) = chat_id.clone() {
                                        view.open_chat(&chat_id, window, cx);
                                    }
                                })),
                        )
                        .child(
                            Button::new("pilot-open-issue")
                                .xsmall()
                                .ghost()
                                .icon(Icon::new(LucideIcon::ExternalLink).xsmall())
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        ),
                )
                .child(muted(
                    format!(
                        "{phase} · {provider} · branch {} · since {}",
                        run.branch,
                        format_unix_time(run.started_at)
                    ),
                    cx,
                ))
                .children(waiting_reason),
        );
        section
    }

    pub(super) fn render_queue(&self, pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(section_title("QUEUE", cx))
            .child(self.queue_label_chip(pilot, cx))
            .child(div().flex_1())
            .child(
                Button::new("pilot-queue-refresh")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::RefreshCw).xsmall())
                    .label(if pilot.queue_loading {
                        "Loading…"
                    } else {
                        "Refresh"
                    })
                    .disabled(pilot.queue_loading)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.pilot.update(cx, PilotProject::refresh_queue);
                    })),
            );
        let mut section = div().flex().flex_col().gap_1().child(header);
        if pilot.queue.is_empty() {
            let label = pilot
                .settings
                .as_ref()
                .map_or("agent:ready", |s| s.pickup_label());
            let text = if self.is_unknown_pickup_label(label, cx) {
                format!("No issue has the label {label} yet.")
            } else {
                format!("No open issues labeled {label}.")
            };
            return section.child(muted(text, cx));
        }
        let settings = pilot.settings.clone().unwrap_or_default();
        for entry in &pilot.queue {
            let retry = pilot.retries.contains_key(&entry.issue.number);
            section = section.child(self.render_queue_row(entry, &settings, retry, cx));
        }
        section
    }

    fn render_queue_row(
        &self,
        entry: &QueueEntry,
        settings: &PilotSettings,
        retry: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let number = entry.issue.number;
        let row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border);
        let title = div()
            .flex_1()
            .text_sm()
            .truncate()
            .child(format!("#{number} {}", entry.issue.title));
        // Labeled for another platform: never started here, so only greyed out and named.
        if let Some(platform) = entry.needs {
            return row
                .text_color(cx.theme().muted_foreground)
                .child(title)
                .children(retry.then(|| badge("retry", Tone::Warning, cx)))
                .child(badge(platform.needs_label(), Tone::Neutral, cx));
        }
        let waiting = (!entry.waiting_on.is_empty()).then(|| {
            let deps: Vec<String> = entry.waiting_on.iter().map(|n| format!("#{n}")).collect();
            format!("waits for {}", deps.join(", "))
        });
        row.child(title)
            .children(retry.then(|| badge("retry", Tone::Warning, cx)))
            .children(waiting.map(|text| badge(text, Tone::Warning, cx)))
            .children(
                entry
                    .issue
                    .has_label(creso_pilot::PRIORITY_LABEL)
                    .then(|| badge("priority", Tone::Success, cx)),
            )
            .child(self.override_button(number, settings))
            .child(self.issue_thinking_button(number, settings))
    }

    /// Per-issue thinking level; the levels shown are those of the provider tried first.
    fn issue_thinking_button(&self, number: u64, settings: &PilotSettings) -> impl IntoElement {
        let first = settings.providers_for(number).into_iter().next();
        let pilot = self.pilot.downgrade();
        thinking_button(
            ("pilot-issue-thinking", number),
            first.as_ref().map(|entry| entry.provider),
            first.and_then(|entry| entry.model),
            settings.issue_thinking.get(&number).cloned(),
            "Thinking level for this issue (wins over the provider's level)",
            false,
            Rc::new(move |thinking, cx| {
                let _ = pilot.update(cx, |pilot, cx| {
                    pilot.update_settings(
                        |s| match thinking {
                            Some(level) => {
                                s.issue_thinking.insert(number, level);
                            }
                            None => {
                                s.issue_thinking.remove(&number);
                            }
                        },
                        cx,
                    );
                });
            }),
        )
    }

    /// Per-issue provider override chosen from the configured providers.
    fn override_button(&self, number: u64, settings: &PilotSettings) -> impl IntoElement {
        let override_entry = settings.issue_overrides.get(&number).cloned();
        let options = settings.providers.clone();
        let pilot = self.pilot.downgrade();
        let label = override_entry
            .as_ref()
            .map_or_else(|| String::from("Default order"), provider_label);
        Button::new(("pilot-override", number))
            .xsmall()
            .ghost()
            .label(format!("{label} ▾"))
            .dropdown_menu(move |mut menu, _, _| {
                let choices = std::iter::once(None).chain(options.iter().cloned().map(Some));
                for choice in choices {
                    let pilot = pilot.clone();
                    let checked = override_entry == choice;
                    let text = choice
                        .as_ref()
                        .map_or_else(|| String::from("Default order"), provider_label);
                    menu = menu.item(PopupMenuItem::new(text).checked(checked).on_click(
                        move |_, _, cx| {
                            let choice = choice.clone();
                            let _ = pilot.update(cx, |pilot, cx| {
                                pilot.update_settings(
                                    |s| match choice {
                                        Some(chosen) => {
                                            s.issue_overrides.insert(number, chosen);
                                        }
                                        None => {
                                            s.issue_overrides.remove(&number);
                                        }
                                    },
                                    cx,
                                );
                            });
                        },
                    ));
                }
                menu
            })
    }

    pub(super) fn render_results(pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
        let retryable: Vec<u64> = pilot.retryable().iter().map(|r| r.issue).collect();
        // Archive actions appear once the archive is loaded (it opens with the view).
        let can_archive = pilot.archive.loaded().is_some();
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .child(section_title("RESULTS", cx))
            .child(div().flex_1())
            .when(retryable.len() > 1, |header| {
                header.child(
                    Button::new("pilot-retry-failed")
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::RefreshCw).xsmall())
                        .label(format!("Retry failed ({})", retryable.len()))
                        .tooltip(RETRY_TOOLTIP)
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.pilot
                                .update(cx, |pilot, cx| pilot.retry_issues(None, cx));
                        })),
                )
            })
            .when(can_archive && !pilot.results.is_empty(), |header| {
                header.child(
                    Button::new("pilot-archive-all")
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::Inbox).xsmall())
                        .label("Archive all")
                        .tooltip("Move every result to the archive")
                        .on_click(cx.listener(|view, _, _, cx| view.archive_all(cx))),
                )
            });
        let mut section = div().flex().flex_col().gap_1().child(header);
        if pilot.results.is_empty() {
            return section.child(muted("No issues finished yet.", cx));
        }
        let mut retry_offered = Vec::new();
        for (index, result) in pilot.results.iter().rev().take(RESULTS_SHOWN).enumerate() {
            let tone = result_tone(result.kind);
            let url = result.url.clone();
            let mut row = div()
                .id(("pilot-result", index))
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .text_sm()
                .child(badge(result.kind.label(), tone, cx))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .child(format!("#{} {}", result.issue, result.title)),
                )
                .child(muted(result.detail.clone(), cx));
            // Only on the issue's newest row.
            if retryable.contains(&result.issue) && !retry_offered.contains(&result.issue) {
                retry_offered.push(result.issue);
                let issue = result.issue;
                row = row.child(
                    Button::new(("pilot-result-retry", index))
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::RefreshCw).xsmall())
                        .label("Retry")
                        .tooltip(RETRY_TOOLTIP)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.pilot
                                .update(cx, |pilot, cx| pilot.retry_issues(Some(issue), cx));
                        })),
                );
            }
            if let Some(url) = url {
                row = row.child(
                    Button::new(("pilot-result-link", index))
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::ExternalLink).xsmall())
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                );
            }
            if can_archive {
                row = row.child(Self::archive_row_button(index, result, cx));
            }
            section = section.child(row);
        }
        section
    }

    pub(super) fn render_manual_tests(pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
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
        let mut section = div().flex().flex_col().gap_1().child(header);
        if list.entries.is_empty() {
            return section.child(muted("Nothing to test yet.", cx));
        }
        for (index, entry) in list.entries.iter().enumerate() {
            let heading = entry.heading.clone();
            let toggle_heading = heading.clone();
            let tested = entry.tested;
            section = section.child(
                card(cx)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new(("pilot-test-toggle", index))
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
                                        view.pilot.update(cx, |pilot, cx| {
                                            pilot.edit_manual_tests(op, cx);
                                        });
                                    })),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(tested, Styled::line_through)
                                    .child(entry.heading.clone()),
                            )
                            .child(
                                Button::new(("pilot-test-remove", index))
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(LucideIcon::Trash).xsmall())
                                    .tooltip("Remove")
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        let op = ManualTestOp::Remove {
                                            index,
                                            heading: heading.clone(),
                                        };
                                        view.pilot.update(cx, |pilot, cx| {
                                            pilot.edit_manual_tests(op, cx);
                                        });
                                    })),
                            ),
                    )
                    .when(!tested && !entry.body.is_empty(), |card| {
                        card.child(div().text_sm().child(entry.body.clone()))
                    }),
            );
        }
        section
    }
}

use gpui_kit::prelude::FluentBuilder as _;
