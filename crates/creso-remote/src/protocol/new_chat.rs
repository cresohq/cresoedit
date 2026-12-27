//! New Chat sheet types: the create request and the provider's models and thinking levels,
//! sent only on request so the per-update chats payload stays small.

use creso_agents::ProviderId;
use creso_pilot::{PilotThinking, ThinkingChoice};
use serde::{Deserialize, Serialize};

/// Request payload for `POST /api/v1/workspaces/{id}/chats`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateChatRequest {
    /// Provider to launch.
    pub provider: ProviderId,
    /// Optional profile ID (`None` uses default/active profile).
    pub profile_id: Option<String>,
    /// Optional initial model ID.
    pub model_id: Option<String>,
    /// Optional initial prompt to send immediately after opening.
    pub initial_prompt: Option<String>,
    /// Thinking level the chat starts with (`None` keeps the desktop's preferred config).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<PilotThinking>,
}

/// One selectable thinking level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThinkingOptionDto {
    /// Provider config option id (e.g. `reasoning_effort`).
    pub option: String,
    /// Value of that option (e.g. `high`).
    pub value: String,
    /// Display label.
    pub label: String,
}

impl From<ThinkingChoice> for ThinkingOptionDto {
    fn from(choice: ThinkingChoice) -> Self {
        Self {
            option: choice.thinking.option,
            value: choice.thinking.value,
            label: choice.label,
        }
    }
}

/// One selectable model and the thinking levels the provider offers for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelOptionDto {
    /// Model id passed to the provider.
    pub id: String,
    /// Display label.
    pub label: String,
    /// Thinking levels for this model (empty when the provider reports none).
    pub thinking: Vec<ThinkingOptionDto>,
}

/// Response of `GET /api/v1/workspaces/{id}/providers/{provider}/models`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderModelsDto {
    /// Provider the lists belong to.
    pub provider: ProviderId,
    /// Models the provider offers (empty when unknown).
    pub models: Vec<ModelOptionDto>,
    /// Thinking levels of the provider's default model.
    pub default_thinking: Vec<ThinkingOptionDto>,
    /// The desktop's preferred model for this provider in the workspace.
    pub preferred_model: Option<String>,
    /// The desktop's preferred thinking level for this provider in the workspace.
    pub preferred_thinking: Option<PilotThinking>,
    /// Why the list could not be fetched, if it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Completion of a model list requested by an HTTP client.
#[derive(Debug, Clone)]
pub struct ProviderModelsReply(async_channel::Sender<ProviderModelsDto>);

impl ProviderModelsReply {
    /// A reply and the receiver of the lists.
    #[must_use]
    pub fn new() -> (Self, async_channel::Receiver<ProviderModelsDto>) {
        let (sender, receiver) = async_channel::bounded(1);
        (Self(sender), receiver)
    }

    /// Returns the lists to the requesting client.
    pub fn respond(self, models: ProviderModelsDto) {
        let _ = self.0.try_send(models);
    }
}

impl PartialEq for ProviderModelsReply {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

impl Eq for ProviderModelsReply {}

#[cfg(test)]
mod tests {
    use creso_pilot::{PilotThinking, ThinkingChoice};

    use super::{CreateChatRequest, ProviderModelsReply, ThinkingOptionDto};

    #[test]
    fn create_request_without_thinking_still_parses() -> Result<(), serde_json::Error> {
        let raw = r#"{"provider":"codex","profile_id":null,"model_id":null,"initial_prompt":null}"#;
        let req: CreateChatRequest = serde_json::from_str(raw)?;
        assert_eq!(req.thinking, None);
        Ok(())
    }

    #[test]
    fn create_request_reads_thinking() -> Result<(), serde_json::Error> {
        let raw = r#"{"provider":"codex","profile_id":null,"model_id":"gpt-5",
            "initial_prompt":null,"thinking":{"option":"reasoning_effort","value":"high"}}"#;
        let req: CreateChatRequest = serde_json::from_str(raw)?;
        let expected = PilotThinking {
            option: String::from("reasoning_effort"),
            value: String::from("high"),
        };
        assert_eq!(req.thinking, Some(expected));
        Ok(())
    }

    #[test]
    fn thinking_choice_maps_to_dto() {
        let choice = ThinkingChoice {
            thinking: PilotThinking {
                option: String::from("effort"),
                value: String::from("low"),
            },
            label: String::from("Low"),
        };
        let dto = ThinkingOptionDto::from(choice);
        assert_eq!(
            (dto.option.as_str(), dto.value.as_str(), dto.label.as_str()),
            ("effort", "low", "Low")
        );
    }

    #[test]
    fn reply_reports_once() {
        let (reply, receiver) = ProviderModelsReply::new();
        assert_eq!(reply, reply.clone());
        reply.respond(super::ProviderModelsDto {
            provider: creso_agents::ProviderId::Codex,
            models: Vec::new(),
            default_thinking: Vec::new(),
            preferred_model: None,
            preferred_thinking: None,
            error: None,
        });
        assert!(receiver.try_recv().is_ok());
    }
}
