//! Searchable, scrollable overlay picker for large agent config option lists (e.g. 30+ Cursor models).

use creso_agents::{ConfigOptionChoice, LocalSessionId, ProviderId};
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px, relative, rems,
};

use super::AgentPanelState;
use crate::modals::modal_backdrop;
use crate::workspace::CresoWorkspace;

/// Currently open searchable option picker target.
#[derive(Debug, Clone)]
pub(crate) struct ActiveOptionPicker {
    pub(crate) local_id: LocalSessionId,
    pub(crate) option_id: String,
    pub(crate) label: String,
}

impl CresoWorkspace {
    /// Renders the floating searchable & scrollable model/option picker above the workspace.
    pub(crate) fn render_agent_option_picker_overlay(
        &self,
        picker: &ActiveOptionPicker,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary_hover;
        let list = self.render_option_picker_list(picker, cx);

        modal_backdrop(
            "agent-option-picker-backdrop",
            true,
            cx.listener(|this, _, window, cx| {
                this.agents.option_picker = None;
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
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child(format!("Select {}", picker.label)),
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
                                    this.agents.option_picker = None;
                                    this.focus_agent_prompt_input(window, cx);
                                    cx.notify();
                                }))
                                .child("Esc"),
                        ),
                )
                .child(Input::new(&self.agents.option_picker_input))
                .child(list),
        )
    }

    fn render_option_picker_list(
        &self,
        picker: &ActiveOptionPicker,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;

        let query = self.agents.option_picker_input.read(cx).value();

        let option_opt = self.agents.session(picker.local_id).and_then(|s| {
            s.state
                .config_options
                .iter()
                .find(|o| o.id == picker.option_id)
        });

        let current_value = option_opt.map_or_default(|o| o.current_value.clone());
        let filtered: Vec<(String, String)> = option_opt.map_or_default(|o| {
            matching_choices(&o.choices, query.as_ref())
                .map(|c| (c.value.clone(), c.label.clone()))
                .collect()
        });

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
            return list.child(
                div()
                    .px_2p5()
                    .py_4()
                    .text_xs()
                    .text_color(muted)
                    .child("No matching options."),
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
        cx: &Context<'_, Self>,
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
                this.agents.option_picker = None;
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

impl AgentPanelState {
    pub(super) fn new_option_picker_input(
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> (Entity<InputState>, Subscription) {
        let option_picker_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search models…"));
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

impl CresoWorkspace {
    /// Opens the searchable & scrollable option picker overlay (for large model lists).
    pub(crate) fn open_agent_option_picker(
        &mut self,
        local_id: LocalSessionId,
        option_id: String,
        label: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        // Model lists come from the live CLI; connect lazily when the picker is opened.
        let local_id = self.ensure_agent_session_connected(local_id, cx);
        self.agents
            .option_picker_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        let focus = self.agents.option_picker_input.read(cx).focus_handle(cx);
        focus.focus(window, cx);
        self.agents.option_picker = Some(ActiveOptionPicker {
            local_id,
            option_id,
            label,
        });
        cx.notify();
    }

    fn select_first_filtered_picker_option(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(picker) = self.agents.option_picker.clone() else {
            return;
        };
        let query = self.agents.option_picker_input.read(cx).value();
        let chosen = self
            .agents
            .session(picker.local_id)
            .and_then(|s| {
                s.state
                    .config_options
                    .iter()
                    .find(|o| o.id == picker.option_id)
            })
            .and_then(|o| matching_choices(&o.choices, query.as_ref()).next())
            .map(|c| c.value.clone());
        if let Some(val) = chosen {
            self.set_agent_config_option(picker.local_id, picker.option_id, val, cx);
        }
        self.agents.option_picker = None;
        self.focus_agent_prompt_input(window, cx);
        cx.notify();
    }

    /// Updates a dynamic runtime option (model, reasoning effort, mode) on a live session.
    /// Model and thinking changes are persisted per provider for this workspace so future new
    /// chats there inherit them, while other existing chats keep their own values untouched.
    pub(crate) fn set_agent_config_option(
        &mut self,
        local_id: LocalSessionId,
        option_id: String,
        value: String,
        cx: &mut Context<'_, Self>,
    ) {
        let mut preference_to_persist: Option<(ProviderId, bool, bool)> = None;
        if let Some(session) = self.agents.session_mut(local_id) {
            let (is_model, is_thought) = if let Some(opt) = session
                .state
                .config_options
                .iter_mut()
                .find(|opt| opt.id == option_id)
            {
                opt.current_value.clone_from(&value);
                (opt.is_model_option(), opt.is_thought_option())
            } else {
                (
                    option_id == "model",
                    matches!(
                        option_id.as_str(),
                        "reasoning_effort" | "thought_level" | "thinking" | "effort"
                    ),
                )
            };
            if is_model {
                session.state.selected_model = Some(value.clone());
            }
            if is_model || is_thought {
                preference_to_persist = Some((session.state.provider, is_model, is_thought));
            }
        }
        if let Some((provider, is_model, is_thought)) = preference_to_persist {
            let cwd = self
                .agents
                .session(local_id)
                .map(|session| session.state.cwd.clone())
                .unwrap_or_else(|| self.active_agent_cwd());
            if is_model {
                self.agents
                    .profiles
                    .set_preferred_model_for_workspace(&cwd, provider, &value);
            }
            if is_thought {
                self.agents
                    .profiles
                    .set_preferred_config_for_workspace(&cwd, provider, &option_id, &value);
            }
            self.persist_agent_profiles_async(cx);
            self.persist_live_session(local_id, cx);
        }
        if let Err(err) = self
            .agents
            .hub
            .set_config_option(local_id, option_id, value)
        {
            self.report_error(crate::user_error::ErrorDomain::Agent, &err);
        }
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
