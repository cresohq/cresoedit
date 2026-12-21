//! Switching the account or provider of an existing chat from the companion: the choices a
//! chat's detail offers (so the phone needs no extra request) and the two switch requests.

use creso_agents::ProviderId;
use serde::{Deserialize, Serialize};

/// One account of the chat's provider, as the desktop account menu lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountOptionDto {
    /// Stable profile identifier sent back in [`SwitchChatAccountRequest::profile_id`].
    pub id: String,
    /// Display label (the profile name, else the signed-in account).
    pub label: String,
    /// Whether the chat runs on this account now.
    pub current: bool,
}

/// The account's sign-in / stored API key choice of a Claude Code chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiKeyChoiceDto {
    /// Whether the chat runs on the stored API key now.
    pub uses_api_key: bool,
    /// Whether the key can be picked (a key is stored or not known to be missing).
    pub key_available: bool,
    /// Label of the key choice (`"API key"` or `"API key (none stored)"`).
    pub key_label: String,
}

/// A provider the chat can move to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderChoiceDto {
    /// Stable provider identifier sent back in [`SwitchChatProviderRequest::provider`].
    pub provider: ProviderId,
    /// Display name.
    pub label: String,
}

/// What the chat's account and provider controls offer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChatSwitchOptionsDto {
    /// Accounts of the chat's provider (empty when the provider offers no account choice).
    #[serde(default)]
    pub accounts: Vec<AccountOptionDto>,
    /// Sign-in / API key choice, when the chat's account can use the stored key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<ApiKeyChoiceDto>,
    /// Enabled, installed providers other than the chat's own.
    #[serde(default)]
    pub providers: Vec<ProviderChoiceDto>,
    /// Whether the chat may switch now (between turns, nothing pending, not rewinding).
    #[serde(default)]
    pub can_switch: bool,
}

/// Request payload for `POST /api/v1/workspaces/{id}/chats/{chat_id}/account`: exactly one of
/// the two fields.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SwitchChatAccountRequest {
    /// Account profile to continue the chat on.
    #[serde(default)]
    pub profile_id: Option<String>,
    /// Run the chat on the stored API key (`true`) or on its account's sign-in (`false`).
    #[serde(default)]
    pub use_api_key: Option<bool>,
}

/// A validated [`SwitchChatAccountRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountSwitch {
    /// Continue on another account profile.
    Profile(String),
    /// Run on the stored API key (`true`) or the account's sign-in (`false`).
    ApiKey(bool),
}

impl SwitchChatAccountRequest {
    /// Checks that the request names exactly one change.
    ///
    /// # Errors
    /// Returns the message for the client when both or neither field is set, or the profile ID
    /// is blank.
    pub fn validate(self) -> Result<AccountSwitch, &'static str> {
        match (self.profile_id, self.use_api_key) {
            (Some(id), None) => {
                let id = id.trim();
                if id.is_empty() {
                    Err("Choose an account.")
                } else {
                    Ok(AccountSwitch::Profile(id.to_owned()))
                }
            }
            (None, Some(use_api_key)) => Ok(AccountSwitch::ApiKey(use_api_key)),
            (Some(_), Some(_)) => Err("Choose an account or the API key, not both."),
            (None, None) => Err("Choose an account."),
        }
    }
}

/// Request payload for `POST /api/v1/workspaces/{id}/chats/{chat_id}/provider`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchChatProviderRequest {
    /// Provider to continue the chat with.
    pub provider: ProviderId,
}

/// Completion of an account or provider switch requested by an HTTP client.
#[derive(Debug, Clone)]
pub struct ChatSwitchReply(async_channel::Sender<Result<(), String>>);

impl ChatSwitchReply {
    pub(crate) fn new() -> (Self, async_channel::Receiver<Result<(), String>>) {
        let (sender, receiver) = async_channel::bounded(1);
        (Self(sender), receiver)
    }

    /// Returns the outcome (or why the switch was refused) to the requesting client.
    pub fn respond(self, result: Result<(), String>) {
        let _ = self.0.try_send(result);
    }
}

impl PartialEq for ChatSwitchReply {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_channel(&other.0)
    }
}

impl Eq for ChatSwitchReply {}

#[cfg(test)]
mod tests {
    use super::{AccountSwitch, ChatSwitchOptionsDto, ChatSwitchReply, SwitchChatAccountRequest};

    fn request(raw: &str) -> Result<SwitchChatAccountRequest, serde_json::Error> {
        serde_json::from_str(raw)
    }

    #[test]
    fn account_requests_name_exactly_one_change() -> Result<(), serde_json::Error> {
        assert_eq!(
            request(r#"{"profile_id":" work "}"#)?.validate(),
            Ok(AccountSwitch::Profile(String::from("work")))
        );
        assert_eq!(
            request(r#"{"use_api_key":true}"#)?.validate(),
            Ok(AccountSwitch::ApiKey(true))
        );
        assert_eq!(
            request(r#"{"profile_id":null,"use_api_key":false}"#)?.validate(),
            Ok(AccountSwitch::ApiKey(false))
        );
        assert!(request("{}")?.validate().is_err());
        assert!(request(r#"{"profile_id":"  "}"#)?.validate().is_err());
        assert!(
            request(r#"{"profile_id":"work","use_api_key":true}"#)?
                .validate()
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn provider_request_parses_the_provider_id() -> Result<(), serde_json::Error> {
        let req: super::SwitchChatProviderRequest =
            serde_json::from_str(r#"{"provider":"codex"}"#)?;
        assert_eq!(req.provider, creso_agents::ProviderId::Codex);
        assert!(serde_json::from_str::<super::SwitchChatProviderRequest>("{}").is_err());
        Ok(())
    }

    #[test]
    fn options_from_an_older_host_default_to_nothing() -> Result<(), serde_json::Error> {
        let options: ChatSwitchOptionsDto = serde_json::from_str("{}")?;
        assert_eq!(options, ChatSwitchOptionsDto::default());
        assert!(!options.can_switch);
        Ok(())
    }

    #[test]
    fn reply_reports_once() {
        let (reply, receiver) = ChatSwitchReply::new();
        assert_eq!(reply, reply.clone());
        reply.respond(Err(String::from("busy")));
        assert_eq!(receiver.try_recv().ok(), Some(Err(String::from("busy"))));
    }
}
