//! Layout of the create/edit form: name and prompt, the repeat picker (quick choices and
//! **Custom…**), and how runs start.

use creso_pilot::routine::RoutineFolder;
use creso_pilot::routine::calendar::Weekday;
use creso_pilot::routine::schedule::{QuickRepeat, RepeatUnit};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Icon, Selectable as _, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div, px,
};

use super::form::RoutineForm;
use super::form_fields::{EndsChoice, QUICK_CHOICES, quick_label};
use super::view::RoutinesView;
use creso_ui_shared::view_helpers::{card, hint_row, muted};

/// Widest the form grows on large screens.
const MAX_WIDTH_PX: f32 = 760.0;
/// Width of the label column.
const LABEL_WIDTH_PX: f32 = 150.0;

/// One labeled row: label left, control right.
fn row(label: &'static str, control: impl IntoElement, cx: &App) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_3()
        .py_1()
        .child(
            div()
                .flex_shrink_0()
                .w(px(LABEL_WIDTH_PX))
                .pt_0p5()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(label),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .gap_1()
                .child(control),
        )
}

fn section(title: &'static str, cx: &App) -> Div {
    card(cx).gap_1().p_3().child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .pb_1()
            .child(title),
    )
}

/// A narrow text field.
fn field(state: &Entity<gpui_kit::component::input::InputState>, width: f32) -> Div {
    div().w(px(width)).child(Input::new(state).small())
}

fn pill(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Button {
    Button::new(id)
        .xsmall()
        .ghost()
        .selected(selected)
        .label(label)
}

impl RoutinesView {
    pub(super) fn render_form(&self, form: &RoutineForm, cx: &Context<'_, Self>) -> AnyElement {
        let title = if form.editing.is_some() {
            "Edit routine"
        } else {
            "New routine"
        };
        let mut column = div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .max_w(px(MAX_WIDTH_PX))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("routine-form-back")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::ChevronLeft).xsmall())
                            .label("Back")
                            .tooltip("Close without saving")
                            .on_click(cx.listener(|view, _, _, cx| view.close_form(cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    ),
            )
            .child(
                section("Routine", cx)
                    .child(row("Name", Input::new(&form.name).small(), cx))
                    .child(row("Prompt", Textarea::new(&form.prompt), cx)),
            )
            .child(self.render_schedule(form, cx))
            .child(Self::render_run_settings(form, cx));
        if let Some(err) = &form.error {
            column = column.child(hint_row(LucideIcon::CircleAlert, err.clone(), cx));
        }
        column = column.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_1()
                .child(
                    Button::new("routine-form-cancel")
                        .small()
                        .ghost()
                        .label("Cancel")
                        .on_click(cx.listener(|view, _, _, cx| view.close_form(cx))),
                )
                .child(
                    Button::new("routine-form-save")
                        .small()
                        .primary()
                        .label("Save")
                        .on_click(cx.listener(|view, _, _, cx| view.save_form(cx))),
                ),
        );
        div()
            .id("routine-form-scroll")
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .px_6()
            .py_3()
            .overflow_y_scroll()
            .child(column)
            .into_any_element()
    }

    fn render_schedule(&self, form: &RoutineForm, cx: &Context<'_, Self>) -> Div {
        let mut quick = div().flex().flex_row().flex_wrap().gap_1();
        for choice in QUICK_CHOICES {
            let label = quick_label(choice, &form.quick_schedule, form.today);
            quick = quick.child(
                pill(
                    ("routine-quick", choice as usize),
                    label,
                    form.quick == choice,
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    if let Some(form) = view.form.as_mut() {
                        form.pick_quick(choice, window, cx);
                        cx.notify();
                    }
                })),
            );
        }
        let time = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(field(&form.hour, 52.0))
            .child(":")
            .child(field(&form.minute, 52.0))
            .child(muted("local time", cx));
        let mut section = section("Schedule", cx)
            .child(row("Repeat", quick, cx))
            .child(row("At", time, cx));
        if form.quick == QuickRepeat::Custom {
            section = section
                .child(row("Repeat every", Self::render_every(form, cx), cx))
                .child(row("Starts", field(&form.start, 120.0), cx))
                .child(row("Ends", Self::render_ends(form, cx), cx));
        }
        let preview = match form.collect(cx) {
            Ok(result) => result.schedule.describe(self.twelve_hour),
            Err(err) => err,
        };
        section.child(row("Runs", muted(preview, cx), cx))
    }

    fn render_every(form: &RoutineForm, cx: &Context<'_, Self>) -> Div {
        let mut units = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(field(&form.every, 60.0));
        for unit in RepeatUnit::ALL {
            units = units.child(
                pill(
                    ("routine-unit", unit as usize),
                    unit.label(),
                    form.unit == unit,
                )
                .on_click(cx.listener(move |view, _, _, cx| view.edit_form(|f| f.unit = unit, cx))),
            );
        }
        let mut out = div().flex().flex_col().gap_1().child(units);
        match form.unit {
            RepeatUnit::Weeks => {
                let mut days = div().flex().flex_row().flex_wrap().gap_1();
                for day in Weekday::ALL {
                    days = days.child(
                        pill(
                            ("routine-weekday", usize::from(day.index())),
                            day.short(),
                            form.weekdays.contains(day),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_form(|f| f.weekdays = f.weekdays.toggled(day), cx);
                        })),
                    );
                }
                out = out.child(days);
            }
            RepeatUnit::Months => {
                out = out.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(muted("On day", cx))
                        .child(field(&form.month_day, 60.0))
                        .child(muted("(short months: their last day)", cx)),
                );
            }
            RepeatUnit::Days | RepeatUnit::Years => {}
        }
        out
    }

    fn render_ends(form: &RoutineForm, cx: &Context<'_, Self>) -> Div {
        let mut choices = div().flex().flex_row().items_center().gap_1();
        for (index, ends) in EndsChoice::ALL.into_iter().enumerate() {
            choices = choices.child(
                pill(("routine-ends", index), ends.label(), form.ends == ends).on_click(
                    cx.listener(move |view, _, _, cx| view.edit_form(|f| f.ends = ends, cx)),
                ),
            );
        }
        match form.ends {
            EndsChoice::Never => {}
            EndsChoice::OnDate => choices = choices.child(field(&form.end_date, 120.0)),
            EndsChoice::AfterRuns => {
                choices = choices
                    .child(field(&form.end_runs, 60.0))
                    .child(muted("runs", cx));
            }
        }
        choices
    }

    fn render_run_settings(form: &RoutineForm, cx: &Context<'_, Self>) -> Div {
        let folder = |id: &'static str, choice: RoutineFolder| {
            pill(id, choice.label(), form.folder == choice).on_click(
                cx.listener(move |view, _, _, cx| view.edit_form(|f| f.folder = choice, cx)),
            )
        };
        let folder_hint = match form.folder {
            RoutineFolder::Project => "The agent works in the project folder itself.",
            RoutineFolder::Worktree => {
                "Each run starts a fresh worktree from the latest base branch, like a Pilot \
                 issue. The previous run's worktree is replaced; its commits stay on its branch."
            }
        };
        let catch_up = Switch::new("routine-catch-up")
            .small()
            .checked(form.catch_up)
            .accessibility_label(String::from("Catch up a missed run"))
            .on_change(cx.listener(|view, checked: &bool, _, cx| {
                let checked = *checked;
                view.edit_form(|f| f.catch_up = checked, cx);
            }));
        section("Each run", cx)
            .child(muted(
                "Each run starts a new chat in full-auto mode. If the provider fails or hits \
                 its usage limit, Creso Pilot's providers take over; if all are exhausted, the \
                 run is skipped.",
                cx,
            ))
            .child(row("Agent", Self::render_provider_pickers(form, cx), cx))
            .child(row(
                "Works in",
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_1()
                            .child(folder("routine-folder-project", RoutineFolder::Project))
                            .child(folder("routine-folder-worktree", RoutineFolder::Worktree)),
                    )
                    .child(muted(folder_hint, cx)),
                cx,
            ))
            .child(row(
                "Catch up a missed run",
                div().flex().flex_col().gap_1().child(catch_up).child(muted(
                    "On: when CresoEdit starts after missed times, the routine runs once. \
                         Off: missed times are skipped.",
                    cx,
                )),
                cx,
            ))
    }
}
