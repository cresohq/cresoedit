//! The template select of the Pilot settings: choosing a built-in or own template, saving the
//! edited variables as an own template, and renaming, updating, or deleting own templates.
//!
//! Choosing a template copies its variables into the form's environment field; only that field
//! is used by runs. Own templates are global ([`PilotTemplates`]) and saved right away; the
//! project's link to a template is saved with the rest of the form.

use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::input::{Input, InputEvent, InputState};
use creso_kit::component::menu::{DropdownMenu, PopupMenuItem};
use creso_kit::component::{ActiveTheme, Sizable};
use creso_kit::{
    App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement, Styled, Subscription, Window, div,
};
use creso_pilot::templates::is_builtin;
use creso_pilot::{
    AppliedTemplate, EnvTemplate, EnvVar, PilotSettings, TemplateOp, UserTemplates, apply_template,
    builtin_templates, find_template, is_modified, template_label,
};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

use super::settings_editor::{PilotSettingsEditor, SettingsForm};
use super::user_templates::PilotTemplates;
use creso_ui_shared::actions::DismissModal;
use creso_ui_shared::view_helpers::muted;

/// Shown in the select when the variables do not come from a template.
const CUSTOM_LABEL: creso_i18n::Key = tr_key!("pilot.settings_templates.custom");

/// What the name input is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum NameEdit {
    /// Save the variables as a new own template.
    SaveAs,
    /// Rename the own template with this id.
    Rename(String),
}

/// An open name input.
pub(super) struct NameInput {
    kind: NameEdit,
    input: Entity<InputState>,
    _enter: Subscription,
}

/// Template part of the settings form.
pub(super) struct TemplateFormState {
    pub(super) templates: Entity<PilotTemplates>,
    builtins: Vec<EnvTemplate>,
    name_input: Option<NameInput>,
    /// Own template waiting for the delete confirmation.
    confirm_delete: Option<String>,
    /// Why the last change was refused.
    error: Option<String>,
}

impl TemplateFormState {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            templates: PilotTemplates::shared(cx),
            builtins: builtin_templates(),
            name_input: None,
            confirm_delete: None,
            error: None,
        }
    }
}

/// One entry of the template select.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TemplateChoice {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) builtin: bool,
}

/// Built-in templates first (in their fixed order), then the user's in the order they were saved.
pub(super) fn template_choices(
    builtins: &[EnvTemplate],
    user: &UserTemplates,
) -> Vec<TemplateChoice> {
    builtins
        .iter()
        .map(|t| (t, true))
        .chain(user.templates.iter().map(|t| (t, false)))
        .map(|(template, builtin)| TemplateChoice {
            id: template.id.clone(),
            name: template.name.clone(),
            builtin,
        })
        .collect()
}

/// Text of the select: the template name, "(modified)" after edits, or "Custom".
pub(super) fn select_label(
    settings: &PilotSettings,
    builtins: &[EnvTemplate],
    user: &UserTemplates,
) -> String {
    template_label(settings, builtins, user).unwrap_or_else(|| String::from(CUSTOM_LABEL.text()))
}

/// The own template the form is linked to, if it still exists.
pub(super) fn linked_own_template<'a>(
    settings: &PilotSettings,
    user: &'a UserTemplates,
) -> Option<&'a EnvTemplate> {
    let applied = settings.template.as_ref()?;
    if is_builtin(&applied.id) {
        return None;
    }
    user.templates.iter().find(|t| t.id == applied.id)
}

/// `true` when the variables can be saved as a new template: something is set and it is not
/// exactly an existing template.
pub(super) fn can_save_as(
    settings: &PilotSettings,
    builtins: &[EnvTemplate],
    user: &UserTemplates,
) -> bool {
    let linked = settings
        .template
        .as_ref()
        .and_then(|applied| find_template(builtins, user, &applied.id));
    !settings.env.is_empty() && (linked.is_none() || is_modified(settings))
}

/// The form after an own template was saved from it: linked to `id` with the saved variables.
pub(super) fn link_saved(settings: &mut PilotSettings, id: String, saved_env: Vec<EnvVar>) {
    settings.template = Some(AppliedTemplate {
        id,
        applied_env: saved_env,
    });
}

/// The form after the own template `id` was deleted: its variables stay, now custom.
pub(super) fn unlink_deleted(settings: &mut PilotSettings, id: &str) {
    if settings.template.as_ref().is_some_and(|t| t.id == id) {
        settings.template = None;
    }
}

impl PilotSettingsEditor {
    /// Template select row control, with the buttons for the current state below it.
    pub(super) fn render_template_control(form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let state = &form.template;
        let templates = state.templates.read(cx);
        let user = templates.user();
        let mut control = div()
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .child(Self::template_menu(form, &user, templates.is_loading(), cx));
        if let Some(err) = templates.load_error.as_ref() {
            control = control.child(muted(
                tr!(
                    "pilot.settings_templates.could_not_read_your_templates",
                    err
                ),
                cx,
            ));
        }
        if let Some(input) = state.name_input.as_ref() {
            control = control.child(Self::name_input_row(input, cx));
        } else if let Some(id) = state.confirm_delete.clone() {
            control = control.child(Self::delete_confirm_row(id, cx));
        } else {
            control = control.child(Self::template_buttons(form, &user, cx));
        }
        if let Some(err) = state.error.as_ref() {
            control = control.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(err.clone()),
            );
        }
        control
    }

    fn template_menu(
        form: &SettingsForm,
        user: &UserTemplates,
        loading: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let label = select_label(&form.draft, &form.template.builtins, user);
        let current = form.draft.template.as_ref().map(|t| t.id.clone());
        let choices = template_choices(&form.template.builtins, user);
        let view = cx.weak_entity();
        Button::new("pilot-template")
            .xsmall()
            .outline()
            .label(format!("{label} ▾"))
            .tooltip(tr!(
                "pilot.settings_templates.copies_the_templates_variables_into"
            ))
            .dropdown_menu(move |mut menu, _, _| {
                let mut own_started = false;
                for choice in &choices {
                    if !choice.builtin && !own_started {
                        own_started = true;
                        menu = menu.separator();
                    }
                    let checked = current.as_deref() == Some(choice.id.as_str());
                    let id = choice.id.clone();
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(choice.name.clone())
                            .checked(checked)
                            .on_click(move |_, window, cx| {
                                let id = id.clone();
                                let _ = view
                                    .update(cx, |view, cx| view.choose_template(&id, window, cx));
                            }),
                    );
                }
                if loading {
                    menu = menu.item(
                        PopupMenuItem::new(tr!("pilot.settings_templates.loading_your_templates"))
                            .disabled(true),
                    );
                }
                menu
            })
    }

    fn template_buttons(form: &SettingsForm, user: &UserTemplates, cx: &Context<'_, Self>) -> Div {
        let draft = &form.draft;
        let own = linked_own_template(draft, user).map(|t| t.id.clone());
        let mut buttons = div().flex().flex_row().flex_wrap().gap_1();
        if can_save_as(draft, &form.template.builtins, user) {
            buttons = buttons.child(
                Button::new("pilot-template-save-as")
                    .xsmall()
                    .ghost()
                    .label(tr!("pilot.settings_templates.save_as_template"))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.start_name_edit(NameEdit::SaveAs, window, cx);
                    })),
            );
        }
        if let Some(id) = own {
            if is_modified(draft) {
                let update_id = id.clone();
                buttons = buttons.child(
                    Button::new("pilot-template-update")
                        .xsmall()
                        .ghost()
                        .label(tr!("pilot.settings_templates.update_template"))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.overwrite_template(update_id.clone(), cx);
                        })),
                );
            }
            let rename_id = id.clone();
            buttons = buttons
                .child(
                    Button::new("pilot-template-rename")
                        .xsmall()
                        .ghost()
                        .label(tr!("pilot.settings_templates.rename"))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.start_name_edit(NameEdit::Rename(rename_id.clone()), window, cx);
                        })),
                )
                .child(
                    Button::new("pilot-template-delete")
                        .xsmall()
                        .ghost()
                        .label(tr!("pilot.settings_templates.delete_template"))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let id = id.clone();
                            view.edit_draft(|f| f.template.confirm_delete = Some(id), cx);
                        })),
                );
        }
        buttons
    }

    fn name_input_row(input: &NameInput, cx: &Context<'_, Self>) -> Div {
        let confirm = if input.kind == NameEdit::SaveAs {
            tr!("common.save")
        } else {
            tr!("common.rename")
        };
        div()
            // The app binds `escape` to `DismissModal`, which would close Settings.
            .capture_action(cx.listener(|view, _: &DismissModal, _, cx| {
                cx.stop_propagation();
                view.cancel_name_edit(cx);
            }))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(div().flex_1().child(Input::new(&input.input).small()))
            .child(
                Button::new("pilot-template-name-cancel")
                    .xsmall()
                    .ghost()
                    .label(tr!("common.cancel"))
                    .on_click(cx.listener(|view, _, _, cx| view.cancel_name_edit(cx))),
            )
            .child(
                Button::new("pilot-template-name-ok")
                    .xsmall()
                    .primary()
                    .label(confirm)
                    .on_click(cx.listener(|view, _, _, cx| view.confirm_name_edit(cx))),
            )
    }

    fn cancel_name_edit(&mut self, cx: &mut Context<'_, Self>) {
        self.edit_draft(
            |f| {
                f.template.name_input = None;
                f.template.error = None;
            },
            cx,
        );
    }

    fn delete_confirm_row(id: String, cx: &Context<'_, Self>) -> Div {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(muted(
                tr!("pilot.settings_templates.delete_this_template_for_every_project"),
                cx,
            ))
            .child(
                Button::new("pilot-template-delete-cancel")
                    .xsmall()
                    .ghost()
                    .label(tr!("common.cancel"))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit_draft(|f| f.template.confirm_delete = None, cx);
                    })),
            )
            .child(
                Button::new("pilot-template-delete-ok")
                    .xsmall()
                    .danger()
                    .label(tr!("common.delete"))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.delete_template(id.clone(), cx);
                    })),
            )
    }

    /// Copies the template's variables into the form.
    fn choose_template(&mut self, id: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        let user = form.template.templates.read(cx).user();
        let Some(template) = find_template(&form.template.builtins, &user, id).cloned() else {
            return;
        };
        apply_template(&mut form.draft, &template);
        form.template.name_input = None;
        form.template.confirm_delete = None;
        form.template.error = None;
        let text = EnvVar::format_lines(&form.draft.env);
        form.env
            .update(cx, |env, cx| env.set_value(text, window, cx));
        cx.notify();
    }

    fn start_name_edit(&mut self, kind: NameEdit, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(form) = self.form.as_ref() else {
            return;
        };
        let initial = match &kind {
            NameEdit::SaveAs => String::new(),
            NameEdit::Rename(id) => form
                .template
                .templates
                .read(cx)
                .user()
                .templates
                .into_iter()
                .find(|t| &t.id == id)
                .map_or_else(String::new, |t| t.name),
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("pilot.settings_templates.template_name"),
                window,
                cx,
            )
        });
        input.update(cx, |input, cx| {
            input.set_value(initial, window, cx);
            input.focus(window, cx);
        });
        let enter = cx.subscribe_in(&input, window, |view, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.confirm_name_edit(cx);
            }
        });
        self.edit_draft(
            |f| {
                f.template.confirm_delete = None;
                f.template.error = None;
                f.template.name_input = Some(NameInput {
                    kind,
                    input,
                    _enter: enter,
                });
            },
            cx,
        );
    }

    fn confirm_name_edit(&self, cx: &mut Context<'_, Self>) {
        let Some(form) = self.form.as_ref() else {
            return;
        };
        let Some(input) = form.template.name_input.as_ref() else {
            return;
        };
        let name = input.input.read(cx).value().trim().to_owned();
        let saved_env = form.draft.env.clone();
        let op = match &input.kind {
            NameEdit::SaveAs => TemplateOp::SaveAs {
                name,
                env: saved_env.clone(),
            },
            NameEdit::Rename(id) => TemplateOp::Rename {
                id: id.clone(),
                name,
            },
        };
        let save_as = input.kind == NameEdit::SaveAs;
        self.send_template_op(op, cx, move |form, id| {
            form.template.name_input = None;
            if save_as && let Some(id) = id {
                link_saved(&mut form.draft, id, saved_env);
            }
        });
    }

    fn overwrite_template(&self, id: String, cx: &mut Context<'_, Self>) {
        let Some(form) = self.form.as_ref() else {
            return;
        };
        let saved_env = form.draft.env.clone();
        let op = TemplateOp::Overwrite {
            id: id.clone(),
            env: saved_env.clone(),
        };
        self.send_template_op(op, cx, move |form, _| {
            link_saved(&mut form.draft, id, saved_env);
        });
    }

    fn delete_template(&self, id: String, cx: &mut Context<'_, Self>) {
        let op = TemplateOp::Delete { id: id.clone() };
        self.send_template_op(op, cx, move |form, _| {
            form.template.confirm_delete = None;
            unlink_deleted(&mut form.draft, &id);
        });
    }

    /// Queues `op`; on success `then` updates the open form, on failure the error is shown.
    fn send_template_op(
        &self,
        op: TemplateOp,
        cx: &mut Context<'_, Self>,
        then: impl FnOnce(&mut SettingsForm, Option<String>) + 'static,
    ) {
        let Some(form) = self.form.as_ref() else {
            return;
        };
        let view = cx.weak_entity();
        let done = Box::new(
            move |result: Result<Option<String>, String>, cx: &mut App| {
                let _ = view.update(cx, |view, cx| {
                    view.edit_draft(
                        |form| match result {
                            Ok(id) => {
                                form.template.error = None;
                                then(form, id);
                            }
                            Err(err) => form.template.error = Some(err),
                        },
                        cx,
                    );
                });
            },
        );
        form.template
            .templates
            .update(cx, |templates, cx| templates.edit(op, done, cx));
    }
}

#[cfg(test)]
mod tests;
