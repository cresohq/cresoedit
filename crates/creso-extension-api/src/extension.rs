//! Rust entry point for multi-purpose native extensions. One invocation handles one event.
//! Keep stdout for the protocol. CresoEdit starts the executable on demand.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

use crate::protocol;

/// Required `api_version` for packages with `kind = "extension"`.
pub const VERSION: u32 = 1;
/// Limit for one encoded request or response, including JSON escaping.
pub const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum size of a status bar label in UTF-8 bytes.
pub const MAX_LABEL: usize = 48;

/// Versioned envelope shared by the host and the SDK.
#[derive(Debug, Deserialize, Serialize)]
pub struct Envelope<T> {
    /// Wire version. Unknown versions must be rejected before dispatch.
    pub api_version: u32,
    /// Operation or result.
    pub payload: T,
}

impl<T> Envelope<T> {
    /// Wraps a message for the current host.
    pub const fn new(payload: T) -> Self {
        Self {
            api_version: VERSION,
            payload,
        }
    }
}

/// An event activated by a user action.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// An invocation from the command palette or status bar.
    Command {
        /// Local command ID from the package manifest.
        id: String,
        /// Provided only when the command requests access.
        selection: Option<Selection>,
    },
    /// List, open or save a virtual document in this extension's sidebar.
    Documents {
        /// Includes only the data for this action.
        action: protocol::Action,
        /// The credential the user entered, for packages that declare `credential_help`.
        /// Answer `Response::Error { needs_credentials: true, .. }` to ask for it again.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret: Option<Secret>,
    },
}

/// A stored credential. `Debug` never shows the value, so logging an [`Event`] cannot leak it.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    /// Wraps a credential.
    pub const fn new(value: String) -> Self {
        Self(value)
    }

    /// The credential itself.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Secret(…)")
    }
}

/// Immutable text snapshot at invocation. An empty string represents the caret.
#[derive(Debug, Deserialize, Serialize)]
pub struct Selection {
    /// Editor language key.
    pub language: String,
    /// Selected text.
    pub text: String,
}

/// A proposed host action. The host checks it against the invoking contribution.
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Effect {
    /// Complete without any user-visible result.
    None,
    /// Display a brief message.
    Message {
        /// Text to display.
        text: String,
    },
    /// Replace the captured selection as a regular editor edit.
    ReplaceSelection {
        /// Replacement, including an empty string to delete.
        text: String,
    },
    /// Change the invoking command's own status bar label until the next inventory reload.
    Status {
        /// Short, single-line label.
        label: String,
    },
    /// Return a listing, document or save acknowledgement.
    Documents {
        /// The response must match the requested operation.
        response: protocol::Response,
    },
    /// Report a failure without applying any changes.
    Error {
        /// A brief explanation for the user.
        message: String,
    },
}

/// Runs one event handler on stdin and stdout. Call this from the extension's `main`.
///
/// # Errors
/// Returns an error on I/O failure, malformed input, unsupported version or oversized data.
pub fn run(handler: impl FnOnce(Event) -> Effect) -> io::Result<()> {
    dispatch(io::stdin().lock(), io::stdout().lock(), handler)
}

fn dispatch(
    input: impl Read,
    mut output: impl Write,
    handler: impl FnOnce(Event) -> Effect,
) -> io::Result<()> {
    let mut bytes = Vec::new();
    input.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("extension request too large"));
    }
    let request: Envelope<Event> = serde_json::from_slice(&bytes)?;
    if request.api_version != VERSION {
        return Err(io::Error::other("incompatible host API"));
    }
    let reply = serde_json::to_vec(&Envelope::new(handler(request.payload)))?;
    if reply.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("extension response too large"));
    }
    output.write_all(&reply)?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_reject_wrong_version_before_dispatch() -> io::Result<()> {
        let mut request = Envelope::new(Event::Command {
            id: "count".into(),
            selection: None,
        });
        let mut output = Vec::new();
        dispatch(
            serde_json::to_vec(&request)?.as_slice(),
            &mut output,
            |event| {
                assert!(matches!(event, Event::Command { id, selection: None } if id == "count"));
                Effect::Status { label: "42".into() }
            },
        )?;
        let result: Envelope<Effect> = serde_json::from_slice(&output)?;
        assert_eq!(result.api_version, VERSION);
        assert!(matches!(result.payload, Effect::Status { label } if label == "42"));
        request.api_version += 1;
        let mut called = false;
        assert!(
            dispatch(
                serde_json::to_vec(&request)?.as_slice(),
                &mut output,
                |_| {
                    called = true;
                    Effect::None
                }
            )
            .is_err()
        );
        assert!(!called);
        Ok(())
    }

    #[test]
    fn secrets_are_optional_on_the_wire_and_hidden_in_debug() -> serde_json::Result<()> {
        let list = || protocol::Action::List {
            parent: None,
            query: String::new(),
            page: 1,
        };
        let plain = serde_json::to_string(&Event::Documents {
            action: list(),
            secret: None,
        })?;
        assert!(!plain.contains("secret"));
        let event = Event::Documents {
            action: list(),
            secret: Some(Secret::new("token-123".into())),
        };
        assert!(!format!("{event:?}").contains("token-123"));
        let decoded: Event = serde_json::from_str(&serde_json::to_string(&event)?)?;
        assert!(matches!(
            decoded,
            Event::Documents { secret: Some(secret), .. } if secret.expose() == "token-123"
        ));
        // Events from hosts without the field still decode.
        let old: Event = serde_json::from_str(&plain)?;
        assert!(matches!(old, Event::Documents { secret: None, .. }));
        Ok(())
    }
}
