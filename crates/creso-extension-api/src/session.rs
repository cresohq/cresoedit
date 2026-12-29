//! Long-lived extension sessions: one process exchanges JSON lines with the host until the last
//! owner releases it.
//!
//! The host writes [`HostMessage`] lines to the process's stdin and reads [`ExtensionMessage`]
//! lines from its stdout. Every line holds one message of at most [`MAX_LINE`] bytes.
//!
//! 1. The host sends [`HostMessage::Hello`] with the protocol version, a purpose and the
//!    capabilities it wants. The process answers [`ExtensionMessage::Ready`] with its own
//!    version, which may be older, and the capabilities it supports from that list. Anything
//!    else ends the session.
//! 2. Requests carry a unique id, a method, a deadline and optionally a resource [`Handle`] and
//!    revision. Every request gets exactly one answer: a result, an error or a cancellation.
//!    Answers may come in any order (see [`Context::defer`]). The host may cancel a request at
//!    any time. A late answer to a cancelled request is ignored.
//! 3. [`HostMessage::Release`] says that the host no longer uses a handle.
//! 4. [`ExtensionMessage::Refresh`] asks the host to render a view again, at any time after
//!    the handshake.
//! 5. [`HostMessage::SettingsChanged`] carries new setting values after the user changed one,
//!    in order with the requests. Only extensions that declare `[[settings]]` receive it.
//! 6. [`ExtensionMessage::Dialog`] shows a native dialog (see [`crate::dialog`]) at any time
//!    after the handshake. The user's answer arrives as [`HostMessage::Answer`], in order with
//!    the requests. A custom editor can name a document [`Handle`] with the dialog; the answer
//!    then arrives as [`crate::editors::Input::Answer`] on that document instead.
//!    [`ExtensionMessage::Progress`] reports progress of a running request; the
//!    host shows it until that request is answered or the session ends.
//! 7. [`ExtensionMessage::Notify`] reports something without a request, for example problems a
//!    language server found later. Its method is also the capability that allows it.
//! 8. [`HostMessage::Shutdown`] or the end of stdin asks the process to exit. The host kills it
//!    after a short grace period and never restarts it on its own.
//!
//! Use [`serve()`] from the extension's `main` to handle this exchange.

mod encoded;
mod serve;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::settings::Settings;

pub use encoded::Encoded;
pub use serve::{Context, Incoming, Notifier, Reply, Responder, Service, serve, serve_io};

/// Session protocol version. The host also speaks the previous version.
pub const VERSION: u32 = 1;
/// Largest encoded message in bytes, without the line terminator.
pub const MAX_LINE: usize = 4 * 1024 * 1024;
/// Largest encoded [`ExtensionMessage::Result`] in bytes, except for commands (see
/// [`reply_limit`]). The host fails the request of a larger one with an error.
pub const MAX_REPLY: usize = 2 * 1024 * 1024;
/// Largest encoded [`ExtensionMessage::Notify`] in bytes.
pub const MAX_NOTIFY: usize = 2 * 1024 * 1024;
/// Most notifications per second. The host drops more.
pub const MAX_NOTIFY_RATE: u32 = 100;
/// Purpose of the one session a package has per window. It carries the package's views, custom
/// editors, language tools and commands. Agent targets run in processes of their own.
pub const PURPOSE: &str = "extension";
/// Most capabilities one side may name in the handshake.
pub const MAX_CAPABILITIES: usize = 32;
/// Longest purpose, capability or method name in bytes.
pub const MAX_NAME: usize = 64;
/// Longest error message in bytes.
pub const MAX_MESSAGE: usize = 4096;

/// Opaque reference to a host resource, such as an open document. Only the host issues handles.
/// They carry no meaning beyond identity and are never reused within one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct Handle(pub u64);

/// A message from the host to the extension process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum HostMessage {
    /// First message of every session.
    #[non_exhaustive]
    Hello {
        /// Protocol version of the host.
        api_version: u32,
        /// Why the host started the session: [`PURPOSE`], or `target.…` for an agent target.
        purpose: String,
        /// Capabilities the host wants, required ones first.
        capabilities: Vec<String>,
        /// Effective values of the extension's declared settings; omitted when it has none.
        #[serde(default, skip_serializing_if = "Settings::is_empty")]
        settings: Settings,
    },
    /// A request that expects exactly one answer with the same id.
    #[non_exhaustive]
    Request {
        /// Unique and increasing within the session.
        id: u64,
        /// Operation name from one of the negotiated capabilities.
        method: String,
        /// Milliseconds until the host gives up and cancels the request.
        deadline_ms: u64,
        /// Resource the request refers to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        handle: Option<Handle>,
        /// Version of that resource the request was built from.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<u64>,
        /// Method-specific arguments.
        #[serde(default)]
        params: Value,
    },
    /// Stop working on a request. Answer with [`ExtensionMessage::Cancelled`] unless already done.
    #[non_exhaustive]
    Cancel {
        /// Id of the request.
        id: u64,
    },
    /// The user changed a setting. Replaces all earlier values; requests that follow use them.
    #[non_exhaustive]
    SettingsChanged {
        /// The new effective values.
        settings: Settings,
    },
    /// The user answered a dialog the extension showed with [`ExtensionMessage::Dialog`].
    #[non_exhaustive]
    Answer {
        /// The answer, with the dialog's token.
        answer: crate::dialog::Answer,
    },
    /// The host dropped a handle. Free everything that belongs to it.
    #[non_exhaustive]
    Release {
        /// The released handle.
        handle: Handle,
    },
    /// Exit soon. The host kills the process after a grace period.
    Shutdown,
}

/// A message from the extension process to the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ExtensionMessage {
    /// Answer to [`HostMessage::Hello`].
    Ready {
        /// Version of the extension, at most the host's.
        api_version: u32,
        /// Supported capabilities, a subset of the requested ones.
        capabilities: Vec<String>,
    },
    /// Successful answer.
    Result {
        /// Id of the request.
        id: u64,
        /// Method-specific result.
        #[serde(default)]
        value: Value,
    },
    /// Failed answer, shown to the user.
    Error {
        /// Id of the request.
        id: u64,
        /// Short explanation of at most [`MAX_MESSAGE`] bytes.
        message: String,
    },
    /// The request was cancelled before it finished.
    Cancelled {
        /// Id of the request.
        id: u64,
    },
    /// Ask the host to render `view` again. Not an answer; the host limits how often it acts.
    Refresh {
        /// Manifest id of the view.
        view: String,
    },
    /// Show a native dialog. Not an answer; the user's answer arrives as
    /// [`HostMessage::Answer`], or as [`crate::editors::Input::Answer`] on `handle`.
    Dialog {
        /// The dialog to show.
        dialog: crate::dialog::Dialog,
        /// The open document the dialog belongs to (custom editors only). The answer then
        /// arrives as editor input on that document, so its effect updates the tab.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        handle: Option<Handle>,
    },
    /// Progress of the running request `id`. Not an answer; the host drops updates that come
    /// faster than [`MAX_PROGRESS_RATE`] per second.
    Progress {
        /// Id of the request.
        id: u64,
        /// What is happening, one line of at most [`MAX_PROGRESS_TITLE`] bytes.
        title: String,
        /// How far along the work is, 0 to 100, when known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        percent: Option<u8>,
        /// Whether the user may cancel the request. Cancelling sends [`HostMessage::Cancel`].
        #[serde(default)]
        cancellable: bool,
    },
    /// Report something without a request. Not an answer. Only sent when the handshake agreed
    /// on the capability named like `method`, because older hosts do not know this message.
    Notify {
        /// What is reported, for example `language.publish`.
        method: String,
        /// Resource it refers to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        handle: Option<Handle>,
        /// Version of that resource it was made from.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<u64>,
        /// Method-specific content.
        #[serde(default)]
        params: Value,
    },
}

/// Most progress updates per request and second that the host shows.
pub const MAX_PROGRESS_RATE: u32 = 10;
/// Longest progress title in bytes.
pub const MAX_PROGRESS_TITLE: usize = 128;

/// Whether a progress update is valid: a one-line title and a percentage of at most 100.
pub fn valid_progress(title: &str, percent: Option<u8>) -> bool {
    !title.trim().is_empty()
        && title.len() <= MAX_PROGRESS_TITLE
        && !title.chars().any(char::is_control)
        && percent.is_none_or(|percent| percent <= 100)
}

impl HostMessage {
    /// [`HostMessage::Hello`] for `purpose`, asking for `capabilities`.
    pub fn hello(
        api_version: u32,
        purpose: impl Into<String>,
        capabilities: Vec<String>,
        settings: Settings,
    ) -> Self {
        Self::Hello {
            api_version,
            purpose: purpose.into(),
            capabilities,
            settings,
        }
    }

    /// [`HostMessage::Request`] `id` for `method`, without handle or revision.
    pub fn request(id: u64, method: impl Into<String>, deadline_ms: u64, params: Value) -> Self {
        Self::Request {
            id,
            method: method.into(),
            deadline_ms,
            handle: None,
            revision: None,
            params,
        }
    }

    /// Adds the resource and its revision to a [`HostMessage::Request`].
    #[must_use]
    pub const fn with_resource(mut self, resource: Option<Handle>, version: Option<u64>) -> Self {
        if let Self::Request {
            handle, revision, ..
        } = &mut self
        {
            *handle = resource;
            *revision = version;
        }
        self
    }

    /// [`HostMessage::Cancel`] of the request `id`.
    pub const fn cancel(id: u64) -> Self {
        Self::Cancel { id }
    }

    /// [`HostMessage::SettingsChanged`] with the new `settings`.
    pub const fn settings_changed(settings: Settings) -> Self {
        Self::SettingsChanged { settings }
    }

    /// [`HostMessage::Answer`] to a dialog.
    pub const fn answer(answer: crate::dialog::Answer) -> Self {
        Self::Answer { answer }
    }

    /// [`HostMessage::Release`] of `handle`.
    pub const fn release(handle: Handle) -> Self {
        Self::Release { handle }
    }
}

impl ExtensionMessage {
    /// Request id this message answers, or `None` for the handshake.
    pub const fn id(&self) -> Option<u64> {
        match self {
            Self::Ready { .. }
            | Self::Refresh { .. }
            | Self::Dialog { .. }
            | Self::Progress { .. }
            | Self::Notify { .. } => None,
            Self::Result { id, .. } | Self::Error { id, .. } | Self::Cancelled { id } => Some(*id),
        }
    }
}

/// Largest answer to `method` in bytes. A command may return a whole document, which JSON makes
/// longer, so it gets the full line.
pub fn reply_limit(method: &str) -> usize {
    if method == crate::extension::EVENT_CAPABILITY {
        MAX_LINE
    } else {
        MAX_REPLY
    }
}

/// Whether `name` is a valid purpose, capability or method: lowercase ASCII letters, digits,
/// `-` and `.`, at most [`MAX_NAME`] bytes, starting with a letter.
pub fn valid_name(name: &str) -> bool {
    name.len() <= MAX_NAME
        && name
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_lowercase())
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'.'
        })
}

/// Capabilities the extension may report for `requested`: the supported ones that the host asked
/// for, in the host's order and without duplicates.
pub fn negotiate(requested: &[String], supported: &[&str]) -> Vec<String> {
    let mut accepted: Vec<String> = Vec::new();
    for name in requested {
        if supported.contains(&name.as_str()) && !accepted.contains(name) {
            accepted.push(name.clone());
        }
    }
    accepted
}
