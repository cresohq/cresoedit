//! Drawing of Settings → Creso Pilot; its pages share one draft.

use creso_pilot::{
    DESKTOP_NOTIFICATIONS, FinishMode, MAX_PARALLEL, MergedRemoteBranch, PLACEHOLDERS,
};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable};
use gpui_kit::{
    App, Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement, Render,
    SharedString, Styled, Window, div, px,
};

use super::PilotProject;
use super::settings_editor::{PilotSettingsEditor, SettingsForm};
use super::settings_pages::PilotSettingsPage;
use crate::WindowAction;
use creso_ui_shared::render_span;
use creso_ui_shared::view_helpers::{card, hint_row, muted};

fn row(
    label: &'static str,
    description: impl Into<SharedString>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .py_1()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_grow(1.)
                .flex_basis(px(236.))
                .min_w(px(0.))
                .child(div().text_sm().child(label))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(description.into()),
                ),
        )
        .child(
            div()
                .flex()
                .flex_grow(1.)
                .flex_basis(px(280.))
                .min_w(px(0.))
                .child(control),
        )
}

/// Titled card holding a group of rows.
pub(super) fn section(title: &'static str, cx: &App) -> Div {
    card(cx).gap_3().p_4().child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .pb_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(title),
    )
}

impl Render for PilotSettingsEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("PilotSettingsEditor");
        let pilot = self.pilot.read(cx);
        let mut root = div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .min_w(px(0.))
            .child(self.render_header(pilot, cx));
        if let Some(err) = &pilot.error {
            root = root.child(hint_row(LucideIcon::CircleAlert, err.clone(), cx));
        }
        let Some(form) = self.form.as_ref() else {
            return root.child(muted(tr!("pilot.pilot.loading_pilot_settings"), cx));
        };
        root.child(self.render_tabs(cx)).child(match self.page {
            PilotSettingsPage::Providers => Self::render_providers(form, cx),
            PilotSettingsPage::Issues => self.render_issue_settings(form, cx),
            PilotSettingsPage::Environment => Self::render_environment(form, cx),
            PilotSettingsPage::Workflow => Self::render_workflow_settings(pilot, cx),
            PilotSettingsPage::Safety => Self::render_safety_settings(form, cx),
        })
    }
}

impl PilotSettingsEditor {
    /// Project name, links, and Cancel/Save, which apply to the entire draft.
    fn render_header(&self, pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
        let project = pilot
            .project
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let dirty = self.form.as_ref().is_some_and(SettingsForm::is_dirty);
        div()
            .flex()
            .flex_row()
            .items_center()
            .flex_wrap()
            .gap_1()
            .child(
                div()
                    .flex_grow(1.)
                    .flex_basis(px(180.))
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_sm().child(project))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(if dirty {
                                tr!("pilot.pilot.unsaved_changes")
                            } else {
                                tr!("pilot.pilot.applies_to_this_project_only")
                            }),
                    ),
            )
            .child(
                Button::new("pilot-settings-open-pilot")
                    .xsmall()
                    .ghost()
                    .label(tr!("pilot.pilot.open_pilot"))
                    .on_click(cx.listener(|editor, _, window, cx| {
                        editor.host.dispatch(WindowAction::OpenPilot, window, cx);
                    })),
            )
            .child(creso_ui_shared::documentation::pilot_docs_button(
                "pilot-settings-docs",
            ))
            .child(
                Button::new("pilot-settings-cancel")
                    .debug_selector(|| String::from("pilot-settings-cancel"))
                    .small()
                    .ghost()
                    .label(tr!("common.cancel"))
                    .disabled(!dirty)
                    .on_click(cx.listener(|editor, _, window, cx| editor.cancel(window, cx))),
            )
            .child(
                Button::new("pilot-settings-save")
                    .debug_selector(|| String::from("pilot-settings-save"))
                    .small()
                    .primary()
                    .label(tr!("common.save"))
                    .disabled(!dirty)
                    .on_click(cx.listener(|editor, _, _, cx| editor.save(cx))),
            )
    }

    fn render_tabs(&self, cx: &Context<'_, Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_1()
            .children(PilotSettingsPage::ALL.map(|page| {
                let title = page.title();
                let button = Button::new(SharedString::from(format!("pilot-settings-{title}")))
                    .debug_selector(|| format!("pilot-settings-{title}"))
                    .small()
                    .label(title);
                if page == self.page {
                    button.primary()
                } else {
                    button
                        .ghost()
                        .on_click(cx.listener(move |editor, _, _, cx| editor.show_page(page, cx)))
                }
            }))
    }

    fn render_issue_settings(&self, form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let finish = form.draft.finish;
        let finish_button = |id: &'static str, mode: FinishMode| {
            let button = Button::new(id).xsmall();
            (if finish == mode {
                button.primary()
            } else {
                button.outline()
            })
            .label(creso_i18n::library_text(mode.label()))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.edit_draft(|form| form.draft.finish = mode, cx);
            }))
        };
        section(tr!("pilot.pilot.issue_processing"), cx)
            .child(row(
                tr!("pilot.pilot.pickup_label"),
                tr!("pilot.pilot.open_issues_with_this_label_are"),
                self.pickup_label_control(form, cx),
                cx,
            ))
            .child(row(
                tr!("pilot.pilot.base_branch"),
                tr!("pilot.pilot.worktrees_start_from_it_prs_and"),
                self.base_branch_menu(form, cx),
                cx,
            ))
            .child(row(
                tr!("pilot.pilot.when_an_issue_is_done"),
                tr!("pilot.pilot.the_agent_opens_a_pr_or"),
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_1()
                    .child(finish_button("pilot-finish-pr", FinishMode::OpenPr))
                    .child(finish_button(
                        "pilot-finish-merge",
                        FinishMode::MergeIntoBase,
                    )),
                cx,
            ))
            .child(row(
                tr!("pilot.pilot.delete_remote_branch_after_merge"),
                tr!("pilot.pilot.removes_the_issue_branch_from_the"),
                Switch::new("pilot-delete-remote-branch")
                    .small()
                    .checked(form.draft.merged_remote_branch == MergedRemoteBranch::Delete)
                    .disabled(finish != FinishMode::MergeIntoBase)
                    .on_change(cx.listener(|view, on: &bool, _, cx| {
                        let choice = if *on {
                            MergedRemoteBranch::Delete
                        } else {
                            MergedRemoteBranch::Keep
                        };
                        view.edit_draft(|f| f.draft.merged_remote_branch = choice, cx);
                    })),
                cx,
            ))
            .child(row(
                tr!("pilot.pilot.parallel_issues"),
                tr!("pilot.pilot.each_issue_gets_its_own_worktree"),
                Self::parallel_stepper(form.draft.max_parallel(), cx),
                cx,
            ))
            .child(row(
                tr!("pilot.pilot.checks_one_at_a_time"),
                tr!("pilot.pilot.runs_on_this_computer_build_and"),
                Switch::new("pilot-checks-gate")
                    .small()
                    .checked(form.draft.checks_one_at_a_time)
                    .on_change(cx.listener(|view, on: &bool, _, cx| {
                        let on = *on;
                        view.edit_draft(|f| f.draft.checks_one_at_a_time = on, cx);
                    })),
                cx,
            ))
            .child(row(
                tr!("pilot.pilot.retry_interval"),
                tr!("pilot.pilot.how_often_to_try_again_when"),
                Self::retry_stepper(form.draft.retry_minutes, cx),
                cx,
            ))
    }
    fn render_environment(form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        section(tr!("pilot.pilot.run_environment"), cx)
            .child(row(
                tr!("pilot.pilot.template"),
                tr!("pilot.pilot.reuse_environment_variables_across"),
                Self::render_template_control(form, cx),
                cx,
            ))
            .child(
                div()
                    .text_sm()
                    .child(tr!("pilot.pilot.environment_variables")),
            )
            .child(div().w_full().child(Textarea::new(&form.env)))
            .child(muted(tr_template!("pilot.pilot.environment_hint"), cx))
    }

    fn render_workflow_settings(pilot: &PilotProject, cx: &Context<'_, Self>) -> Div {
        let custom = pilot.workflow.is_some();
        section(tr!("pilot.pilot.workflow_prompt"), cx)
            .child(row(
                tr!("pilot.pilot.prompt"),
                if custom {
                    tr!("pilot.pilot.custom_workflow_md_in_the_projects")
                } else {
                    tr!("pilot.pilot.built_in_default_edit_it_to")
                },
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        Button::new("pilot-workflow-edit")
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(LucideIcon::FileText).xsmall())
                            .label(tr!("pilot.pilot.edit_in_editor"))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.edit_workflow(window, cx);
                            })),
                    )
                    .child(
                        Button::new("pilot-workflow-reset")
                            .xsmall()
                            .ghost()
                            .label(tr!("pilot.pilot.reset_to_default"))
                            .disabled(!custom)
                            .on_click(cx.listener(|view, _, _, cx| view.reset_workflow(cx))),
                    ),
                cx,
            ))
            .child(muted(
                tr!(
                    "pilot.pilot.changes_apply_from_the_next_issue",
                    placeholders = PLACEHOLDERS.join(" ")
                ),
                cx,
            ))
    }

    fn render_safety_settings(form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let draft = &form.draft;
        section(tr!("pilot.pilot.notifications_and_safety"), cx)
            .child(row(
                tr!("pilot.pilot.desktop_notifications"),
                if DESKTOP_NOTIFICATIONS {
                    tr!("pilot.pilot.when_an_issue_ends_the_queue")
                } else {
                    tr!("pilot.pilot.not_available_on_windows_yet")
                },
                Switch::new("pilot-notifications")
                    .small()
                    .disabled(!DESKTOP_NOTIFICATIONS)
                    .checked(draft.notifications)
                    .on_change(cx.listener(|view, on: &bool, _, cx| {
                        let on = *on;
                        view.edit_draft(|f| f.draft.notifications = on, cx);
                    })),
                cx,
            ))
            .child(row(
                tr!("pilot.pilot.full_auto_confirmation"),
                if draft.full_auto_confirmed {
                    tr!("pilot.pilot.confirmed_for_this_project")
                } else {
                    tr!("pilot.pilot.asked_before_the_first_play")
                },
                Button::new("pilot-revoke")
                    .xsmall()
                    .ghost()
                    .label(tr!("pilot.pilot.revoke"))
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
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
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
            .child(
                div()
                    .min_w(px(48.))
                    .text_center()
                    .whitespace_nowrap()
                    .text_sm()
                    .child(count.to_string()),
            )
            .child(
                Button::new("pilot-parallel-more")
                    .debug_selector(|| String::from("pilot-parallel-more"))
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
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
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
            .child(
                div()
                    .min_w(px(48.))
                    .text_center()
                    .whitespace_nowrap()
                    .text_sm()
                    .child(tr!("pilot.pilot.min", retry)),
            )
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
    fn base_branch_menu(&self, form: &SettingsForm, cx: &Context<'_, Self>) -> impl IntoElement {
        let current = form.draft.base_branch.clone();
        let branches = self.branches.clone();
        let view = cx.weak_entity();
        let label = current
            .clone()
            .unwrap_or_else(|| String::from(tr!("pilot.pilot.repository_default_branch")));
        Button::new("pilot-base-branch")
            .xsmall()
            .outline()
            .max_w_full()
            .tooltip(label.clone())
            .label(format!("{label} ▾"))
            .dropdown_menu(move |mut menu, _, _| {
                let choices = std::iter::once(None)
                    .chain(branches.iter().flatten().map(|name| Some(name.clone())));
                for choice in choices {
                    let text = choice.clone().unwrap_or_else(|| {
                        String::from(tr!("pilot.pilot.repository_default_branch"))
                    });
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
                    menu = menu.item(
                        PopupMenuItem::new(tr!("pilot.pilot.loading_branches")).disabled(true),
                    );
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
