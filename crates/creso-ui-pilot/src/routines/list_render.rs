//! The routines list: one card per routine with its schedule in words, next run, paused state,
//! last result, its chats, and the actions; plus the full-auto warning.

use creso_core::clock::unix_secs_signed;
use creso_pilot::routine::{Routine, RunResult};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use jiff::tz::TimeZone;

use super::format::{next_run_label, result_tone, run_line};
use super::view::RoutinesView;
use creso_ui_shared::view_helpers::{Tone, badge, card, hint_row, muted};

/// A per-routine element id (`<key>-<routine id>`).
fn element_id(key: &str, id: &SharedString) -> ElementId {
    ElementId::Name(SharedString::from(format!("{key}-{id}")))
}

/// Widest the list grows on large screens.
const MAX_WIDTH_PX: f32 = 820.0;

impl RoutinesView {
    pub(super) fn render_list(&self, cx: &Context<'_, Self>) -> AnyElement {
        let project = self.project.read(cx);
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .max_w(px(MAX_WIDTH_PX));
        for err in project.error.iter().chain(&self.chat_error) {
            body = body.child(hint_row(LucideIcon::CircleAlert, err.clone(), cx));
        }
        match project.routines.as_deref() {
            // Could not be read: the error above says why, and nothing is saved over the file.
            None if project.error.is_some() => {}
            None => body = body.child(muted(tr!("routines.routines.loading_routines"), cx)),
            Some([]) => {
                body = body.child(muted(
                    tr!("routines.routines.no_routines_yet_a_routine_runs"),
                    cx,
                ));
            }
            Some(routines) => {
                let tz = TimeZone::system();
                let now = unix_secs_signed();
                for routine in routines {
                    body = body.child(self.render_routine(routine, &tz, now, cx));
                }
            }
        }
        div()
            .id("routines-view")
            .flex()
            .flex_col()
            .size_full()
            .gap_3()
            .px_6()
            .py_3()
            .child(Self::render_header(project.routines.is_some(), cx))
            .child(
                div()
                    .id("routines-scroll")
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

    /// Title row; "New routine" waits until the routines are loaded.
    fn render_header(loaded: bool, cx: &Context<'_, Self>) -> Div {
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
                Button::new("routines-new")
                    .small()
                    .primary()
                    .icon(Icon::new(LucideIcon::Plus).xsmall())
                    .label(tr!("routines.routines.new_routine"))
                    .disabled(!loaded)
                    .on_click(cx.listener(|view, _, window, cx| view.open_form(None, window, cx))),
            )
    }

    fn render_routine(
        &self,
        routine: &Routine,
        tz: &TimeZone,
        now: i64,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let running = routine.is_running();
        let mut title = div().flex().flex_row().items_center().gap_2().child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(routine.name.clone()),
        );
        if routine.paused {
            title = title.child(badge(tr!("routines.routines.paused"), Tone::Warning, cx));
        }
        if let Some(run) = routine.last_run() {
            title = title.child(badge(
                creso_i18n::library_text(run.result.label()),
                result_tone(run.result),
                cx,
            ));
        }
        let mut row = card(cx)
            .gap_1()
            .p_3()
            .child(title)
            .child(div().text_sm().child(super::describe::describe(
                &routine.schedule,
                self.twelve_hour,
            )))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(next_run_label(routine, now, tz, self.twelve_hour)),
            );
        if let Some(run) = routine.last_run() {
            row = row.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr!(
                        "routines.routines.last_run",
                        twelve_hour = run_line(run, now, tz, self.twelve_hour)
                    )),
            );
        }
        row = row.child(self.render_actions(routine, running, cx));
        if self.confirm_delete.as_deref() == Some(routine.id.as_str()) {
            row = row.child(Self::render_delete_confirm(&routine.id, cx));
        }
        if self.expanded.contains(&routine.id) {
            row = row.child(self.render_history(routine, tz, now, cx));
        }
        row
    }

    fn render_actions(&self, routine: &Routine, running: bool, cx: &Context<'_, Self>) -> Div {
        let id = SharedString::from(routine.id.clone());
        let paused = routine.paused;
        let last_chat = routine.chat_ids().next().map(ToOwned::to_owned);
        let history_open = self.expanded.contains(&routine.id);
        let button = |key: &'static str| Button::new(element_id(key, &id)).xsmall().ghost();
        let mut actions = div().flex().flex_row().flex_wrap().gap_1().pt_1();
        actions = if running {
            actions.child(
                button("routine-stop")
                    .icon(Icon::new(LucideIcon::Square).xsmall())
                    .label(tr!("routines.routines.stop"))
                    .on_click(Self::with_id(&id, cx, |view, id, _, cx| {
                        view.project.update(cx, |p, cx| p.stop_run(id, cx));
                    })),
            )
        } else {
            actions.child(
                button("routine-run")
                    .icon(Icon::new(LucideIcon::Play).xsmall())
                    .label(tr!("routines.routines.run_now"))
                    .on_click(Self::with_id(&id, cx, |view, id, _, cx| {
                        view.project.update(cx, |p, cx| p.start_run(id, false, cx));
                    })),
            )
        };
        actions
            .child(
                button("routine-pause")
                    .icon(
                        Icon::new(if paused {
                            LucideIcon::Play
                        } else {
                            LucideIcon::Pause
                        })
                        .xsmall(),
                    )
                    .label(if paused {
                        tr!("routines.routines.resume")
                    } else {
                        tr!("routines.routines.pause")
                    })
                    .on_click(Self::with_id(&id, cx, move |view, id, _, cx| {
                        view.project
                            .update(cx, |p, cx| p.set_paused(id, !paused, cx));
                    })),
            )
            .child(
                button("routine-edit")
                    .icon(Icon::new(LucideIcon::Pencil).xsmall())
                    .label(tr!("common.edit"))
                    .on_click(Self::with_id(&id, cx, |view, id, window, cx| {
                        view.open_form(Some(id), window, cx);
                    })),
            )
            .child(
                button("routine-chat")
                    .icon(Icon::new(LucideIcon::MessageSquare).xsmall())
                    .label(tr!("routines.routines.open_last_chat"))
                    .disabled(last_chat.is_none())
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if let Some(chat) = &last_chat {
                            view.open_chat(chat, window, cx);
                        }
                    })),
            )
            .child(
                button("routine-history")
                    .icon(Icon::new(LucideIcon::ListClock).xsmall())
                    .label(if history_open {
                        tr!("routines.routines.hide_runs")
                    } else {
                        tr!("routines.routines.show_runs")
                    })
                    .disabled(routine.history.is_empty())
                    .on_click(Self::with_id(&id, cx, |view, id, _, cx| {
                        if !view.expanded.remove(id) {
                            view.expanded.insert(id.to_owned());
                        }
                        cx.notify();
                    })),
            )
            .child(
                button("routine-delete")
                    .icon(Icon::new(LucideIcon::Trash).xsmall())
                    .label(tr!("common.delete"))
                    .disabled(running)
                    .on_click(Self::with_id(&id, cx, |view, id, _, cx| {
                        view.confirm_delete = Some(id.to_owned());
                        cx.notify();
                    })),
            )
    }

    /// A click handler for the routine `id`.
    fn with_id(
        id: &SharedString,
        cx: &Context<'_, Self>,
        f: impl Fn(&mut Self, &str, &mut gpui_kit::Window, &mut Context<'_, Self>) + 'static,
    ) -> impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut App) + 'static {
        let id = id.clone();
        cx.listener(move |view, _: &gpui_kit::ClickEvent, window, cx| f(view, &id, window, cx))
    }

    fn render_delete_confirm(id: &str, cx: &Context<'_, Self>) -> Div {
        let id = SharedString::from(id.to_owned());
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
                Button::new(element_id("routine-delete-cancel", &id))
                    .xsmall()
                    .ghost()
                    .label(tr!("common.cancel"))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.confirm_delete = None;
                        cx.notify();
                    })),
            )
            .child(
                Button::new(element_id("routine-delete-ok", &id))
                    .xsmall()
                    .danger()
                    .label(tr!("common.delete"))
                    .on_click(Self::with_id(&id, cx, |view, id, _, cx| {
                        view.confirm_delete = None;
                        view.expanded.remove(id);
                        view.project.update(cx, |p, cx| p.remove(id, cx));
                    })),
            )
    }

    fn render_history(
        &self,
        routine: &Routine,
        tz: &TimeZone,
        now: i64,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let mut list = div()
            .flex()
            .flex_col()
            .gap_1()
            .mt_1()
            .pt_1()
            .border_t_1()
            .border_color(theme.border);
        for (index, run) in routine.history.iter().enumerate().rev() {
            let chat = run.chat_ids.last().cloned();
            let key = SharedString::from(format!("{}-{index}", routine.id));
            let key = element_id("routine-run-chat", &key);
            list = list.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(badge(
                        creso_i18n::library_text(run.result.label()),
                        result_tone(run.result),
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(run_line(run, now, tz, self.twelve_hour)),
                    )
                    .when_some(chat, |row, chat| {
                        row.child(
                            Button::new(key)
                                .xsmall()
                                .ghost()
                                .label(if run.result == RunResult::Running {
                                    tr!("routines.routines.follow")
                                } else {
                                    tr!("routines.routines.open_chat")
                                })
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.open_chat(&chat, window, cx);
                                })),
                        )
                    }),
            );
        }
        list
    }

    /// The one-time full-auto warning of the project (the same as Creso Pilot's).
    pub(super) fn render_confirm(cx: &Context<'_, Self>) -> AnyElement {
        let theme = cx.theme();
        div()
            .id("routines-confirm")
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.background.opacity(0.7))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(460.0))
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .gap_2()
                    .shadow_lg()
                    .child(hint_row(
                        LucideIcon::TriangleAlert,
                        tr!("routines.routines.agents_run_without_asking"),
                        cx,
                    ))
                    .child(
                        div()
                            .text_sm()
                            .child(tr!("routines.routines.routines_run_agents_in_full_auto")),
                    )
                    .child(muted(
                        tr!("routines.routines.this_confirmation_is_remembered_for"),
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_1()
                            .child(
                                Button::new("routines-confirm-cancel")
                                    .small()
                                    .ghost()
                                    .label(tr!("common.cancel"))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.confirming = false;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("routines-confirm-ok")
                                    .small()
                                    .danger()
                                    .label(tr!("routines.routines.i_understand_save_the_routine"))
                                    .on_click(
                                        cx.listener(|view, _, _, cx| view.confirm_full_auto(cx)),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
