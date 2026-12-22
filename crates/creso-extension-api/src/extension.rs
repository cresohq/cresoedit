//! Commands and sidebar documents: the events a user action sends and the effects that answer
//! them.
//!
//! A package with nothing but commands and a sidebar calls [`run`]: CresoEdit starts the
//! executable for every event and keeps nothing running. A package that also has views, custom
//! editors or language tools calls [`crate::session::serve()`] instead and receives the same
//! events through [`crate::session::Service::event`] in its running session (capability
//! [`EVENT_CAPABILITY`]).
//!
//! Keep stdout for the protocol.

pub mod document;

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

use crate::protocol;
use crate::settings::Settings;

pub use document::Document;

/// Current `api_version` for packages with `kind = "extension"` (stable from version 1 under the
/// N-1 compatibility rule; see "Compatibility" in `docs/extension-api.md`).
pub const VERSION: u32 = 1;
/// Limit for one encoded request or response, including JSON escaping.
pub const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum size of a status bar label in UTF-8 bytes.
pub const MAX_LABEL: usize = 48;
/// Session capability, and the method, that delivers an [`Event`] and expects an [`Effect`].
pub const EVENT_CAPABILITY: &str = "extension.event";

/// Versioned envelope shared by the host and the SDK.
///
/// Since API 1.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Envelope<T> {
    /// Wire version. Unknown versions must be rejected before dispatch.
    pub api_version: u32,
    /// Operation or result.
    pub payload: T,
    /// Effective values of the extension's declared settings, sent with every request. Empty
    /// (and omitted on the wire) for extensions without settings and in responses.
    #[serde(default, skip_serializing_if = "Settings::is_empty")]
    pub settings: Settings,
}

impl<T> Envelope<T> {
    /// Wraps a message for the current host.
    pub const fn new(payload: T) -> Self {
        Self {
            api_version: VERSION,
            payload,
            settings: Settings::new(),
        }
    }

    /// Wraps a request together with the extension's current setting values.
    pub const fn with_settings(payload: T, settings: Settings) -> Self {
        Self {
            api_version: VERSION,
            payload,
            settings,
        }
    }
}

/// An event activated by a user action. Later versions may add events, so answer unknown ones
/// with [`Effect::None`] or an error.
///
/// Since API 1.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Event {
    /// A command runs, with the context its manifest entry asks for. Match it with `..`: later
    /// versions may add fields.
    #[non_exhaustive]
    Command {
        /// Local command ID from the package manifest.
        id: String,
        /// The selected text, for `access = "read-selection"` and `"edit-selection"`.
        #[serde(default)]
        selection: Option<Selection>,
        /// The focused document, for `access = "read-document"` and `"edit-document"`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        document: Option<Document>,
        /// The Explorer item or tab the command was chosen from. Absent for the palette,
        /// the status bar, shortcuts, and the editor menu.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<Target>,
        /// Id of the gutter icon or inline hint whose click ran the command (see
        /// [`crate::language::decorations`]). Absent otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<String>,
        /// The focused file, sent only to commands that declare `focused_file = true`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<FocusedFile>,
        /// Folder of the open project, sent only to commands that declare `project = true`: a
        /// local path, or `ssh://host/path`. Absent without an open project.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<String>,
    },
    /// The user answered a dialog that an earlier invocation returned with
    /// [`Effect::Dialog`].
    #[non_exhaustive]
    Answer {
        /// Id of the command whose invocation showed the first dialog of this exchange.
        command: String,
        /// The answer, with the dialog's token.
        answer: crate::dialog::Answer,
        /// The selection when the dialog was answered, when the command declares access to it.
        /// [`Effect::ReplaceSelection`] then replaces it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selection: Option<Selection>,
        /// The focused document when the dialog was answered, when the command declares access
        /// to it. Edits refer to this text, not to the one the command received.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        document: Option<Document>,
    },
    /// List, open or save a virtual document in this extension's sidebar.
    #[non_exhaustive]
    Documents {
        /// Includes only the data for this action.
        action: protocol::Action,
        /// The credential the user entered, for packages that declare `credential_help`.
        /// Answer `Response::Error { needs_credentials: true, .. }` to ask for it again.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret: Option<Secret>,
    },
}

impl Event {
    /// A run of the command `id` without any context, for tests of an extension. Unlike a
    /// literal [`Event::Command`], it still compiles when a later version adds fields.
    pub fn command(id: impl Into<String>) -> Self {
        Self::Command {
            id: id.into(),
            selection: None,
            document: None,
            target: None,
            item: None,
            file: None,
            project: None,
        }
    }

    /// The answer `answer` to a dialog that the command `command` showed, without context.
    pub fn answer(command: impl Into<String>, answer: crate::dialog::Answer) -> Self {
        Self::Answer {
            command: command.into(),
            answer,
            selection: None,
            document: None,
        }
    }

    /// The sidebar `action`, without a credential.
    pub const fn documents(action: protocol::Action) -> Self {
        Self::Documents {
            action,
            secret: None,
        }
    }

    /// Adds a selection to a command or answer. The `with_…` methods of events take a value or
    /// an `Option`; `None` removes it.
    #[must_use]
    pub fn with_selection(mut self, value: impl Into<Option<Selection>>) -> Self {
        if let Self::Command { selection, .. } | Self::Answer { selection, .. } = &mut self {
            *selection = value.into();
        }
        self
    }

    /// Adds the focused document to a command or answer.
    #[must_use]
    pub fn with_document(mut self, value: impl Into<Option<Document>>) -> Self {
        if let Self::Command { document, .. } | Self::Answer { document, .. } = &mut self {
            *document = value.into();
        }
        self
    }

    /// Adds the Explorer item or tab a command was chosen from.
    #[must_use]
    pub fn with_target(mut self, value: impl Into<Option<Target>>) -> Self {
        if let Self::Command { target, .. } = &mut self {
            *target = value.into();
        }
        self
    }

    /// Adds the id of the gutter icon or inline hint whose click ran a command.
    #[must_use]
    pub fn with_item(mut self, value: impl Into<String>) -> Self {
        if let Self::Command { item, .. } = &mut self {
            *item = Some(value.into());
        }
        self
    }

    /// Adds the focused file to a command.
    #[must_use]
    pub fn with_file(mut self, value: impl Into<Option<FocusedFile>>) -> Self {
        if let Self::Command { file, .. } = &mut self {
            *file = value.into();
        }
        self
    }

    /// Adds the project folder to a command.
    #[must_use]
    pub fn with_project(mut self, value: impl Into<String>) -> Self {
        if let Self::Command { project, .. } = &mut self {
            *project = Some(value.into());
        }
        self
    }

    /// Adds the stored credential to a sidebar action.
    #[must_use]
    pub fn with_secret(mut self, value: impl Into<Option<Secret>>) -> Self {
        if let Self::Documents { secret, .. } = &mut self {
            *secret = value.into();
        }
        self
    }
}

/// The file or folder a context-menu command was chosen for.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Target {
    /// Path of the item: a local path, or `ssh://host/path` in SSH projects.
    pub path: String,
    /// Whether the item is a folder.
    pub is_folder: bool,
}

impl Target {
    /// The file or folder `path`.
    pub fn new(path: impl Into<String>, is_folder: bool) -> Self {
        Self {
            path: path.into(),
            is_folder,
        }
    }
}

/// The file that has focus in the window when a command runs.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct FocusedFile {
    /// Path of the file: a local path, or `ssh://host/path` in SSH projects.
    pub path: String,
    /// Editor language key of the file.
    pub language: String,
}

impl FocusedFile {
    /// The file `path` in the editor language `language`.
    pub fn new(path: impl Into<String>, language: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            language: language.into(),
        }
    }
}

/// A stored credential. `Debug` never shows the value, so logging an [`Event`] cannot leak it.
///
/// Since API 1.
#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Selection {
    /// Editor language key.
    pub language: String,
    /// Selected text.
    pub text: String,
}

impl Selection {
    /// The selected `text` in a document of the editor language `language`.
    pub fn new(language: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            language: language.into(),
            text: text.into(),
        }
    }
}

/// A proposed host action. The host checks it against the invoking contribution.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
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
    /// Change the captured document as one undo step. Needs `access = "edit-document"`. The
    /// host applies nothing when the document changed since the command started.
    EditDocument {
        /// Disjoint edits in increasing order, relative to [`Document::text`] (see
        /// [`document::validate_edits`]).
        edits: Vec<crate::editors::Replacement>,
        /// Byte range to select afterwards, in the changed text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selection: Option<std::ops::Range<usize>>,
    },
    /// Open a file of the project.
    OpenFile {
        /// Path relative to the project folder, or an absolute path inside it.
        path: String,
        /// Line to jump to, starting at 1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
        /// Column to jump to, starting at 1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<u32>,
    },
    /// Show a native dialog. Its answer arrives as [`Event::Answer`]; a
    /// notification without buttons needs none.
    Dialog {
        /// The dialog to show.
        dialog: crate::dialog::Dialog,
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

/// JSON schema of the per-action envelopes, session messages and method payloads.
///
/// CresoEdit's tests pin it, so a protocol change cannot go unnoticed (see "Compatibility" in
/// `docs/extension-api.md`).
#[cfg(feature = "schema")]
pub fn schema() -> serde_json::Value {
    use crate::{editors as e, language as l, session, ui};

    // Session method arguments and results are opaque JSON in the envelopes.
    // Pin their concrete roots separately so their nested types are checked too.
    serde_json::json!({
        "session": {
            "version": session::VERSION,
            "messages": schemars::schema_for!((session::HostMessage, session::ExtensionMessage)),
            "targets": schemars::schema_for!((crate::targets::Prepare,crate::targets::Prepared,crate::targets::Status)),
            "views": schemars::schema_for!((ui::EventBatch, ui::RenderParams, ui::ActivateParams,
                ui::ViewModel, ui::Activation, ui::Topic, ui::panel::RowsParams, ui::panel::Rows,
                ui::panel::EventParams)),
            "editors": schemars::schema_for!((e::OpenParams, e::Layout, e::RowsParams, e::Rows,
                e::InputParams, e::RestoreParams, e::SaveParams, e::Effect, e::transfer::Part,
                e::Surface, e::TileParams, e::Tile, e::CanvasUpdate, e::TextUpdate)),
            "navigation": schemars::schema_for!((l::PositionParams, l::Locations,
                l::RenameParams, l::WorkspaceEdit)),
            "language": schemars::schema_for!((l::OpenedParams, l::ChangedParams, l::SavedParams,
                l::HoverParams, l::Hover, l::Report, l::CompleteParams, l::Completions,
                l::FormatParams, l::Formatted, l::ColorDecoration, l::FormatColorParams,
                l::FormattedColor, l::TextScope)),
        },
        "api_version": VERSION,
        "request": schemars::schema_for!(Envelope<Event>),
        "response": schemars::schema_for!(Envelope<Effect>),
    })
}

/// Runs one event handler on stdin and stdout. Call this from the extension's `main`.
///
/// # Errors
/// Returns an error on I/O failure, malformed input, unsupported version or oversized data.
pub fn run(handler: impl FnOnce(Event) -> Effect) -> io::Result<()> {
    run_with_settings(|event, _| handler(event))
}

/// Like [`run`], but also passes the effective values of the settings the manifest declares
/// (`[[settings]]`). Every invocation receives the values current at that moment.
///
/// # Errors
/// Same as [`run`].
pub fn run_with_settings(handler: impl FnOnce(Event, Settings) -> Effect) -> io::Result<()> {
    dispatch(io::stdin().lock(), io::stdout().lock(), handler)
}

fn dispatch(
    input: impl Read,
    mut output: impl Write,
    handler: impl FnOnce(Event, Settings) -> Effect,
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
    let reply = serde_json::to_vec(&Envelope::new(handler(request.payload, request.settings)))?;
    if reply.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("extension response too large"));
    }
    output.write_all(&reply)?;
    output.flush()
}

#[cfg(test)]
mod tests;
