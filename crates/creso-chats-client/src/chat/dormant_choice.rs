//! Model and thinking choices made for a chat without a CLI process (a Remote Companion can pick
//! them before the chat connects). They apply when it connects: the model as its start model,
//! the thinking level through [`ChatInfo::thought_config_overrides`].

use std::sync::Arc;

use creso_agents::ConfigOption;

use super::ChatInfo;

/// What a choice recorded before connecting changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DormantChoice {
    Model,
    Thinking,
}

impl ChatInfo {
    /// Whether `option_id = value` picks a model the chat does not list. A chat that was never
    /// connected lists none.
    #[must_use]
    pub fn is_unoffered_model(&self, option_id: &str, value: &str) -> bool {
        let option = self
            .config_options
            .iter()
            .find(|o| o.id == option_id || (option_id == "model" && o.is_model_option()));
        option.map_or(option_id == "model", |option| {
            option.is_model_option() && !option.choices.iter().any(|c| c.value == value.trim())
        })
    }

    /// Records `option_id = value` on a chat that is not connected. `known` holds the thought
    /// options the provider reported for the chat's model. `None` when the chat is connected,
    /// the value is empty, or the option is neither the model nor a known thinking level.
    pub fn choose_while_dormant(
        &mut self,
        option_id: &str,
        value: &str,
        known: &[ConfigOption],
    ) -> Option<DormantChoice> {
        let value = value.trim();
        if self.hub_connected || value.is_empty() {
            return None;
        }
        let wanted =
            |o: &ConfigOption| o.id == option_id || (option_id == "model" && o.is_model_option());
        if let Some(option) = Arc::make_mut(&mut self.config_options)
            .iter_mut()
            .find(|o| wanted(o))
        {
            let choice = if option.is_model_option() {
                DormantChoice::Model
            } else if option.is_thought_option() {
                DormantChoice::Thinking
            } else {
                return None;
            };
            value.clone_into(&mut option.current_value);
            if choice == DormantChoice::Model {
                self.selected_model = Some(value.to_owned());
            }
            return Some(choice);
        }
        if option_id == "model" {
            self.selected_model = Some(value.to_owned());
            return Some(DormantChoice::Model);
        }
        let mut option = known
            .iter()
            .find(|o| o.id == option_id && o.is_thought_option())?
            .clone();
        value.clone_into(&mut option.current_value);
        Arc::make_mut(&mut self.config_options).push(option);
        Some(DormantChoice::Thinking)
    }

    /// After a model change before connecting: clears thinking levels the new model does not
    /// offer (`known` = its thought options), so they are not sent when the chat connects.
    /// Nothing is cleared while the new model's levels are unknown.
    pub fn drop_unoffered_thinking(&mut self, known: &[ConfigOption]) {
        if self.hub_connected || known.is_empty() {
            return;
        }
        for option in Arc::make_mut(&mut self.config_options)
            .iter_mut()
            .filter(|o| o.is_thought_option())
        {
            let value = option.current_value.trim();
            let offered = known.iter().any(|k| {
                k.id == option.id
                    && (k.choices.is_empty() || k.choices.iter().any(|c| c.value == value))
            });
            if !value.is_empty() && !offered {
                option.current_value.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests;
