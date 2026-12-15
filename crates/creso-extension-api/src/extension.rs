//! Rust entry point for multi-purpose native extensions. One invocation handles one event.
//! Keep stdout for the protocol. CresoEdit starts the executable on demand.

use std::io::{self, BufRead, Read, Write};

use serde::{Deserialize, Serialize};

use crate::settings::Settings;
use crate::{protocol, session};

/// Current `api_version` for packages with `kind = "extension"` (stable from version 1 under the
/// N-1 compatibility rule; see "Compatibility" in `docs/extension-api.md`).
pub const VERSION: u32 = 1;
/// Limit for one encoded request or response, including JSON escaping.
pub const MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Maximum size of a status bar label in UTF-8 bytes.
pub const MAX_LABEL: usize = 48;

/// Versioned envelope shared by the host and the SDK.
///
/// Since API 1.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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

/// An event activated by a user action.
///
/// Since API 1.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// An invocation from the command palette or status bar.
    Command {
        /// Local command ID from the package manifest.
        id: String,
        /// Provided only when the command requests access.
        selection: Option<Selection>,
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
    },
    /// The user answered a dialog that an earlier invocation returned with
    /// [`Effect::Dialog`].
    Answer {
        /// Id of the command whose invocation showed the first dialog of this exchange.
        command: String,
        /// The answer, with the dialog's token.
        answer: crate::dialog::Answer,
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

/// The file or folder a context-menu command was chosen for.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Target {
    /// Path of the item: a local path, or `ssh://host/path` in SSH projects.
    pub path: String,
    /// Whether the item is a folder.
    pub is_folder: bool,
}

/// The file that has focus in the window when a command runs.
///
/// Since API 1.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FocusedFile {
    /// Path of the file: a local path, or `ssh://host/path` in SSH projects.
    pub path: String,
    /// Editor language key of the file.
    pub language: String,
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
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Selection {
    /// Editor language key.
    pub language: String,
    /// Selected text.
    pub text: String,
}

/// A proposed host action. The host checks it against the invoking contribution.
///
/// Since API 1.
#[derive(Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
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
    /// Show a native dialog. Its answer arrives as [`Event::Answer`] in a new invocation; a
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

/// Entry point for a package that has commands and sessions (custom editors, views, language
/// tools) in one executable. Call this from the extension's `main`.
///
/// The host starts the executable in two ways, and this tells them apart by the first line of
/// stdin. A session begins with a `hello` message and is served like [`session::serve`] with
/// `capabilities` and `service`. Anything else is one command envelope that `commands` answers
/// like [`run_with_settings`]. `commands` and `service` only run in their own mode.
///
/// Since API 1.
///
/// # Errors
/// Same as [`run`] for a command and [`session::serve`] for a session.
pub fn run_or_serve(
    commands: impl FnOnce(Event, Settings) -> Effect,
    capabilities: &[&str],
    service: impl session::Service,
) -> io::Result<()> {
    run_or_serve_io(
        io::BufReader::new(io::stdin()),
        io::stdout().lock(),
        commands,
        capabilities,
        service,
    )
}

/// [`run_or_serve`] on any byte streams, for tests and custom transports.
///
/// # Errors
/// Same as [`run_or_serve`].
pub fn run_or_serve_io(
    mut input: impl BufRead + Send + 'static,
    output: impl Write,
    commands: impl FnOnce(Event, Settings) -> Effect,
    capabilities: &[&str],
    service: impl session::Service,
) -> io::Result<()> {
    let mut first = Vec::new();
    // A line longer than a request is no valid start of either mode.
    (&mut input)
        .take(MAX_BYTES + 1)
        .read_until(b'\n', &mut first)?;
    if is_hello(&first) {
        return session::serve_io(
            io::Cursor::new(first).chain(input),
            output,
            capabilities,
            service,
        );
    }
    dispatch(io::Cursor::new(first).chain(input), output, commands)
}

/// Whether `line` is a session `hello`. A command envelope has no top-level `type`, and
/// unparsable text (a pretty-printed envelope starts with `{`) is a command too.
fn is_hello(line: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Probe {
        r#type: Option<String>,
    }
    serde_json::from_slice::<Probe>(line)
        .is_ok_and(|probe| probe.r#type.as_deref() == Some("hello"))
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
