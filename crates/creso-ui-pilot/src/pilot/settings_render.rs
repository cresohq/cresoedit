//! Layout of the Pilot settings: a width-limited column of sections, each row with a label and
//! explanation on the left and its control on the right.

use creso_pilot::{FinishMode, MAX_PARALLEL, PLACEHOLDERS};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Selectable as _, Sizable};
use gpui_kit::{
    App, Context, Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, div, px,
};

use super::PilotProject;
use super::view::PilotView;
use super::view_settings::SettingsForm;
use creso_ui_shared::view_helpers::{card, muted};

/// Widest the settings column grows on large screens.
const MAX_WIDTH_PX: f32 = 760.0;
/// Width of the label column.
const LABEL_WIDTH_PX: f32 = 230.0;
/// One labeled row: label and explanation left, control right.
pub(super) fn row(
    label: &'static str,
    description: impl Into<SharedString>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_4()
        .py_1()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .w(px(LABEL_WIDTH_PX))
                .child(div().text_sm().child(label))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(description.into()),
                ),
        )
        .child(div().flex().flex_1().min_w(px(0.0)).child(control))
}

/// Titled card holding a group of rows.
pub(super) fn section(title: &'static str, cx: &App) -> Div {
    card(cx).gap_1().p_3().child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .pb_1()
            .child(title),
    )
}

impl PilotView {
    pub(super) fn render_settings(
        &self,
        form: &SettingsForm,
        pilot: &PilotProject,
        cx: &Context<'_, Self>,
    ) -> Div {
        let project = pilot
            .project
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        div()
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
                        div()
                            .flex_1()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Settings for {project}")),
                    )
                    .child(creso_ui_shared::documentation::pilot_docs_button(
                        "pilot-settings-docs",
                    ))
                    .child(Self::save_buttons("pilot-settings-top", cx)),
            )
            .child(Self::render_providers(form, cx))
            .child(self.render_issue_settings(form, cx))
            .child(Self::render_workflow_settings(pilot, cx))
            .child(Self::render_safety_settings(form, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .child(Self::save_buttons("pilot-settings-bottom", cx)),
            )
    }

    /// Cancel and Save, shown above and below the settings so saving needs no scrolling.
    fn save_buttons(id: &'static str, cx: &Context<'_, Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .gap_1()
            .child(
                Button::new((id, 0_usize))
                    .small()
                    .ghost()
                    .label("Cancel")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.toggle_settings(window, cx);
                    })),
            )
            .child(
                Button::new((id, 1_usize))
                    .small()
                    .primary()
                    .label("Save")
                    .on_click(cx.listener(|view, _, _, cx| view.save_form(cx))),
            )
    }

    fn render_issue_settings(&self, form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let finish = form.draft.finish;
        let finish_button = |id: &'static str, mode: FinishMode| {
            Button::new(id)
                .xsmall()
                .ghost()
                .selected(finish == mode)
                .label(mode.label())
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit_draft(|form| form.draft.finish = mode, cx);
                }))
        };
        section("Issues", cx)
            .child(row(
                "Pickup label",
                "Open issues with this label are worked on.",
                self.pickup_label_control(form, cx),
                cx,
            ))
            .child(row(
                "Base branch",
                "Worktrees start from it; PRs and merges target it.",
                Self::base_branch_menu(form, cx),
                cx,
            ))
            .child(row(
                "When an issue is done",
                "The agent opens a PR, or the Pilot merges once checks pass.",
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(finish_button("pilot-finish-pr", FinishMode::OpenPr))
                    .child(finish_button(
                        "pilot-finish-merge",
                        FinishMode::MergeIntoBase,
                    )),
                cx,
            ))
            .child(row(
                "Parallel issues",
                "Each running issue gets its own worktree and slot; see Template for build folders.",
                Self::parallel_stepper(form.draft.max_parallel(), cx),
                cx,
            ))
            .child(row(
                "Retry interval",
                "How often to try again when no provider is available.",
                Self::retry_stepper(form.draft.retry_minutes, cx),
                cx,
            ))
            .child(row(
                "Template",
                "Ready-made variables for the kind of project; your own templates work in every project.",
                Self::render_template_control(form, cx),
                cx,
            ))
            .child(row(
                "Environment variables",
                "KEY=value per line for agent runs; {project} is the project folder, {slot} the run's slot (1–4).",
                div().w_full().child(Textarea::new(&form.env)),
                cx,
            ))
    }

    fn render_workflow_settings(pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
        let custom = pilot.workflow.is_some();
        section("Workflow prompt", cx)
            .child(row(
                "Prompt",
                if custom {
                    "Custom: workflow.md in the project's Pilot folder."
                } else {
                    "Built-in default. Edit it to adapt it to this project."
                },
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(
                        Button::new("pilot-workflow-edit")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::FileText).xsmall())
                            .label("Edit in editor")
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.edit_workflow(window, cx);
                            })),
                    )
                    .child(
                        Button::new("pilot-workflow-reset")
                            .xsmall()
                            .ghost()
                            .label("Reset to default")
                            .disabled(!custom)
                            .on_click(cx.listener(|view, _, _, cx| view.reset_workflow(cx))),
                    ),
                cx,
            ))
            .child(muted(
                format!(
                    "Changes apply from the next issue. Placeholders: {}",
                    PLACEHOLDERS.join(" ")
                ),
                cx,
            ))
    }

    fn render_safety_settings(form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let draft = &form.draft;
        section("Notifications and safety", cx)
            .child(row(
                "Desktop notifications",
                "When an issue ends, the queue is empty, or no provider is available.",
                Switch::new("pilot-notifications")
                    .small()
                    .checked(draft.notifications)
                    .on_change(cx.listener(|view, on: &bool, _, cx| {
                        let on = *on;
                        view.edit_draft(|f| f.draft.notifications = on, cx);
                    })),
                cx,
            ))
            .child(row(
                "Full-auto confirmation",
                if draft.full_auto_confirmed {
                    "Confirmed for this project."
                } else {
                    "Asked before the first Play."
                },
                Button::new("pilot-revoke")
                    .xsmall()
                    .ghost()
                    .label("Revoke")
                    .disabled(!draft.full_auto_confirmed)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit_draft(|f| f.draft.full_auto_confirmed = false, cx);
                    })),
                cx,
            ))
    }

    /// Parallel issues: − / count / +, within `1..=MAX_PARALLEL`.
    fn parallel_stepper(count: usize, cx: &Context<'_, Self>) -> Div {
        let max = usize::from(MAX_PARALLEL);
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                Button::new("pilot-parallel-less")
                    .xsmall()
                    .ghost()
                    .label("−")
                    .disabled(count <= 1)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit_draft(
                            |f| f.draft.max_parallel = step_parallel(&f.draft, false),
                            cx,
                        );
                    })),
            )
            .child(div().w(px(56.0)).text_sm().child(count.to_string()))
            .child(
                Button::new("pilot-parallel-more")
                    .xsmall()
                    .ghost()
                    .label("+")
                    .disabled(count >= max)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit_draft(
                            |f| f.draft.max_parallel = step_parallel(&f.draft, true),
                            cx,
                        );
                    })),
            )
    }

    fn retry_stepper(retry: u32, cx: &Context<'_, Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                Button::new("pilot-retry-less")
                    .xsmall()
                    .ghost()
                    .label("−")
                    .disabled(retry <= 1)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit_draft(
                            |f| {
                                f.draft.retry_minutes =
                                    f.draft.retry_minutes.saturating_sub(1).max(1);
                            },
                            cx,
                        );
                    })),
            )
            .child(div().w(px(56.0)).text_sm().child(format!("{retry} min")))
            .child(
                Button::new("pilot-retry-more")
                    .xsmall()
                    .ghost()
                    .label("+")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit_draft(
                            |f| f.draft.retry_minutes = (f.draft.retry_minutes + 1).min(240),
                            cx,
                        );
                    })),
            )
    }

    /// Base branch: the repository default or one of its branches.
    fn base_branch_menu(form: &SettingsForm, cx: &Context<'_, Self>) -> impl IntoElement {
        let current = form.draft.base_branch.clone();
        let branches = form.branches.clone();
        let view = cx.weak_entity();
        let label = current
            .clone()
            .unwrap_or_else(|| String::from("Repository default branch"));
        Button::new("pilot-base-branch")
            .xsmall()
            .outline()
            .label(format!("{label} ▾"))
            .dropdown_menu(move |mut menu, _, _| {
                let choices = std::iter::once(None)
                    .chain(branches.iter().flatten().map(|name| Some(name.clone())));
                for choice in choices {
                    let text = choice
                        .clone()
                        .unwrap_or_else(|| String::from("Repository default branch"));
                    let checked = choice == current;
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(text).checked(checked).on_click(
                        move |_, _, cx| {
                            let choice = choice.clone();
                            let _ = view.update(cx, |view, cx| {
                                view.edit_draft(|form| form.draft.base_branch = choice, cx);
                            });
                        },
                    ));
                }
                if branches.is_none() {
                    menu = menu.item(PopupMenuItem::new("Loading branches…").disabled(true));
                }
                menu
            })
    }
}

/// The parallel-issues value after one click, kept in `1..=MAX_PARALLEL`.
fn step_parallel(settings: &creso_pilot::PilotSettings, up: bool) -> u8 {
    let current = u8::try_from(settings.max_parallel()).unwrap_or(MAX_PARALLEL);
    if up {
        current.saturating_add(1).min(MAX_PARALLEL)
    } else {
        current.saturating_sub(1).max(1)
    }
}

#[cfg(test)]
mod tests {
    use creso_pilot::PilotSettings;

    use super::step_parallel;

    #[test]
    fn parallel_steps_stay_between_one_and_four() {
        let with = |max_parallel| PilotSettings {
            max_parallel,
            ..PilotSettings::default()
        };
        assert_eq!(step_parallel(&with(1), false), 1);
        assert_eq!(step_parallel(&with(1), true), 2);
        assert_eq!(step_parallel(&with(4), true), 4);
        assert_eq!(step_parallel(&with(0), true), 2, "0 counts as 1");
        assert_eq!(step_parallel(&with(9), false), 3, "9 counts as 4");
    }
}
