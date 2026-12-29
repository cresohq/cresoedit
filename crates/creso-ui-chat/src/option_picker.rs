//! Searchable, scrollable overlay picker for large agent config option lists (e.g. 30+ Cursor models).

use creso_agents::{AgentRunState, ConfigOption, ConfigOptionChoice, LocalSessionId};
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::input::{Input, InputEvent, InputState};
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    App, AppContext, Entity, Focusable, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px, relative, rems,
};
use creso_ui_agents::editor::{AppChats as _, with_app};
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

use super::conversation::{PickerChoices, PickerResolutionInput, resolve_picker_choices};
use crate::{Chat, ChatContext, ChatRenderContext};
use creso_chats::agent_registry::AgentRegistry;
use creso_ui_pilot::pilot::ModelCatalog;
use creso_ui_shared::view_helpers::modal_backdrop;

/// Currently open searchable option picker target.
#[derive(Debug, Clone)]
pub struct ActiveOptionPicker {
    pub(crate) local_id: LocalSessionId,
    pub(crate) option_id: String,
    pub(crate) label: String,
}

impl Chat {
    /// Renders the floating searchable & scrollable model/option picker above the workspace.
    pub fn render_agent_option_picker_overlay(
        &self,
        cx: &ChatRenderContext<'_>,
    ) -> Option<impl IntoElement> {
        let picker = self.chat_window().option_picker.as_ref()?;
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary_hover;
        let list = self.render_option_picker_list(picker, cx);

        Some(
            modal_backdrop(
                "agent-option-picker-backdrop",
                cx.listener(|this, _, window, cx| {
                    this.chat_window_mut().option_picker = None;
                    this.focus_agent_prompt_input(window, cx);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("agent-option-picker-card")
                    .flex()
                    .flex_col()
                    .w(rems(26.0))
                    .max_w(relative(0.9))
                    .bg(theme.popover)
                    .text_color(theme.popover_foreground)
                    .border_1()
                    .border_color(theme.border)
                    .rounded_lg()
                    .p_3()
                    .gap_2()
                    .shadow_lg()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(creso_kit::FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(tr!(
                                        "agents.option_picker.select",
                                        picker = picker.label
                                    )),
                            )
                            .child(
                                div()
                                    .id("agent-option-picker-close")
                                    .px_1()
                                    .rounded_sm()
                                    .text_xs()
                                    .text_color(muted)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg).text_color(fg))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.chat_window_mut().option_picker = None;
                                        this.focus_agent_prompt_input(window, cx);
                                        cx.notify();
                                    }))
                                    .child(tr!("agents.option_picker.esc")),
                            ),
                    )
                    .child(Input::new(&self.chat_window().option_picker_input))
                    .child(list),
            ),
        )
    }

    fn resolve_option_picker_choices(
        &self,
        picker: &ActiveOptionPicker,
        cx: &App,
    ) -> PickerChoices {
        let Some(session) = self.agent_session(picker.local_id, cx) else {
            return PickerChoices {
                current_value: String::new(),
                choices: Vec::new(),
                empty_message: None,
            };
        };
        let session_opt = session.config_options.iter().find(|o| {
            o.id == picker.option_id || (picker.option_id == "model" && o.is_model_option())
        });
        let profiles = &self.agent_state(cx).profiles;
        let server = profiles.profile_custom_server(session.profile_id.as_deref());
        let needs_catalog = server.is_none()
            && session_opt.is_none_or(|o| o.choices.is_empty())
            && (picker.option_id == "model"
                || session_opt.is_some_and(ConfigOption::is_model_option));
        let catalog = needs_catalog.then(|| ModelCatalog::menu(session.provider, &cx.chats_ref()));
        let preferred_model = server.map_or_else(
            || {
                needs_catalog
                    .then(|| profiles.preferred_model_for_workspace(&session.cwd, session.provider))
                    .flatten()
            },
            |server| server.model.as_deref(),
        );
        resolve_picker_choices(&PickerResolutionInput {
            option_id: &picker.option_id,
            provider: session.provider,
            run_state: session.run_state,
            session_options: &session.config_options,
            selected_model: session.selected_model.as_deref(),
            preferred_model,
            catalog_models: catalog.as_ref().map_or(&[][..], |m| m.choices.as_slice()),
            catalog_loading: catalog.as_ref().is_some_and(|m| m.loading),
            catalog_error: catalog.as_ref().and_then(|m| m.error.as_deref()),
        })
    }

    fn render_option_picker_list(
        &self,
        picker: &ActiveOptionPicker,
        cx: &ChatRenderContext<'_>,
    ) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;

        let query = self.chat_window().option_picker_input.read(cx).value();
        let resolved = self.resolve_option_picker_choices(picker, cx);
        let current_value = resolved.current_value;
        let filtered: Vec<(String, String)> = matching_choices(&resolved.choices, query.as_ref())
            .map(|c| (c.value.clone(), c.label.clone()))
            .collect();

        let local_id = picker.local_id;
        let option_id = picker.option_id.clone();

        let mut list = div()
            .id("agent-option-picker-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .max_h(rems(20.0))
            .overflow_y_scroll()
            .gap_0p5();

        if filtered.is_empty() {
            let message = resolved
                .empty_message
                .unwrap_or_else(|| String::from(tr!("agents.option_picker.no_matching_options")));
            return list.child(
                div()
                    .debug_selector(|| String::from("agent-option-picker-empty"))
                    .px_2p5()
                    .py_4()
                    .text_xs()
                    .text_color(muted)
                    .child(message),
            );
        }

        for (idx, (val, label)) in filtered.into_iter().enumerate() {
            let selected = val == current_value;
            list = list.child(Self::render_option_picker_row(
                idx, local_id, &option_id, val, label, selected, cx,
            ));
        }
        list
    }

    fn render_option_picker_row(
        idx: usize,
        local_id: u64,
        option_id: &str,
        val: String,
        label: String,
        selected: bool,
        cx: &ChatRenderContext<'_>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary_hover;
        let opt_id = option_id.to_owned();
        let val_select = val.clone();
        let sub_id = if val == label { None } else { Some(val) };

        let mut row = div()
            .id(("agent-picker-item", idx))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded_sm()
            .cursor_pointer()
            .bg(if selected {
                theme.secondary
            } else {
                theme.popover
            })
            .hover(move |s| s.bg(hover_bg))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.set_agent_config_option(local_id, opt_id.clone(), val_select.clone(), cx);
                this.chat_window_mut().option_picker = None;
                this.focus_agent_prompt_input(window, cx);
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .text_xs()
                            .text_color(fg)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(label),
                    )
                    .children(sub_id.map(|id_str| {
                        div()
                            .text_xs()
                            .text_color(muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(id_str)
                    })),
            );
        if selected {
            row = row.child(
                Icon::new(LucideIcon::Check)
                    .xsmall()
                    .text_color(theme.primary),
            );
        }
        row
    }
}

impl Chat {
    pub(crate) fn new_agent_option_picker_input(
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) -> (Entity<InputState>, Subscription) {
        let option_picker_input = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("agents.option_picker.search_models"),
                window,
                cx,
            )
        });
        let option_picker_sub = cx.subscribe_in(
            &option_picker_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                } else if matches!(event, InputEvent::PressEnter { .. }) {
                    this.select_first_filtered_picker_option(window, cx);
                }
            },
        );
        (option_picker_input, option_picker_sub)
    }
}

impl Chat {
    /// Opens the searchable & scrollable option picker overlay (for large model lists).
    pub(crate) fn open_agent_option_picker(
        &mut self,
        local_id: LocalSessionId,
        option_id: String,
        label: String,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let session_info = self.agent_session(local_id, cx).map(|session| {
            let opt = session
                .config_options
                .iter()
                .find(|o| o.id == option_id || (option_id == "model" && o.is_model_option()));
            let is_model = option_id == "model" || opt.is_some_and(ConfigOption::is_model_option);
            let has_choices = opt.is_some_and(|o| !o.choices.is_empty());
            (
                session.provider,
                session.hub_connected,
                session.run_state,
                is_model,
                has_choices,
            )
        });
        // Only the chat's server knows its models: such a chat connects to list them.
        let on_custom_server = self.agent_session(local_id, cx).is_some_and(|session| {
            let profiles = &self.agent_state(cx).profiles;
            let profile_id = session.profile_id.as_deref();
            profiles.profile_custom_server(profile_id).is_some()
        });
        let local_id = match session_info {
            Some((provider, false, run_state, true, false)) if !on_custom_server => {
                // Dormant chat without a live model list yet: reuse already-known models or run
                // the lightweight provider probe once without starting a full chat subprocess.
                if run_state != AgentRunState::Connecting
                    && ModelCatalog::menu(provider, &cx.chats_ref())
                        .choices
                        .is_empty()
                {
                    let weak_ws = cx.handle();
                    let cwd = self.bound_agent_cwd(cx);
                    ModelCatalog::when_settled(provider, &mut cx.chats(), move |cx| {
                        with_app(cx, |cx| {
                            let _ = weak_ws.update(cx, |_, cx| cx.notify());
                        });
                        AgentRegistry::notify_workspace_windows(&cwd, cx);
                    });
                }
                local_id
            }
            Some((_, false, _, _, false)) => self.ensure_agent_session_connected(local_id, cx),
            _ => local_id,
        };
        self.chat_window()
            .option_picker_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        let focus = self
            .chat_window()
            .option_picker_input
            .read(cx)
            .focus_handle(cx);
        focus.focus(window, cx);
        self.chat_window_mut().option_picker = Some(ActiveOptionPicker {
            local_id,
            option_id,
            label,
        });
        cx.notify();
    }

    fn select_first_filtered_picker_option(
        &mut self,
        window: &mut Window,
        cx: &mut ChatContext<'_>,
    ) {
        let Some(picker) = self.chat_window().option_picker.clone() else {
            return;
        };
        let query = self.chat_window().option_picker_input.read(cx).value();
        let resolved = self.resolve_option_picker_choices(&picker, cx);
        let chosen = matching_choices(&resolved.choices, query.as_ref())
            .next()
            .map(|c| c.value.clone());
        if let Some(val) = chosen {
            self.set_agent_config_option(picker.local_id, picker.option_id, val, cx);
        }
        self.chat_window_mut().option_picker = None;
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    /// Updates a dynamic runtime option (model, reasoning effort, mode) on a session.
    /// Model and thinking changes on a dormant chat are recorded without spawning its CLI and
    /// applied on connect; connected chats and other options are sent to the live CLI.
    pub(crate) fn set_agent_config_option(
        &mut self,
        local_id: LocalSessionId,
        option_id: String,
        value: String,
        cx: &mut ChatContext<'_>,
    ) {
        let cwd = self.bound_agent_cwd(cx);
        if !AgentRegistry::choose_option_while_dormant(
            &cwd,
            local_id,
            &option_id,
            &value,
            &mut cx.chats(),
        ) {
            let live_id = AgentRegistry::ensure_session_connected(&cwd, local_id, &mut cx.chats());
            if let Err(err) =
                AgentRegistry::set_config_option(&cwd, live_id, option_id, value, &mut cx.chats())
            {
                self.report_error(&err);
            }
        }
        self.sync_shared_agent_profiles(cx);
        cx.notify();
    }
}

fn matching_choices<'a>(
    choices: &'a [ConfigOptionChoice],
    query: &str,
) -> impl Iterator<Item = &'a ConfigOptionChoice> {
    let query = query.trim().to_ascii_lowercase();
    choices.iter().filter(move |choice| {
        query.is_empty()
            || choice.label.to_ascii_lowercase().contains(&query)
            || choice.value.to_ascii_lowercase().contains(&query)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_label_or_value_in_display_order() {
        let choices = [
            ConfigOptionChoice {
                value: "fast".into(),
                label: "Quick model".into(),
            },
            ConfigOptionChoice {
                value: "vendor-model".into(),
                label: "Detailed".into(),
            },
            ConfigOptionChoice {
                value: "custom".into(),
                label: "Custom".into(),
            },
        ];
        let matches: Vec<_> = matching_choices(&choices, " MODEL ")
            .map(|choice| choice.value.as_str())
            .collect();
        assert_eq!(matches, ["fast", "vendor-model"]);
        assert_eq!(matching_choices(&choices, " ").count(), 3);
        assert_eq!(matching_choices(&choices, "absent").count(), 0);
    }
}
