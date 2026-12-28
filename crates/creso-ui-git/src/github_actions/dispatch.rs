//! Rendering of the "Run workflow" form: workflow, ref, inputs, and the confirmation.

use creso_github::{InputKind, WorkflowInput};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::input::Input;
use creso_kit::component::{ActiveTheme, Disableable as _, Selectable as _, Sizable};
use creso_kit::{
    AnyElement, Context, Div, FontWeight, IntoElement, ParentElement, SharedString, Styled, div,
};

use super::model::DispatchModel;
use super::view::ActionsView;
use crate::pull_requests::model::{Loadable, Tone};
use creso_ui_shared::view_helpers::{card, hint_row, muted, section_title, tone_color};

impl ActionsView {
    pub(super) fn render_dispatch(&self, cx: &Context<'_, Self>) -> AnyElement {
        let Some(dispatch) = &self.model.dispatch else {
            return div().into_any_element();
        };
        let mut root = div().flex().flex_col().gap_3().child(
            div()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr!("git.dispatch.run_workflow_2")),
        );
        if let Some(field) = &self.ref_field {
            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(section_title(tr!("git.dispatch.branch_or_tag"), cx))
                    .child(div().max_w_96().child(Input::new(field).small())),
            );
        }
        root = root.child(Self::render_workflow_picker(dispatch, cx));
        if dispatch.selected.is_some() {
            root = root.child(self.render_inputs(dispatch, cx));
        }
        if let Some(error) = &dispatch.error {
            root = root.child(
                div()
                    .text_sm()
                    .text_color(tone_color(Tone::Danger, cx))
                    .child(error.clone()),
            );
        }
        if let Some(confirm) = &self.model.confirm {
            root = root.child(self.render_confirm(confirm.question(), cx));
        } else if let Some(busy) = self.model.busy {
            root = root.child(muted(busy, cx));
        }
        root.into_any_element()
    }

    fn render_workflow_picker(dispatch: &DispatchModel, cx: &Context<'_, Self>) -> Div {
        let section = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_title(tr!("git.dispatch.workflow"), cx));
        match &dispatch.workflows {
            Loadable::Idle | Loadable::Loading => {
                section.child(muted(tr!("git.dispatch.loading_workflows"), cx))
            }
            Loadable::Failed(err) => section.child(hint_row(
                LucideIcon::CircleAlert,
                tr!("git.dispatch.could_not_load_the_workflows", err),
                cx,
            )),
            Loadable::Ready(_) => {
                let workflows = dispatch.active_workflows();
                if workflows.is_empty() {
                    return section.child(muted(
                        tr!("git.dispatch.this_repository_has_no_workflows_that"),
                        cx,
                    ));
                }
                let mut pills = div().flex().flex_row().flex_wrap().gap_1();
                for workflow in workflows {
                    let id = workflow.id;
                    pills = pills.child(
                        Button::new(SharedString::from(format!("actions-workflow-{id}")))
                            .xsmall()
                            .ghost()
                            .selected(dispatch.selected == Some(id))
                            .label(workflow.name.clone())
                            .tooltip(SharedString::from(workflow.path))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.select_workflow(id, window, cx);
                            })),
                    );
                }
                section.child(pills).child(muted(
                    tr!("git.dispatch.inputs_are_read_from_the_workflow"),
                    cx,
                ))
            }
        }
    }

    fn render_inputs(&self, dispatch: &DispatchModel, cx: &Context<'_, Self>) -> Div {
        let section = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_title(tr!("git.dispatch.inputs"), cx));
        let inputs = match &dispatch.inputs {
            Loadable::Idle | Loadable::Loading => {
                return section.child(muted(tr!("git.dispatch.reading_the_workflow"), cx));
            }
            Loadable::Failed(err) => {
                return section.child(hint_row(
                    LucideIcon::CircleAlert,
                    tr!("git.dispatch.could_not_read_the_workflow", err),
                    cx,
                ));
            }
            Loadable::Ready(None) => {
                return section.child(hint_row(
                    LucideIcon::Info,
                    tr!("git.dispatch.this_workflow_has_no_workflow_dispatch"),
                    cx,
                ));
            }
            Loadable::Ready(Some(inputs)) => inputs.clone(),
        };
        let mut section = section;
        if inputs.is_empty() {
            section = section.child(muted(tr!("git.dispatch.this_workflow_has_no_inputs"), cx));
        }
        for (index, input) in inputs.iter().enumerate() {
            section = section.child(self.render_input(index, input, cx));
        }
        section.child(
            div().flex().flex_row().child(
                Button::new("actions-dispatch-submit")
                    .small()
                    .primary()
                    .label(tr!("git.shared.run_workflow"))
                    .disabled(self.model.busy.is_some() || self.model.confirm.is_some())
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.request_dispatch(window, cx);
                    })),
            ),
        )
    }

    fn render_input(&self, index: usize, input: &WorkflowInput, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let label = if input.required {
            tr!("git.dispatch.required", input = input.name)
        } else {
            input.name.clone()
        };
        let mut row = card(cx)
            .gap_1()
            .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(label));
        if !input.description.is_empty() {
            row = row.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(input.description.clone()),
            );
        }
        let Some(field) = self.input_fields.get(index) else {
            return row;
        };
        let options: Option<Vec<String>> = match &input.kind {
            InputKind::Choice(options) => Some(options.clone()),
            InputKind::Boolean => Some(vec![String::from("true"), String::from("false")]),
            InputKind::String | InputKind::Number | InputKind::Environment => None,
        };
        let Some(options) = options else {
            return row.child(div().max_w_96().child(Input::new(field).small()));
        };
        let current = field.read(cx).value().to_string();
        let mut pills = div().flex().flex_row().flex_wrap().gap_1();
        for (option_index, option) in options.into_iter().enumerate() {
            let value = option.clone();
            pills = pills.child(
                Button::new(SharedString::from(format!(
                    "actions-input-{index}-{option_index}"
                )))
                .xsmall()
                .ghost()
                .selected(current == option)
                .label(option)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.set_input_value(index, value.clone(), window, cx);
                })),
            );
        }
        row.child(pills)
    }
}
