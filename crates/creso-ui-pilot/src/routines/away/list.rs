//! The list of the routines, with their buttons and confirmations.

use creso_chats_client::computers::unique_name;
use creso_core::clock::unix_secs_signed;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use creso_kit::{
    AnyElement, Context, Div, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use creso_pilot::routine::RunResult;
use creso_remote::{RoutineAction, RoutineDto, RoutineRunDto};
use creso_ui_shared::view_helpers::{Tone, badge, card, hint_row, muted};
use jiff::tz::TimeZone;

use super::super::format::{result_tone, when_label};
use crate::away::{There, zone};

use super::AwayRoutinesView;
use crate::pilot::confirm::{backdrop, question};

/// Widest the list grows on large screens.
const MAX_WIDTH_PX: f32 = 820.0;

/// `Next run Today 08:00`, on the clock of the other computer.
fn next_run(routine: &RoutineDto, now: i64, zone: &TimeZone, twelve_hour: bool) -> String {
    if routine.paused {
        return String::from(tr!("routines.routines.paused"));
    }
    routine.next_run_at.map_or_else(
        || String::from(tr!("routines.routines.no_more_runs")),
        |at| {
            tr!(
                "routines.routines.next_run",
                twelve_hour = when_label(at, now, zone, twelve_hour)
            )
        },
    )
}

/// `Today 08:00 · Claude Code · Run by hand · Every provider reached its usage limit`.
pub(super) fn last_run(
    run: &RoutineRunDto,
    now: i64,
    zone: &TimeZone,
    twelve_hour: bool,
) -> String {
    let mut parts = vec![when_label(run.started_at, now, zone, twelve_hour)];
    parts.extend(run.provider.clone());
    if !run.scheduled {
        parts.push(String::from(tr!("routines.routines.run_by_hand")));
    }
    if !run.detail.trim().is_empty() {
        parts.push(run.detail.clone());
    }
    parts.join(" · ")
}

fn element_id(key: &str, id: &str) -> ElementId {
    ElementId::Name(SharedString::from(format!("{key}-{id}")))
}

impl AwayRoutinesView {
    pub(super) fn render_list(&self, there: &There<'_>, cx: &Context<'_, Self>) -> AnyElement {
        let name = there.computer.name.as_str();
        let routines = there.project.routines.as_deref();
        let starts = there.works() && there.about.allow_approvals;
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .max_w(px(MAX_WIDTH_PX));
        if let Some(note) = there.clock_note(self.twelve_hour) {
            body = body.child(muted(note, cx));
        }
        if !there.about.allow_approvals {
            let off = tr!("computers.routines.approvals_off", name);
            body = body.child(hint_row(LucideIcon::Info, off, cx));
        }
        if !there.about.editor_open {
            let closed = tr!("computers.errors.needs_editor");
            body = body.child(hint_row(LucideIcon::Info, closed, cx));
        }
        if let Some(problem) = &self.problem {
            body = body.child(hint_row(LucideIcon::CircleAlert, problem.clone(), cx));
        }
        body = match routines.map(Vec::as_slice) {
            None if there.about.editor_open => {
                body.child(muted(tr!("computers.routines.not_there", name), cx))
            }
            None => body,
            Some([]) => body.child(muted(
                tr!("routines.routines.no_routines_yet_a_routine_runs"),
                cx,
            )),
            Some(routines) => {
                let zone = zone(there.about);
                let now = unix_secs_signed();
                body.children(
                    routines
                        .iter()
                        .map(|routine| self.render_routine(routine, there, &zone, now, cx)),
                )
            }
        };
        div()
            .id("away-routines")
            .flex()
            .flex_col()
            .size_full()
            .gap_3()
            .px_6()
            .py_3()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr!("routines.routines.routines")),
                    )
                    .child(
                        Button::new("away-routines-new")
                            .small()
                            .primary()
                            .icon(Icon::new(LucideIcon::Plus).xsmall())
                            .label(tr!("routines.routines.new_routine"))
                            .disabled(!starts || routines.is_none() || self.opening)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.open_form(None, window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("away-routines-scroll")
                    .flex()
                    .flex_col()
                    .items_center()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(body),
            )
            .into_any_element()
    }

    fn render_routine(
        &self,
        routine: &RoutineDto,
        there: &There<'_>,
        zone: &TimeZone,
        now: i64,
        cx: &Context<'_, Self>,
    ) -> Div {
        let small = |text: String| {
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(text)
        };
        let run = routine.last_run.as_ref();
        let title = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(routine.name.clone()),
            )
            .children(
                routine
                    .paused
                    .then(|| badge(tr!("routines.routines.paused"), Tone::Warning, cx)),
            )
            .children(run.map(|run| {
                let label = creso_i18n::library_text(run.result.label());
                badge(label, result_tone(run.result), cx)
            }));
        let deleting = self.confirm_delete.as_deref() == Some(routine.id.as_str());
        card(cx)
            .gap_1()
            .p_3()
            .child(title)
            .child(div().text_sm().child(routine.schedule.clone()))
            .child(small(next_run(routine, now, zone, self.twelve_hour)))
            .children(run.map(|run| {
                small(tr!(
                    "routines.routines.last_run",
                    twelve_hour = last_run(run, now, zone, self.twelve_hour)
                ))
            }))
            .child(self.render_actions(routine, there, cx))
            .children(deleting.then(|| render_delete(&routine.id, cx)))
    }

    fn render_actions(
        &self,
        routine: &RoutineDto,
        there: &There<'_>,
        cx: &Context<'_, Self>,
    ) -> Div {
        let works = there.works();
        let starts = works && there.about.allow_approvals;
        let last_run = routine.last_run.as_ref();
        let running = last_run.is_some_and(|run| run.result == RunResult::Running);
        let last = last_run.and_then(|run| run.chat_id.clone());
        let chat = last.or_else(|| routine.chat_ids.first().cloned());
        let button = |key: &str, icon: LucideIcon, label: &'static str| {
            Button::new(element_id(key, &routine.id))
                .xsmall()
                .ghost()
                .icon(Icon::new(icon).xsmall())
                .label(label)
        };
        let press = |action: fn(String) -> RoutineAction| {
            let id = routine.id.clone();
            cx.listener(move |view, _: &creso_kit::ClickEvent, window, cx| {
                view.press(action(id.clone()), window, cx);
            })
        };
        let run = if running {
            button(
                "away-routine-stop",
                LucideIcon::Square,
                tr!("routines.routines.stop"),
            )
            .disabled(!works)
            .on_click(press(|id| RoutineAction::Stop { id }))
        } else {
            button(
                "away-routine-run",
                LucideIcon::Play,
                tr!("routines.routines.run_now"),
            )
            .disabled(!starts)
            .on_click(press(|id| RoutineAction::Run {
                id,
                request_id: unique_name(),
            }))
        };
        let pause = if routine.paused {
            button(
                "away-routine-resume",
                LucideIcon::Play,
                tr!("routines.routines.resume"),
            )
            .disabled(!starts)
            .on_click(press(|id| RoutineAction::Resume { id }))
        } else {
            button(
                "away-routine-pause",
                LucideIcon::Pause,
                tr!("routines.routines.pause"),
            )
            .disabled(!works)
            .on_click(press(|id| RoutineAction::Pause { id }))
        };
        let (edits, deletes) = (routine.id.clone(), routine.id.clone());
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap_1()
            .pt_1()
            .child(run)
            .child(pause)
            .child(
                button("away-routine-edit", LucideIcon::Pencil, tr!("common.edit"))
                    .disabled(!starts || self.opening)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.open_form(Some(edits.clone()), window, cx);
                    })),
            )
            .child(
                button(
                    "away-routine-chat",
                    LucideIcon::MessageSquare,
                    tr!("routines.routines.open_last_chat"),
                )
                .disabled(chat.is_none())
                .on_click(cx.listener(move |view, _, window, cx| {
                    if let Some(chat) = &chat {
                        view.open_chat(chat.clone(), window, cx);
                    }
                })),
            )
            .child(
                button(
                    "away-routine-delete",
                    LucideIcon::Trash,
                    tr!("common.delete"),
                )
                .disabled(!works || running)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.confirm_delete = Some(deletes.clone());
                    cx.notify();
                })),
            )
    }

    /// The one-time Full Auto warning, which the other computer remembers for the project.
    pub(super) fn render_confirm(cx: &Context<'_, Self>) -> AnyElement {
        let buttons = vec![
            Button::new("away-routines-confirm-cancel")
                .small()
                .ghost()
                .label(tr!("common.cancel"))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.confirming = false;
                    cx.notify();
                })),
            Button::new("away-routines-confirm-ok")
                .small()
                .danger()
                .label(tr!("routines.routines.i_understand_save_the_routine"))
                .on_click(cx.listener(|view, _, window, cx| view.confirm_full_auto(window, cx))),
        ];
        let card = question(
            card(cx).max_w(px(460.0)),
            tr!("routines.routines.agents_run_without_asking"),
            tr!("routines.routines.routines_run_agents_in_full_auto"),
            Some(tr!("routines.routines.this_confirmation_is_remembered_for")),
            buttons,
            cx,
        );
        backdrop("away-routines-confirm", 0.7, card, cx)
    }
}

fn render_delete(id: &str, cx: &Context<'_, AwayRoutinesView>) -> Div {
    let deleted = id.to_owned();
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .pt_1()
        .child(muted(
            tr!("routines.routines.delete_this_routine_its_chats_stay"),
            cx,
        ))
        .child(
            Button::new(element_id("away-routine-delete-cancel", id))
                .xsmall()
                .ghost()
                .label(tr!("common.cancel"))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.confirm_delete = None;
                    cx.notify();
                })),
        )
        .child(
            Button::new(element_id("away-routine-delete-ok", id))
                .xsmall()
                .danger()
                .label(tr!("common.delete"))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.confirm_delete = None;
                    let id = deleted.clone();
                    view.press(RoutineAction::Delete { id }, window, cx);
                })),
        )
}
