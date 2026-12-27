//! Rendering of the Run Task picker (task list and add/edit form).

use std::path::Path;

use creso_projects::ProjectTask;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Disableable as _, Sizable};
use gpui_kit::{
    AnyElement, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::TasksLoad;
use super::picker::{TaskForm, TaskPicker, TaskPickerEvent};

const CARD_WIDTH_PX: f32 = 560.0;
const LIST_MAX_HEIGHT_PX: f32 = 360.0;

impl Render for TaskPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("TaskPicker");
        let theme = cx.theme();
        let (title, hint) = match &self.form {
            Some(form) if form.editing.is_some() => (
                tr!("tasks.picker_view.edit_task"),
                tr!("tasks.picker_view.enter_to_save_esc_to_go"),
            ),
            Some(_) => (
                tr!("tasks.picker_view.add_task"),
                tr!("tasks.picker_view.enter_to_save_esc_to_go"),
            ),
            None => (
                tr!("tasks.picker_view.run_task"),
                tr!("tasks.picker_view.enter_to_run_esc"),
            ),
        };
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_4()
            .py_2p5()
            .border_b_1()
            .border_color(theme.border)
            .child(div().text_sm().child(title))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(hint),
            );
        let body = self
            .form
            .as_ref()
            .map_or_else(|| self.render_list(cx), |form| Self::render_form(form, cx));
        div()
            .id("task-picker-card")
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .w(px(CARD_WIDTH_PX))
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_xl()
            .shadow_xl()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(body)
    }
}

/// Status/empty-state message shown in the Run Task picker list.
///
/// Only `TasksLoad::Loaded` allows task rows to be listed and run; pending and failed reloads
/// always report their load state instead of exposing stale commands.
pub(super) fn picker_list_message(
    root: Option<&Path>,
    load: &TasksLoad,
    task_count: usize,
    visible_count: usize,
) -> Option<String> {
    match (root, load) {
        (None, _) => Some(tr!("tasks.picker_view.open_a_project_folder_to_save").to_owned()),
        (_, TasksLoad::Failed(err)) => {
            Some(tr!("tasks.picker_view.could_not_read_the_tasks_file", err))
        }
        (_, TasksLoad::Loading | TasksLoad::Idle) => {
            Some(tr!("tasks.picker_view.loading_tasks").to_owned())
        }
        (Some(_), TasksLoad::Loaded) if task_count == 0 => {
            Some(tr!("tasks.picker_view.no_tasks_yet_add_one_to").to_owned())
        }
        (Some(_), TasksLoad::Loaded) if visible_count == 0 => {
            Some(tr!("tasks.picker_view.no_task_matches_the_filter").to_owned())
        }
        (Some(_), TasksLoad::Loaded) => None,
    }
}

impl TaskPicker {
    fn render_list(&self, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let state = self.tasks.read(cx);
        let visible = self.visible_indices(cx);
        let selected = self.selected.min(visible.len().saturating_sub(1));
        let message = picker_list_message(
            state.root(),
            state.load_state(),
            state.tasks().len(),
            visible.len(),
        );

        let mut list = div()
            .id("task-picker-list")
            .flex()
            .flex_col()
            .gap_0p5()
            .p_2()
            .max_h(px(LIST_MAX_HEIGHT_PX))
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        if state.is_loaded() {
            for (row, &index) in visible.iter().enumerate() {
                if let Some(task) = state.tasks().get(index) {
                    list = list.child(self.render_row(row, index, task, row == selected, cx));
                }
            }
        }
        if let Some(message) = message {
            list = list.child(
                div()
                    .px_3()
                    .py_3()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(message),
            );
        }
        if let Some(err) = state.save_error() {
            list = list.child(
                div()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .text_color(theme.danger)
                    .child(err.to_owned()),
            );
        }

        let has_root = state.root().is_some();
        let mut footer = div()
            .flex()
            .flex_row()
            .justify_between()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme.border);
        if has_root {
            footer = footer
                .child(
                    Button::new("task-picker-add")
                        .small()
                        .primary()
                        .label(tr!("tasks.picker_view.add_task"))
                        .disabled(!state.is_editable())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_form(None, window, cx);
                        })),
                )
                .child(
                    Button::new("task-picker-open-file")
                        .small()
                        .ghost()
                        .label(tr!("tasks.picker_view.open_tasks_file"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(TaskPickerEvent::OpenTasksFile);
                        })),
                );
        }

        div()
            .flex()
            .flex_col()
            .child(div().px_3().pt_3().child(Input::new(&self.filter)))
            .child(list)
            .child(footer)
    }

    fn render_row(
        &self,
        row: usize,
        index: usize,
        task: &ProjectTask,
        is_selected: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let selected_surface = theme.sidebar_accent;
        let arming = self.confirm_delete.as_ref() == Some(&task.name);
        let editable = self.can_edit(cx);
        div()
            .id(("task-picker-row", index))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .bg(if is_selected {
                selected_surface
            } else {
                theme.popover
            })
            .hover(move |s| s.bg(selected_surface))
            .on_click(cx.listener(move |this, _, _, cx| this.run_row(row, cx)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.0))
                    .flex_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(task.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(task.command.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .flex_shrink_0()
                    .child(
                        Button::new(("task-picker-edit", index))
                            .xsmall()
                            .ghost()
                            .label(tr!("common.edit"))
                            .disabled(!editable)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_form(Some(index), window, cx);
                            })),
                    )
                    .child(
                        Button::new(("task-picker-delete", index))
                            .xsmall()
                            .ghost()
                            .label(if arming {
                                tr!("tasks.picker_view.confirm_delete")
                            } else {
                                tr!("common.delete")
                            })
                            .disabled(!editable)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.delete_clicked(index, cx);
                            })),
                    ),
            )
    }

    fn render_form(form: &TaskForm, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let field = |label: &'static str, input: &Entity<InputState>| -> AnyElement {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(Input::new(input))
                .into_any_element()
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(field("Name", &form.name))
            .child(field("Command (runs in your shell)", &form.command))
            .child(field("Working directory", &form.cwd))
            .child(field("Environment variables", &form.env));
        if let Some(err) = &form.error {
            body = body.child(div().text_xs().text_color(theme.danger).child(err.clone()));
        }
        body.child(
            div()
                .flex()
                .flex_row()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("task-form-cancel")
                        .small()
                        .ghost()
                        .label(tr!("common.cancel"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_form(window, cx);
                        })),
                )
                .child(
                    Button::new("task-form-save")
                        .small()
                        .primary()
                        .label(tr!("common.save"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.save_form(window, cx);
                        })),
                ),
        )
    }
}
