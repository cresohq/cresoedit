//! Pilot settings form (per project) and the view's navigation helpers.

use creso_agents::{ALL_PROVIDERS, ProviderId};
use creso_git::GitRepo;
use creso_pilot::{
    DEFAULT_WORKFLOW, EnvVar, FinishMode, PLACEHOLDERS, PilotProvider, PilotSettings,
    provider_block_reason,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable as _, Selectable as _, Sizable};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, IntoElement, ParentElement, Styled, Window, div,
};

use super::PilotProject;
use super::choices::{ModelChoice, base_branch_choices, model_choices};
use super::view::PilotView;
use crate::agent_registry::{AgentRegistry, SharedCliState};
use crate::app_state::SharedAgentProfiles;
use crate::pull_requests::ui::{card, muted, section_title};

/// Editable copy of the settings while the form is open.
pub(crate) struct SettingsForm {
    draft: PilotSettings,
    pickup: Entity<InputState>,
    env: Entity<TextareaState>,
    prompt: Entity<TextareaState>,
    /// Base branch choices, loaded in the background when the form opens (`None` = loading).
    branches: Option<Vec<String>>,
}

/// Models the provider's chats in this session reported (read when the menu opens).
fn known_models(provider: ProviderId, cx: &App) -> Vec<ModelChoice> {
    let Some(registry) = cx.try_global::<AgentRegistry>() else {
        return Vec::new();
    };
    model_choices(
        registry
            .workspaces
            .values()
            .flat_map(|runtime| runtime.sessions.iter())
            .filter(|session| session.provider == provider)
            .map(|session| (session.config_options.as_slice(), session.models.as_slice())),
    )
}

impl SettingsForm {
    fn new(settings: PilotSettings, window: &mut Window, cx: &mut App) -> Self {
        let pickup = cx.new(|cx| InputState::new(window, cx).placeholder("agent:ready"));
        pickup.update(cx, |s, cx| {
            s.set_value(settings.pickup_label.clone(), window, cx);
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
        Self {
            draft: settings,
            pickup,
            env,
            prompt,
            branches: None,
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
        settings.env = EnvVar::parse_lines(&self.env.read(cx).value());
        let prompt = self.prompt.read(cx).value().to_string();
        settings.workflow_prompt = (prompt.trim() != DEFAULT_WORKFLOW.trim()
            && !prompt.trim().is_empty())
        .then_some(prompt);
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
            self.load_branches(cx);
        }
        cx.notify();
    }

    /// Lists the repository's branches for the base branch menu (off the UI thread).
    fn load_branches(&self, cx: &Context<'_, Self>) {
        let project = self.pilot.read(cx).project.clone();
        let task = cx.background_executor().spawn(async move {
            GitRepo::discover(&project)
                .and_then(|repo| repo.branches())
                .map_or_else(|_| Vec::new(), |branches| base_branch_choices(&branches))
        });
        cx.spawn(async move |view, cx| {
            let branches = task.await;
            let _ = view.update(cx, |view, cx| {
                if let Some(form) = view.form.as_mut() {
                    form.branches = Some(branches);
                    cx.notify();
                }
            });
        })
        .detach();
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

    fn add_provider(&mut self, provider: ProviderId, cx: &mut Context<'_, Self>) {
        self.edit_draft(
            |form| form.draft.providers.push(PilotProvider::new(provider)),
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
            .child(Self::base_branch_menu(form, cx))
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
            .ghost()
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

    /// Model of one provider row: the provider's default or a model its chats reported.
    fn model_menu(index: usize, entry: &PilotProvider, cx: &Context<'_, Self>) -> impl IntoElement {
        let provider = entry.provider;
        let current = entry.model.clone();
        let view = cx.weak_entity();
        let label = current
            .clone()
            .unwrap_or_else(|| String::from("Default model"));
        Button::new(("pilot-provider-model", index))
            .xsmall()
            .ghost()
            .label(format!("{label} ▾"))
            .dropdown_menu(move |mut menu, _, cx| {
                let known = known_models(provider, cx);
                let mut choices: Vec<Option<ModelChoice>> = vec![None];
                choices.extend(known.into_iter().map(Some));
                // Keep a saved model selectable even when no chat reported it yet.
                if let Some(saved) = current.as_ref()
                    && !choices.iter().flatten().any(|c| &c.id == saved)
                {
                    choices.push(Some(ModelChoice {
                        id: saved.clone(),
                        label: saved.clone(),
                    }));
                }
                let only_default = choices.len() == 1;
                for choice in choices {
                    let id = choice.as_ref().map(|c| c.id.clone());
                    let text = choice.map_or_else(|| String::from("Default model"), |c| c.label);
                    let checked = id == current;
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(text).checked(checked).on_click(
                        move |_, _, cx| {
                            let id = id.clone();
                            let _ = view.update(cx, |view, cx| {
                                view.edit_draft(
                                    |form| {
                                        if let Some(entry) = form.draft.providers.get_mut(index) {
                                            entry.model = id;
                                        }
                                    },
                                    cx,
                                );
                            });
                        },
                    ));
                }
                if only_default {
                    menu = menu.item(
                        PopupMenuItem::new(format!(
                            "Open a {} chat once to list its models",
                            provider.display_name()
                        ))
                        .disabled(true),
                    );
                }
                menu
            })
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
                    .child(div().flex_1().child(Self::model_menu(index, entry, cx)))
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
                                    .on_click(move |_, _, cx| {
                                        let _ = view.update(cx, |view, cx| {
                                            view.add_provider(provider, cx);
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
