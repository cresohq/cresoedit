//! Pilot view sections: queue and results (running issues in [`super::view_runs`]).

use std::path::PathBuf;
use std::rc::Rc;

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::menu::{DropdownMenu, PopupMenuItem};
use creso_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use creso_kit::{Context, Div, InteractiveElement, IntoElement, ParentElement, Styled, div};
use creso_pilot::{PilotProvider, PilotSettings, QueueEntry};

use super::PilotProject;
use super::thinking_menu::thinking_button;
use super::view::PilotView;
use super::view_archive::result_tone;
use creso_ui_shared::view_helpers::{Tone, badge, muted, section_title};

const RESULTS_SHOWN: usize = 20;

fn show_retry(eligible: &[u64], newest: impl Iterator<Item = u64>) -> bool {
    match eligible {
        [] => false,
        [issue] => !newest.take(RESULTS_SHOWN).any(|n| n == *issue),
        _ => true,
    }
}

#[test]
fn retry_remains_available_beyond_visible_results() {
    assert!(show_retry(&[1], (1..=21).rev()));
    assert!(!show_retry(&[1], (1..=20).rev()));
}
/// Queued issues listed at first and added per "Show more".
pub(super) const QUEUE_PAGE: usize = 25;

const RETRY_TOOLTIP: creso_i18n::Key = tr_key!("pilot.view_sections.queue_again_first_in_line_the");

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
    pub(super) fn render_queue(&self, pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(section_title(tr!("pilot.view_sections.queue"), cx))
            .child(self.queue_label_chip(pilot, cx))
            .child(div().flex_1())
            .child(
                Button::new("pilot-queue-refresh")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::RefreshCw).xsmall())
                    .label(if pilot.queue_loading {
                        tr!("common.loading")
                    } else {
                        tr!("common.refresh")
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
            let text = if self.labels.read(cx).is_unknown(label, cx) {
                tr!("pilot.view_sections.no_issue_has_the_label_yet", label)
            } else {
                tr!("pilot.view_sections.no_open_issues_labeled", label)
            };
            return section.child(muted(text, cx));
        }
        let settings = pilot.settings.clone().unwrap_or_default();
        let shown = self.queue_shown.min(pilot.queue.len());
        for entry in pilot.queue.iter().take(shown) {
            let retry = pilot.retries.contains_key(&entry.issue.number);
            let held = pilot.fleet.is_held(entry.issue.number);
            section = section.child(self.render_queue_row(entry, &settings, (retry, held), cx));
        }
        let more = pilot.queue.len() - shown;
        if more > 0 {
            section = section.child(
                div().flex().flex_row().child(
                    Button::new("pilot-queue-more")
                        .xsmall()
                        .ghost()
                        .label(tr!("pilot.view_sections.show_more", more))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.queue_shown += QUEUE_PAGE;
                            cx.notify();
                        })),
                ),
            );
        }
        section
    }

    fn render_queue_row(
        &self,
        entry: &QueueEntry,
        settings: &PilotSettings,
        (retry, held): (bool, bool),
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
                .children(retry.then(|| badge(tr!("pilot.view_sections.retry"), Tone::Warning, cx)))
                .child(badge(platform.needs_label(), Tone::Neutral, cx));
        }
        let waiting = (!entry.waiting_on.is_empty()).then(|| {
            let deps: Vec<String> = entry.waiting_on.iter().map(|n| format!("#{n}")).collect();
            tr!("pilot.view_sections.waits_for", deps = deps.join(", "))
        });
        row.child(title)
            .children(retry.then(|| badge(tr!("pilot.view_sections.retry"), Tone::Warning, cx)))
            // Stopped on its own: not picked again until the next Play.
            .children(held.then(|| badge(tr!("pilot.view_sections.stopped_next_play"), Tone::Neutral, cx)))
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
        let first = settings.first_provider_for(number);
        let pilot = self.pilot.downgrade();
        thinking_button(
            ("pilot-issue-thinking", number),
            (
                first.as_ref().map(|entry| entry.provider),
                first.and_then(|entry| entry.model),
            ),
            settings.issue_thinking.get(&number).cloned(),
            tr!("pilot.view_sections.thinking_level_for_this_issue_wins"),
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
            PathBuf::new(),
        )
    }

    /// Per-issue provider override chosen from the configured providers.
    fn override_button(&self, number: u64, settings: &PilotSettings) -> impl IntoElement {
        let override_entry = settings.issue_overrides.get(&number).cloned();
        let options = settings.providers.clone();
        let pilot = self.pilot.downgrade();
        let label = override_entry.as_ref().map_or_else(
            || String::from(tr!("pilot.view_sections.default_order")),
            provider_label,
        );
        Button::new(("pilot-override", number))
            .xsmall()
            .ghost()
            .label(format!("{label} ▾"))
            .dropdown_menu(move |mut menu, _, _| {
                let choices = std::iter::once(None).chain(options.iter().cloned().map(Some));
                for choice in choices {
                    let pilot = pilot.clone();
                    // Priority is not part of the choice: compare the entries without it.
                    let checked = match (&override_entry, &choice) {
                        (Some(current), Some(option)) => current.same_entry(option),
                        (None, None) => true,
                        _ => false,
                    };
                    let text = choice.as_ref().map_or_else(
                        || String::from(tr!("pilot.view_sections.default_order")),
                        provider_label,
                    );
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
            .child(section_title(tr!("pilot.view_sections.results"), cx))
            .child(div().flex_1())
            .when(
                show_retry(&retryable, pilot.results.iter().rev().map(|r| r.issue)),
                |header| {
                    header.child(
                        Button::new("pilot-retry-failed")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::RefreshCw).xsmall())
                            .label(tr!(
                                "pilot.view_sections.retry_failed",
                                count = retryable.len()
                            ))
                            .tooltip(RETRY_TOOLTIP.text())
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.pilot
                                    .update(cx, |pilot, cx| pilot.retry_issues(None, cx));
                            })),
                    )
                },
            )
            .when(can_archive && !pilot.results.is_empty(), |header| {
                header.child(
                    Button::new("pilot-archive-all")
                        .xsmall()
                        .ghost()
                        .icon(Icon::new(LucideIcon::Inbox).xsmall())
                        .label(tr!("pilot.shared.archive_all"))
                        .tooltip(tr!("pilot.view_sections.move_every_result_to_the_archive"))
                        .on_click(cx.listener(|view, _, _, cx| view.archive_all(cx))),
                )
            });
        let mut section = div().flex().flex_col().gap_1().child(header);
        if pilot.results.is_empty() {
            return section.child(muted(tr!("pilot.view_sections.no_issues_finished_yet"), cx));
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
                .child(badge(
                    creso_i18n::library_text(result.kind.label()),
                    tone,
                    cx,
                ))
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
                        .label(tr!("common.retry"))
                        .tooltip(RETRY_TOOLTIP.text())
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
}

use creso_kit::prelude::FluentBuilder as _;
