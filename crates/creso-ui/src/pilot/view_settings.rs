//! Pilot settings form (per project) and the view's navigation helpers.

use creso_agents::{ALL_PROVIDERS, ProviderId};
use creso_pilot::{
    DEFAULT_WORKFLOW, EnvVar, FinishMode, PLACEHOLDERS, PilotProvider, PilotSettings,
    provider_block_reason,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable as _, Selectable as _, Sizable};
use gpui_kit::{App, AppContext as _, Context, Div, Entity, ParentElement, Styled, Window, div};

use super::PilotProject;
use super::view::PilotView;
use crate::agent_registry::{AgentRegistry, SharedCliState};
use crate::app_state::SharedAgentProfiles;
use crate::pull_requests::ui::{card, muted, section_title};

/// Editable copy of the settings while the form is open.
pub(crate) struct SettingsForm {
    draft: PilotSettings,
    pickup: Entity<InputState>,
    base: Entity<InputState>,
    env: Entity<TextareaState>,
    prompt: Entity<TextareaState>,
    /// One model input per provider row.
    models: Vec<Entity<InputState>>,
}

fn model_input(value: Option<&str>, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder("Default model"));
    if let Some(value) = value {
        input.update(cx, |state, cx| state.set_value(value, window, cx));
    }
    input
}

impl SettingsForm {
    fn new(settings: PilotSettings, window: &mut Window, cx: &mut App) -> Self {
        let pickup = cx.new(|cx| InputState::new(window, cx).placeholder("agent:ready"));
        pickup.update(cx, |s, cx| {
            s.set_value(settings.pickup_label.clone(), window, cx);
        });
        let base =
            cx.new(|cx| InputState::new(window, cx).placeholder("Repository default branch"));
        base.update(cx, |s, cx| {
            s.set_value(settings.base_branch.clone().unwrap_or_default(), window, cx);
        });
        let env = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("CARGO_TARGET_DIR={project}/target")
        });
        env.update(cx, |s, cx| {
            s.set_value(EnvVar::format_lines(&settings.env), window, cx);
        });
        let prompt = cx.new(|cx| TextareaState::new(window, cx).auto_grow(8, 24));
        prompt.update(cx, |s, cx| {
            s.set_value(settings.workflow().to_owned(), window, cx);
        });
        let models = settings
            .providers
            .iter()
            .map(|p| model_input(p.model.as_deref(), window, cx))
            .collect();
        Self {
            draft: settings,
            pickup,
            base,
            env,
            prompt,
            models,
        }
    }

    /// Settings with the inputs applied.
    fn collect(&self, cx: &App) -> PilotSettings {
        let mut settings = self.draft.clone();
        self.pickup
            .read(cx)
            .value()
            .trim()
            .clone_into(&mut settings.pickup_label);
        let base = self.base.read(cx).value().trim().to_owned();
        settings.base_branch = (!base.is_empty()).then_some(base);
        settings.env = EnvVar::parse_lines(&self.env.read(cx).value());
        let prompt = self.prompt.read(cx).value().to_string();
        settings.workflow_prompt = (prompt.trim() != DEFAULT_WORKFLOW.trim()
            && !prompt.trim().is_empty())
        .then_some(prompt);
        for (entry, input) in settings.providers.iter_mut().zip(&self.models) {
            let model = input.read(cx).value().trim().to_owned();
            entry.model = (!model.is_empty()).then_some(model);
        }
        settings
    }
}

/// Why `provider` cannot be added, if it cannot.
fn block_reason(provider: ProviderId, cx: &App) -> Option<&'static str> {
    let enabled = cx
        .try_global::<SharedAgentProfiles>()
        .is_some_and(|p| p.config.is_provider_enabled(provider));
    let installed = cx
        .try_global::<SharedCliState>()
        .is_some_and(|cli| cli.is_installed(provider));
    provider_block_reason(enabled, installed)
}

impl PilotView {
    pub(super) fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.form.take().is_none() {
            let settings = self.pilot.read(cx).settings.clone().unwrap_or_default();
            self.form = Some(SettingsForm::new(settings, window, cx));
        }
        cx.notify();
    }

    fn save_form(&mut self, cx: &mut Context<'_, Self>) {
        let Some(form) = self.form.take() else {
            return;
        };
        let settings = form.collect(cx);
        self.pilot
            .update(cx, |pilot, cx| pilot.save_settings(settings, cx));
        cx.notify();
    }

    fn edit_draft(&mut self, edit: impl FnOnce(&mut SettingsForm), cx: &mut Context<'_, Self>) {
        if let Some(form) = self.form.as_mut() {
            edit(form);
            cx.notify();
        }
    }

    fn add_provider(
        &mut self,
        provider: ProviderId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let input = model_input(None, window, cx);
        self.edit_draft(
            |form| {
                form.draft.providers.push(PilotProvider::new(provider));
                form.models.push(input);
            },
            cx,
        );
    }

    fn move_provider(&mut self, index: usize, up: bool, cx: &mut Context<'_, Self>) {
        self.edit_draft(
            |form| {
                let other = if up {
                    index.checked_sub(1)
                } else {
                    Some(index + 1)
                };
                if let Some(other) = other.filter(|o| *o < form.draft.providers.len())
                    && index < form.draft.providers.len()
                {
                    form.draft.providers.swap(index, other);
                    form.models.swap(index, other);
                }
            },
            cx,
        );
    }

    fn remove_provider(&mut self, index: usize, cx: &mut Context<'_, Self>) {
        self.edit_draft(
            |form| {
                if index < form.draft.providers.len() {
                    form.draft.providers.remove(index);
                    form.models.remove(index);
                }
            },
            cx,
        );
    }

    fn reset_prompt(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(form) = &self.form {
            form.prompt
                .update(cx, |s, cx| s.set_value(DEFAULT_WORKFLOW, window, cx));
        }
    }

    /// Opens the run's chat in the fullscreen workspace.
    pub(super) fn open_chat(&self, chat_id: &str, window: &mut Window, cx: &mut Context<'_, Self>) {
        let project = self.pilot.read(cx).project.clone();
        let local_id = cx
            .try_global::<AgentRegistry>()
            .and_then(|reg| reg.workspace(&project))
            .and_then(|rt| rt.session_by_chat_id(chat_id))
            .map(|s| s.local_id);
        if let Some(local_id) = local_id {
            let _ = self.workspace.update(cx, |ws, cx| {
                crate::workspace::pull_requests::show_agent_chat(ws, local_id, window, cx);
            });
        }
    }

    /// Opens the manual test list in the editor (created first if missing).
    pub(super) fn open_manual_tests(&self, window: &Window, cx: &Context<'_, Self>) {
        let pilot = self.pilot.read(cx);
        let store = pilot.store.clone();
        let list = pilot.manual_tests.clone();
        let path = store.manual_tests_path();
        let workspace = self.workspace.clone();
        let task = cx.background_executor().spawn(async move {
            #[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
            let exists = path.exists();
            if !exists {
                let _ = store.save_manual_tests(&list);
            }
            path
        });
        cx.spawn_in(window, async move |_, cx| {
            let path = task.await;
            let _ = workspace.update_in(cx, |ws, window, cx| {
                ws.open_paths_async(vec![path], window, cx);
                ws.agent_fullscreen_open = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_settings(
        form: &SettingsForm,
        pilot: &PilotProject,
        cx: &Context<'_, Self>,
    ) -> Div {
        let label = |text: &'static str| div().text_sm().child(text);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(section_title(format!("PILOT SETTINGS · {}", pilot.project.display()), cx))
            .child(Self::render_providers(form, cx))
            .child(Self::render_general(form, cx))
            .child(
                card(cx)
                    .gap_1p5()
                    .child(label("Environment variables for runs (KEY=value per line, {project} = project folder)"))
                    .child(Textarea::new(&form.env)),
            )
            .child(
                card(cx)
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .child(label("Workflow prompt"))
                            .child(div().flex_1())
                            .child(
                                Button::new("pilot-prompt-reset")
                                    .xsmall()
                                    .ghost()
                                    .label("Reset to default")
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.reset_prompt(window, cx);
                                    })),
                            ),
                    )
                    .child(muted(format!("Placeholders: {}", PLACEHOLDERS.join(" ")), cx))
                    .child(Textarea::new(&form.prompt)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .gap_1()
                    .child(
                        Button::new("pilot-settings-cancel")
                            .small()
                            .ghost()
                            .label("Cancel")
                            .on_click(cx.listener(|view, _, window, cx| view.toggle_settings(window, cx))),
                    )
                    .child(
                        Button::new("pilot-settings-save")
                            .small()
                            .primary()
                            .label("Save")
                            .on_click(cx.listener(|view, _, _, cx| view.save_form(cx))),
                    ),
            )
    }

    fn render_general(form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let draft = &form.draft;
        let label = |text: &'static str| div().text_sm().child(text);
        let finish = draft.finish;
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
        let retry = draft.retry_minutes;
        let notifications = draft.notifications;
        card(cx)
            .gap_2()
            .child(label("Pickup label"))
            .child(Input::new(&form.pickup).small())
            .child(label("Base branch"))
            .child(Input::new(&form.base).small())
            .child(label("When an issue is done"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_1()
                    .child(finish_button("pilot-finish-pr", FinishMode::OpenPr))
                    .child(finish_button(
                        "pilot-finish-merge",
                        FinishMode::MergeIntoBase,
                    )),
            )
            .child(Self::render_retry_row(retry, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        Switch::new("pilot-notifications")
                            .small()
                            .checked(notifications)
                            .on_change(cx.listener(|view, on: &bool, _, cx| {
                                let on = *on;
                                view.edit_draft(|f| f.draft.notifications = on, cx);
                            })),
                    )
                    .child(label("Desktop notifications")),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(muted(
                        if draft.full_auto_confirmed {
                            "Full-auto warning confirmed for this project."
                        } else {
                            "Full-auto warning not confirmed yet (asked on the first Play)."
                        },
                        cx,
                    ))
                    .child(
                        Button::new("pilot-revoke")
                            .xsmall()
                            .ghost()
                            .label("Revoke")
                            .disabled(!draft.full_auto_confirmed)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.edit_draft(|f| f.draft.full_auto_confirmed = false, cx);
                            })),
                    ),
            )
    }

    fn render_retry_row(retry: u32, cx: &Context<'_, Self>) -> Div {
        let label = |text: &'static str| div().text_sm().child(text);
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .child(label("Retry when no provider is available: every"))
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
            .child(div().text_sm().child(format!("{retry} min")))
            .child(
                Button::new("pilot-retry-more")
                    .xsmall()
                    .ghost()
                    .label("+")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit_draft(
                            |f| {
                                f.draft.retry_minutes = (f.draft.retry_minutes + 1).min(240);
                            },
                            cx,
                        );
                    })),
            )
    }

    fn render_providers(form: &SettingsForm, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let count = form.draft.providers.len();
        let mut section = card(cx).gap_1p5().child(
            div()
                .text_sm()
                .child("Providers (in order; if one fails, the next takes over)"),
        );
        if count == 0 {
            section = section.child(muted(
                "No provider yet. Play stays disabled until you add one.",
                cx,
            ));
        }
        for (index, entry) in form.draft.providers.iter().enumerate() {
            let model = form.models.get(index).cloned();
            section = section.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(div().w_32().text_sm().child(format!(
                        "{}. {}",
                        index + 1,
                        entry.provider.display_name()
                    )))
                    .children(model.map(|input| div().flex_1().child(Input::new(&input).xsmall())))
                    .child(
                        Button::new(("pilot-provider-up", index))
                            .xsmall()
                            .ghost()
                            .label("↑")
                            .disabled(index == 0)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.move_provider(index, true, cx);
                            })),
                    )
                    .child(
                        Button::new(("pilot-provider-down", index))
                            .xsmall()
                            .ghost()
                            .label("↓")
                            .disabled(index + 1 >= count)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.move_provider(index, false, cx);
                            })),
                    )
                    .child(
                        Button::new(("pilot-provider-remove", index))
                            .xsmall()
                            .ghost()
                            .label("Remove")
                            .on_click(
                                cx.listener(move |view, _, _, cx| view.remove_provider(index, cx)),
                            ),
                    ),
            );
        }
        let view = cx.weak_entity();
        section.child(
            div().text_color(theme.foreground).child(
                Button::new("pilot-provider-add")
                    .xsmall()
                    .ghost()
                    .label("Add provider ▾")
                    .dropdown_menu(move |mut menu, _, cx| {
                        for provider in ALL_PROVIDERS {
                            let reason = block_reason(provider, cx);
                            let label = reason.map_or_else(
                                || provider.display_name().to_owned(),
                                |reason| format!("{} — {reason}", provider.display_name()),
                            );
                            let view = view.clone();
                            menu = menu.item(
                                PopupMenuItem::new(label)
                                    .disabled(reason.is_some())
                                    .on_click(move |_, window, cx| {
                                        let _ = view.update(cx, |view, cx| {
                                            view.add_provider(provider, window, cx);
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use creso_pilot::{DEFAULT_WORKFLOW, PilotSettings};

    #[test]
    fn unchanged_default_prompt_is_not_stored() {
        // Mirrors `SettingsForm::collect`: the default prompt stays `None` so later default
        // updates reach the project.
        let prompt = DEFAULT_WORKFLOW.to_owned();
        let stored = (prompt.trim() != DEFAULT_WORKFLOW.trim()).then_some(prompt);
        assert_eq!(stored, None);
        assert_eq!(PilotSettings::default().workflow(), DEFAULT_WORKFLOW);
    }
}
