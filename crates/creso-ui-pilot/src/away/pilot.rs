//! Creso Pilot of a project on another computer: its state, its buttons, the queue, the results,
//! and the manual tests.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_chats_client::protocol::Command;
use creso_core::clock::unix_secs_signed;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use creso_kit::prelude::FluentBuilder as _;
use creso_kit::{
    AnyElement, App, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use creso_remote::{
    ManualTestDto, PilotControl, PilotCurrentDto, PilotQueueItemDto, PilotResultDto, PilotRunState,
    PilotStatusDto,
};
use creso_ui_agents::away::Computers;
use creso_ui_agents::chats;
use creso_ui_shared::render_span;
use creso_ui_shared::selectable_markdown::MarkdownActions;
use creso_ui_shared::view_helpers::{Tone, badge, card, hint_row, muted, section_title};
use jiff::tz::TimeZone;

use super::{There, open_chat, zone};
use crate::WindowActions;
use crate::pilot::confirm::{backdrop, question};
use crate::pilot::manual_test_text::ManualTestText;
use crate::pilot::result_tone;
use crate::routines::format::when_label;

/// Queued issues listed at first and added per "Show more".
const QUEUE_PAGE: usize = 25;

/// What stops when the user says yes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stops {
    Everything,
    Issue(u64),
}

/// Which of the three buttons do something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four buttons, each on or off"
)]
struct Buttons {
    play: bool,
    pause: bool,
    stop: bool,
    /// While it runs, it loads the queue itself.
    refresh: bool,
}

const fn buttons(pilot: &PilotStatusDto, works: bool) -> Buttons {
    let runs = matches!(pilot.state, PilotRunState::Running | PilotRunState::Waiting);
    let idle = matches!(pilot.state, PilotRunState::Idle);
    Buttons {
        play: works && (pilot.can_start || matches!(pilot.state, PilotRunState::Waiting)),
        pause: works && runs,
        stop: works && !idle,
        refresh: works && !runs && !pilot.queue_loading,
    }
}

const fn state_tone(state: PilotRunState) -> Tone {
    match state {
        PilotRunState::Running => Tone::Success,
        PilotRunState::Paused | PilotRunState::Waiting => Tone::Warning,
        PilotRunState::Idle => Tone::Neutral,
    }
}

/// The clock the times are shown on.
struct Clock {
    zone: TimeZone,
    now: i64,
    twelve_hour: bool,
}

impl Clock {
    fn at(&self, secs: u64) -> String {
        let at = i64::try_from(secs).unwrap_or(i64::MAX);
        when_label(at, self.now, &self.zone, self.twelve_hour)
    }
}

pub struct AwayPilotView {
    project: PathBuf,
    host: WindowActions,
    markdown: MarkdownActions,
    confirming: Option<Stops>,
    /// Why the last button did nothing.
    problem: Option<String>,
    queue_shown: usize,
    /// Times use a 12-hour clock (read when the view opens, not in `render`).
    twelve_hour: bool,
    /// The manual tests as they are drawn, made when the list changes.
    tests: Vec<ManualTestDto>,
    test_texts: Vec<ManualTestText>,
    _observe: Subscription,
}

impl std::fmt::Debug for AwayPilotView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AwayPilotView")
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}

impl AwayPilotView {
    pub fn new(
        project: PathBuf,
        host: WindowActions,
        markdown: MarkdownActions,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let observe = cx.observe_global::<Computers>(|view, cx| {
            view.read_tests(cx);
            cx.notify();
        });
        let mut view = Self {
            project,
            host,
            markdown,
            confirming: None,
            problem: None,
            queue_shown: QUEUE_PAGE,
            twelve_hour: false,
            tests: Vec::new(),
            test_texts: Vec::new(),
            _observe: observe,
        };
        view.read_tests(cx);
        view
    }

    pub fn project(&self) -> &Path {
        &self.project
    }

    /// Called when the view is shown: an old queue is loaded again.
    pub fn opened(&mut self, twelve_hour: bool, cx: &mut Context<'_, Self>) {
        self.twelve_hour = twelve_hour;
        if There::of(&self.project, cx).is_some_and(|there| there.works()) {
            self.press(PilotControl::RefreshIfStale, cx);
        }
        cx.notify();
    }

    fn read_tests(&mut self, cx: &App) {
        let there = There::of(&self.project, cx);
        let told = there
            .and_then(|there| there.project.pilot.as_ref())
            .map_or(&[][..], |pilot| &pilot.manual_tests);
        if self.tests != told {
            self.tests = told.to_vec();
            self.test_texts = told
                .iter()
                .map(|test| ManualTestText::new(&test.heading, &test.body))
                .collect();
        }
    }

    fn press(&mut self, action: PilotControl, cx: &mut Context<'_, Self>) {
        self.confirming = None;
        self.problem = None;
        cx.notify();
        let command = Command::Pilot {
            project: self.project.clone(),
            action,
        };
        let view = cx.weak_entity();
        chats::ask(command, cx, move |answer, cx| {
            if let Err(error) = answer {
                let _ = view.update(cx, |view, cx| {
                    view.problem = Some(error.text());
                    cx.notify();
                });
            }
        });
    }

    fn open_chat(&mut self, chat_id: String, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.problem = None;
        let host = self.host.clone();
        let failed = |view: &mut Self, reason, cx: &mut Context<'_, Self>| {
            view.problem = Some(reason);
            cx.notify();
        };
        open_chat(&self.project.clone(), chat_id, &host, failed, window, cx);
    }

    fn render_header(
        there: &There<'_>,
        pilot: Option<&PilotStatusDto>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let can = pilot.map(|pilot| buttons(pilot, there.works()));
        let waits = pilot.is_some_and(|pilot| pilot.state == PilotRunState::Waiting);
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("settings.navigation.creso_pilot")),
            )
            .child(muted(there.project.name.clone(), cx))
            .children(pilot.map(|pilot| {
                let label = creso_i18n::library_text(&pilot.state_label).to_owned();
                badge(label, state_tone(pilot.state), cx)
            }))
            .child(div().flex_1())
            .child(
                Button::new("away-pilot-play")
                    .small()
                    .primary()
                    .icon(Icon::new(LucideIcon::Play).xsmall())
                    .label(if waits {
                        tr!("pilot.pilot.retry_now")
                    } else {
                        tr!("pilot.pilot.play")
                    })
                    .disabled(!can.is_some_and(|can| can.play))
                    .on_click(cx.listener(|view, _, _, cx| view.press(PilotControl::Play, cx))),
            )
            .child(
                Button::new("away-pilot-pause")
                    .small()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Pause).xsmall())
                    .label(tr!("pilot.pilot.pause"))
                    .tooltip(tr!("pilot.pilot.finish_the_running_issues_then_stop"))
                    .disabled(!can.is_some_and(|can| can.pause))
                    .on_click(cx.listener(|view, _, _, cx| view.press(PilotControl::Pause, cx))),
            )
            .child(
                Button::new("away-pilot-stop")
                    .small()
                    .ghost()
                    .icon(Icon::new(LucideIcon::Square).xsmall())
                    .label(tr!("pilot.shared.stop"))
                    .tooltip(tr!("pilot.pilot.cancel_every_running_issue_and_give"))
                    .disabled(!can.is_some_and(|can| can.stop))
                    .on_click(cx.listener(|view, _, _, cx| view.ask(Stops::Everything, cx))),
            )
    }

    fn ask(&mut self, stops: Stops, cx: &mut Context<'_, Self>) {
        self.confirming = Some(stops);
        cx.notify();
    }

    fn render_runs(
        there: &There<'_>,
        pilot: &PilotStatusDto,
        clock: &Clock,
        cx: &Context<'_, Self>,
    ) -> Div {
        let count = pilot.runs.len();
        let title = if count > 1 {
            tr!("pilot.view_runs.now_issues", count)
        } else {
            String::from(tr!("pilot.view_runs.now"))
        };
        let section = list(title, cx);
        if pilot.runs.is_empty() {
            return section.child(muted(tr!("computers.pilot.nothing_runs"), cx));
        }
        let runs = pilot.runs.iter();
        section.children(runs.map(|run| Self::render_run(run, count, there.works(), clock, cx)))
    }

    fn render_run(
        run: &PilotCurrentDto,
        count: usize,
        works: bool,
        clock: &Clock,
        cx: &Context<'_, Self>,
    ) -> Div {
        let number = run.number;
        let mut facts = vec![creso_i18n::library_text(&run.phase).to_owned()];
        if let Some(at) = run.retry_at {
            facts.push(tr!("pilot.view_runs.retry_at", time = clock.at(at)));
        }
        if count > 1 {
            facts.push(tr!("pilot.view_runs.slot", slot = run.slot));
        }
        facts.extend(run.provider.clone());
        facts.push(tr!(
            "computers.pilot.since",
            time = clock.at(run.started_at)
        ));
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
                            .child(format!("#{number} {}", run.title)),
                    )
                    .children(run.chat_id.clone().map(|chat_id| {
                        Button::new(("away-pilot-chat", number))
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::Bot).xsmall())
                            .label(tr!("pilot.view_runs.open_chat"))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.open_chat(chat_id.clone(), window, cx);
                            }))
                    }))
                    .child(link(("away-pilot-issue", number), run.url.clone()))
                    .child(
                        Button::new(("away-pilot-stop-issue", number))
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::Square).xsmall())
                            .label(tr!("pilot.shared.stop"))
                            .tooltip(tr!("pilot.view_runs.give_only_this_issue_back_to"))
                            .disabled(!works || run.step == "stopping")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.ask(Stops::Issue(number), cx);
                            })),
                    ),
            )
            .child(muted(facts.join(" · "), cx))
    }

    fn render_queue(
        &self,
        there: &There<'_>,
        pilot: &PilotStatusDto,
        clock: &Clock,
        cx: &Context<'_, Self>,
    ) -> Div {
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(section_title(tr!("pilot.view_sections.queue"), cx))
            .child(div().flex_1())
            .children(
                pilot
                    .queue_loaded_at
                    .map(|at| muted(tr!("computers.pilot.updated", time = clock.at(at)), cx)),
            )
            .child(
                Button::new("away-pilot-refresh")
                    .xsmall()
                    .ghost()
                    .icon(Icon::new(LucideIcon::RefreshCw).xsmall())
                    .label(if pilot.queue_loading {
                        tr!("common.loading")
                    } else {
                        tr!("common.refresh")
                    })
                    .disabled(!buttons(pilot, there.works()).refresh)
                    .on_click(cx.listener(|view, _, _, cx| view.press(PilotControl::Refresh, cx))),
            );
        let section = div().flex().flex_col().gap_1().child(header);
        if pilot.queue.is_empty() {
            let loaded = pilot.queue_loaded_at.is_some() || pilot.queue_loading;
            let text = if loaded {
                tr!("computers.pilot.queue_empty")
            } else {
                tr!("computers.pilot.queue_not_loaded")
            };
            return section.child(muted(text, cx));
        }
        let more = pilot.queue.len().saturating_sub(self.queue_shown);
        let shown = pilot.queue.iter().take(self.queue_shown);
        section
            .children(shown.map(|item| render_queued(item, cx)))
            .when(more > 0, |section| {
                section.child(
                    div().flex().flex_row().child(
                        Button::new("away-pilot-queue-more")
                            .xsmall()
                            .ghost()
                            .label(tr!("pilot.view_sections.show_more", more))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.queue_shown += QUEUE_PAGE;
                                cx.notify();
                            })),
                    ),
                )
            })
    }

    fn render_tests(&self, cx: &Context<'_, Self>) -> Div {
        let open = self.tests.iter().filter(|test| !test.tested).count();
        let title = tr!("pilot.manual_tests.manual_tests_open", count = open);
        let section = list(title, cx);
        if self.tests.is_empty() {
            return section.child(muted(tr!("pilot.manual_tests.nothing_to_test_yet"), cx));
        }
        let tests = self.tests.iter().zip(&self.test_texts).enumerate();
        section.children(tests.map(|(index, (test, text))| {
            let notes = text.notes.clone().filter(|_| !test.tested);
            card(cx)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .when(test.tested, |row| {
                            row.child(Icon::new(LucideIcon::CircleCheck).xsmall())
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .when(test.tested, Styled::line_through)
                                .child(text.heading.clone()),
                        ),
                )
                .children(notes.map(|notes| {
                    div()
                        .min_w_0()
                        .text_sm()
                        .child(self.markdown.view(("away-pilot-notes", index), notes))
                }))
        }))
    }

    fn render_confirm(stops: Stops, cx: &Context<'_, Self>) -> AnyElement {
        let (title, action) = match stops {
            Stops::Everything => (tr!("computers.pilot.stop_all"), PilotControl::Stop),
            Stops::Issue(issue) => (
                tr!("computers.pilot.stop_issue"),
                PilotControl::StopIssue { issue },
            ),
        };
        let text = match stops {
            Stops::Everything => String::from(tr!("computers.pilot.stop_all_explain")),
            Stops::Issue(number) => tr!("computers.pilot.stop_issue_explain", number),
        };
        let buttons = vec![
            Button::new("away-pilot-confirm-cancel")
                .small()
                .ghost()
                .label(tr!("common.cancel"))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.confirming = None;
                    cx.notify();
                })),
            Button::new("away-pilot-confirm-stop")
                .small()
                .danger()
                .label(tr!("pilot.shared.stop"))
                .on_click(cx.listener(move |view, _, _, cx| view.press(action, cx))),
        ];
        let card = question(card(cx).max_w(px(460.0)), title, text, None, buttons, cx);
        backdrop("away-pilot-confirm", 0.7, card, cx)
    }

    fn render_body(&self, there: &There<'_>, cx: &Context<'_, Self>) -> Div {
        let clock = Clock {
            zone: zone(there.about),
            now: unix_secs_signed(),
            twelve_hour: self.twelve_hour,
        };
        let pilot: Option<&Arc<PilotStatusDto>> = there.project.pilot.as_ref();
        let mut body = div().flex().flex_col().gap_3();
        if let Some(note) = there.clock_note(self.twelve_hour) {
            body = body.child(muted(note, cx));
        }
        let told = pilot.and_then(|pilot| pilot.error.as_ref());
        for problem in self.problem.iter().chain(told) {
            let problem = creso_i18n::library_text(problem).to_owned();
            body = body.child(hint_row(LucideIcon::CircleAlert, problem, cx));
        }
        if !there.about.editor_open {
            let closed = tr!("computers.errors.needs_editor");
            body = body.child(hint_row(LucideIcon::Info, closed, cx));
        }
        let Some(pilot) = pilot else {
            return body.children(there.about.editor_open.then(|| {
                muted(
                    tr!("computers.pilot.not_there", name = there.computer.name),
                    cx,
                )
            }));
        };
        let blocker = pilot.start_blocker.as_ref();
        if let Some(blocker) = blocker.filter(|_| there.about.editor_open && !pilot.can_start) {
            let blocker = creso_i18n::library_text(blocker).to_owned();
            body = body.child(hint_row(LucideIcon::Info, blocker, cx));
        }
        body.child(Self::render_runs(there, pilot, &clock, cx))
            .child(self.render_queue(there, pilot, &clock, cx))
            .child(render_results(&pilot.results, cx))
            .child(self.render_tests(cx))
    }
}

fn list(title: String, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(section_title(title, cx))
}

fn link(id: impl Into<creso_kit::ElementId>, url: String) -> Button {
    Button::new(id)
        .xsmall()
        .ghost()
        .icon(Icon::new(LucideIcon::ExternalLink).xsmall())
        .on_click(move |_, _, cx| cx.open_url(&url))
}

fn render_queued(item: &PilotQueueItemDto, cx: &App) -> Div {
    let waits = (!item.waiting_on.is_empty() && item.needs.is_none()).then(|| {
        let deps: Vec<String> = item.waiting_on.iter().map(|n| format!("#{n}")).collect();
        tr!("pilot.view_sections.waits_for", deps = deps.join(", "))
    });
    let needs = item.needs.as_deref().map(creso_i18n::library_text);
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
        .when(needs.is_some(), |row| {
            row.text_color(cx.theme().muted_foreground)
        })
        .child(
            div()
                .flex_1()
                .text_sm()
                .truncate()
                .child(format!("#{} {}", item.number, item.title)),
        )
        .children(needs.map(|needs| badge(needs.to_owned(), Tone::Neutral, cx)))
        .children(waits.map(|text| badge(text, Tone::Warning, cx)))
        .child(link(("away-pilot-queued", item.number), item.url.clone()))
}

fn render_results(results: &[PilotResultDto], cx: &App) -> Div {
    let section = list(String::from(tr!("pilot.view_sections.results")), cx);
    if results.is_empty() {
        return section.child(muted(tr!("pilot.view_sections.no_issues_finished_yet"), cx));
    }
    section.children(results.iter().enumerate().map(|(index, result)| {
        let label = creso_i18n::library_text(&result.label).to_owned();
        let details = result.provider.iter().chain(Some(&result.detail));
        let details: Vec<&str> = details
            .map(String::as_str)
            .filter(|detail| !detail.is_empty())
            .collect();
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .text_sm()
            .child(badge(label, result_tone(result.kind), cx))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .child(format!("#{} {}", result.number, result.title)),
            )
            .child(muted(details.join(" · "), cx))
            .children(
                result
                    .url
                    .clone()
                    .map(|url| link(("away-pilot-result", index), url)),
            )
    }))
}

impl Render for AwayPilotView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("AwayPilotView");
        let root = div()
            .id("away-pilot-view")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h(px(0.0))
            .gap_3()
            .px_6()
            .py_3();
        // The notice above the view says what is wrong.
        let Some(there) = There::of(&self.project, cx) else {
            return root;
        };
        root.child(Self::render_header(
            &there,
            there.project.pilot.as_deref(),
            cx,
        ))
        .child(
            div()
                .id("away-pilot-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .child(self.render_body(&there, cx)),
        )
        .children(self.confirming.map(|stops| Self::render_confirm(stops, cx)))
    }
}

#[cfg(test)]
mod tests {
    use creso_remote::{PilotRunState, PilotStatusDto};

    use super::{Buttons, buttons};

    #[test]
    fn buttons_follow_the_state_of_the_other_computer() -> Result<(), serde_json::Error> {
        let cases = [
            ("idle", true, true, (true, false, false, true)),
            ("idle", false, true, (false, false, false, true)),
            ("running", false, true, (false, true, true, false)),
            ("paused", true, true, (true, false, true, true)),
            ("waiting", false, true, (true, true, true, false)),
            ("waiting", true, false, (false, false, false, false)),
        ];
        for (state, can_start, works, (play, pause, stop, refresh)) in cases {
            let pilot: PilotStatusDto = serde_json::from_value(serde_json::json!({
                "state": state, "state_label": "", "current": null, "retry_at": null,
                "queue": [], "results": [], "manual_tests": [], "can_start": can_start,
            }))?;
            let expected = Buttons {
                play,
                pause,
                stop,
                refresh,
            };
            assert_eq!(
                buttons(&pilot, works),
                expected,
                "{state} {can_start} {works}"
            );
            let loading = PilotStatusDto {
                queue_loading: true,
                state: PilotRunState::Idle,
                ..pilot
            };
            assert!(!buttons(&loading, works).refresh, "{state}");
        }
        Ok(())
    }
}
