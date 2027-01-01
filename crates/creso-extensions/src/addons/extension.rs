//! What a `kind = "extension"` package contributes, and its commands and document sidebar.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use creso_extension_api::editors::Replacement;
use creso_extension_api::extension::{Document, Effect, Event, MAX_LABEL, Selection, document};
use creso_extension_api::protocol::{Action, Response};

use self::runner::Runner;
use super::settings::{LiveSettings, SecretStore};
use super::{AddonCommand, AddonManifest, AddonRuntime, EditorAccess};
use crate::editor_api::{CommandEffect, CommandRequest};
use crate::native_binary::NativeBinary;
use crate::session::{SessionProgram, SessionRegistry};
use crate::{Extension, ExtensionError};

pub(crate) mod compat;
pub(crate) mod runner;

pub use compat::{OLDEST_EXTENSION_API, SUPPORTED_EXTENSION_APIS};

/// Largest selection a command receives, in bytes.
const MAX_SELECTION: usize = 32 * 1024;
/// Longest message a command shows, in bytes.
const MAX_TEXT: usize = 4096;
/// Most text that replaces a selection, in bytes.
const MAX_REPLACEMENT: usize = 256 * 1024;
/// Time a command or status button may take.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 60 } else { 10 });
/// Time a document action may take: sidebars often talk to another program (Joplin's Web
/// Clipper) or a server, and a save that is cut off may already have been written.
const DOCUMENT_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 60 } else { 25 });

/// One shared executable and its manifest-derived activation points.
#[derive(Debug)]
pub struct NativeExtension {
    runner: Arc<Runner>,
    commands: Vec<AddonCommand>,
    /// Ids of the commands that run right now.
    running: Mutex<HashSet<String>>,
    sidebar: Option<Extension>,
    views: Vec<crate::views::ViewContribution>,
    topics: Vec<creso_extension_api::ui::Topic>,
    editors: Vec<crate::editors::EditorContribution>,
    language_tools: Vec<crate::language_tools::LanguageToolContribution>,
}

/// Validated result of a command invocation.
#[derive(Debug)]
pub enum CommandOutcome {
    /// Apply the regular editor permission and document revision checks.
    Editor(CommandEffect),
    /// Update the invoking command's status bar button.
    Status(String),
    /// Show a validated dialog; its answer goes to [`NativeExtension::answer`].
    Dialog(creso_extension_api::dialog::Dialog),
    /// Change the document the command received. Checked against its text.
    EditDocument {
        /// Disjoint edits in increasing order, on character boundaries.
        edits: Vec<Replacement>,
        /// Byte range to select afterwards, in the changed text.
        selection: Option<std::ops::Range<usize>>,
    },
    /// Open a file, which the caller restricts to the project.
    OpenFile {
        /// Path relative to the project folder, or absolute.
        path: String,
        /// Line to jump to, starting at 1.
        line: Option<u32>,
        /// Column to jump to, starting at 1.
        column: Option<u32>,
    },
}

impl NativeExtension {
    pub(super) fn runtime(manifest: &AddonManifest, binary: Arc<NativeBinary>) -> AddonRuntime {
        let settings = LiveSettings::new(&manifest.id, &manifest.settings, SecretStore::for_user());
        let runner = Arc::new(Runner::new(manifest, binary, settings));
        let sidebar = manifest.document_search.as_ref().map(|placeholder| {
            Extension::sidebar(manifest, placeholder.clone(), Arc::clone(&runner))
        });
        AddonRuntime::Extension(Arc::new(Self {
            runner,
            commands: manifest.commands.clone(),
            running: Mutex::default(),
            sidebar,
            views: manifest.views.clone(),
            topics: manifest.events.clone(),
            editors: manifest.editors.clone(),
            language_tools: manifest.language_tools.clone(),
        }))
    }

    /// The extension's settings in this window, when its manifest declares any.
    pub fn settings(&self) -> Option<&LiveSettings> {
        self.runner.settings()
    }

    /// Uses the sessions of window `id` from `registry` for commands and the sidebar. Call it
    /// once, before the first command.
    pub fn attach(&self, id: u64, registry: Arc<SessionRegistry>) {
        self.runner.attach(id, registry);
    }

    /// Path of the extension's executable, extracted on first use and kept while this runtime
    /// lives. Blocking: call off the UI thread.
    ///
    /// # Errors
    /// Fails when the executable cannot be extracted.
    pub fn executable(&self) -> Result<std::path::PathBuf, ExtensionError> {
        self.runner.binary().path()
    }

    /// Optional document provider contributed by this package.
    pub const fn sidebar(&self) -> Option<&Extension> {
        self.sidebar.as_ref()
    }

    /// Status items and sidebar trees declared by the package.
    pub fn views(&self) -> &[crate::views::ViewContribution] {
        &self.views
    }

    /// Event topics the views receive.
    pub fn topics(&self) -> &[creso_extension_api::ui::Topic] {
        &self.topics
    }

    /// File tabs declared by the package.
    pub fn editors(&self) -> &[crate::editors::EditorContribution] {
        &self.editors
    }

    /// The shared executable, for tests of its extraction.
    #[cfg(test)]
    pub(crate) fn binary(&self) -> &NativeBinary {
        self.runner.binary()
    }

    /// Language tools declared by the package.
    pub fn language_tools(&self) -> &[crate::language_tools::LanguageToolContribution] {
        &self.language_tools
    }

    /// The executable as a session program.
    pub fn session_program(&self) -> SessionProgram {
        self.runner.program()
    }

    /// Run one declared command on a background executor.
    ///
    /// # Errors
    /// Fails for missing context, protocol violations, timeouts and process errors.
    pub fn run(&self, request: &CommandRequest<'_>) -> Result<CommandOutcome, ExtensionError> {
        let command = self.command(request.command)?;
        // Do not queue obsolete snapshots or let repeated clicks flood the executor.
        let _running = self.begin(command).ok_or_else(|| {
            ExtensionError::Provider("An extension command is already running".into())
        })?;
        let (selection, document) = context(command, request)?;
        let mut event = Event::command(command.id.clone())
            .with_selection(selection)
            .with_document(document)
            .with_target(request.target.clone())
            .with_file(request.file.clone().filter(|_| command.focused_file));
        if let Some(item) = &request.item {
            event = event.with_item(item.clone());
        }
        if let Some(project) = request.project.as_ref().filter(|_| command.project) {
            event = event.with_project(project.clone());
        }
        self.finish(command, request, event)
    }

    /// Sends the user's answer to a dialog that a command showed. `request` holds the command
    /// and its context at this moment, so the answer may change the document like the command.
    /// The answer also arrives when that context is missing, for example because the file was
    /// closed.
    ///
    /// # Errors
    /// Fails for undeclared commands, protocol violations, timeouts and process errors.
    pub fn answer(
        &self,
        request: &CommandRequest<'_>,
        answer: creso_extension_api::dialog::Answer,
    ) -> Result<CommandOutcome, ExtensionError> {
        let command = self.command(request.command)?;
        let (selection, document) = context(command, request).unwrap_or_default();
        let event = Event::answer(command.id.clone(), answer)
            .with_selection(selection)
            .with_document(document);
        self.finish(command, request, event)
    }

    fn command(&self, id: &str) -> Result<&AddonCommand, ExtensionError> {
        self.commands
            .iter()
            .find(|item| item.id == id)
            .ok_or(ExtensionError::InvalidResponse)
    }

    /// Marks `command` as running, unless it runs already. Without a session, only one command
    /// of the package runs at a time.
    fn begin(&self, command: &AddonCommand) -> Option<Running<'_>> {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        let free = self.runner.has_session() || running.is_empty();
        (free && running.insert(command.id.clone())).then(|| Running {
            commands: &self.running,
            id: command.id.clone(),
        })
    }

    /// Runs `event` and checks its effect against what `command` may do.
    fn finish(
        &self,
        command: &AddonCommand,
        request: &CommandRequest<'_>,
        event: Event,
    ) -> Result<CommandOutcome, ExtensionError> {
        let access = command.access.unwrap_or_default();
        let invalid = |reason: &str| {
            ExtensionError::Provider(format!("The extension sent an invalid result: {reason}"))
        };
        let effect = match self.runner.invoke(event, COMMAND_TIMEOUT)? {
            Effect::None => CommandEffect::None,
            Effect::Message { text } if text.len() <= MAX_TEXT => CommandEffect::Message { text },
            Effect::ReplaceSelection { text }
                if access.edits_selection() && text.len() <= MAX_REPLACEMENT =>
            {
                CommandEffect::ReplaceSelection { text }
            }
            Effect::EditDocument { edits, selection } if access == EditorAccess::EditDocument => {
                let text = request
                    .document
                    .as_ref()
                    .map(|document| document.text.as_str())
                    .ok_or_else(|| invalid("it edits a document it did not receive"))?;
                document::validate_edits(&edits, selection.as_ref(), text).map_err(invalid)?;
                return Ok(CommandOutcome::EditDocument { edits, selection });
            }
            Effect::OpenFile { path, line, column } => {
                document::validate_open(&path, line, column).map_err(invalid)?;
                return Ok(CommandOutcome::OpenFile { path, line, column });
            }
            Effect::Status { label }
                if command.status_label.is_some()
                    && !label.trim().is_empty()
                    && label.len() <= MAX_LABEL
                    && !label.chars().any(char::is_control) =>
            {
                return Ok(CommandOutcome::Status(label));
            }
            Effect::Dialog { dialog } => {
                dialog.validate().map_err(|error| {
                    ExtensionError::Provider(format!(
                        "The extension showed an invalid dialog: {error}"
                    ))
                })?;
                return Ok(CommandOutcome::Dialog(dialog));
            }
            _ => return Err(ExtensionError::InvalidResponse),
        };
        Ok(CommandOutcome::Editor(effect))
    }

    /// Runs one document action. `secret` is the stored credential of a package that declares
    /// `credential_help`; no other package receives one.
    pub(crate) fn documents(
        runner: &Runner,
        action: Action,
        secret: Option<String>,
    ) -> Result<Response, ExtensionError> {
        let expected: fn(&Response) -> bool = match &action {
            Action::Create {
                kind: crate::protocol::ItemKind::Document,
                ..
            } => {
                |result| matches!(result, Response::Created { item } if item.kind == crate::protocol::ItemKind::Document)
            }
            Action::Create {
                kind: crate::protocol::ItemKind::Folder,
                ..
            } => {
                |result| matches!(result, Response::Created { item } if item.kind == crate::protocol::ItemKind::Folder)
            }
            Action::Rename { .. } | Action::Move { .. } | Action::Trash { .. } => {
                |result| matches!(result, Response::Changed)
            }
            Action::List { .. } => |result: &Response| matches!(result, Response::List { .. }),
            Action::Open { .. } => |result: &Response| matches!(result, Response::Document { .. }),
            Action::Save { .. } => |result: &Response| matches!(result, Response::Saved { .. }),
            _ => |_: &Response| false,
        };
        let secret = secret.map(creso_extension_api::extension::Secret::new);
        match runner.invoke(
            Event::documents(action).with_secret(secret),
            DOCUMENT_TIMEOUT,
        )? {
            Effect::Documents { response }
                if expected(&response) && valid_document_response(&response) =>
            {
                Ok(response)
            }
            _ => Err(ExtensionError::InvalidResponse),
        }
    }
}

/// A command that runs. Dropping it lets the command run again.
struct Running<'a> {
    commands: &'a Mutex<HashSet<String>>,
    id: String,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id);
    }
}

/// The text `command` receives from `request`: only what its manifest entry declares.
fn context(
    command: &AddonCommand,
    request: &CommandRequest<'_>,
) -> Result<(Option<Selection>, Option<Document>), ExtensionError> {
    let access = command.access.unwrap_or_default();
    let selection = if access.reads_selection() {
        let (language, text) = request
            .language
            .zip(request.selection)
            .ok_or(ExtensionError::InvalidResponse)?;
        if text.len() > MAX_SELECTION {
            return Err(ExtensionError::InvalidResponse);
        }
        Some(Selection::new(language, text))
    } else {
        None
    };
    let document = if access.reads_document() {
        let document = request
            .document
            .clone()
            .ok_or(ExtensionError::InvalidResponse)?;
        if document.text.len() > document::MAX_DOCUMENT {
            return Err(ExtensionError::InvalidResponse);
        }
        Some(document)
    } else {
        None
    };
    Ok((selection, document))
}

fn valid_document_response(response: &Response) -> bool {
    let field = |text: &str| {
        !text.trim().is_empty() && text.len() <= 1024 && !text.chars().any(char::is_control)
    };
    match response {
        Response::Created { item } => field(&item.id) && field(&item.label),
        Response::Changed => true,
        Response::List { items, .. } => {
            let mut ids = std::collections::HashSet::new();
            items.len() <= 256
                && items
                    .iter()
                    .all(|item| field(&item.id) && field(&item.label) && ids.insert(&item.id))
        }
        Response::Document {
            title,
            language,
            revision,
            ..
        } => field(title) && field(language) && field(revision),
        Response::Saved { revision } => field(revision),
        // Errors, and responses of newer SDK versions, are no document response.
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Item, ItemKind};

    #[test]
    fn new_entries_must_be_safe_to_list_and_open() {
        let created = |id, title| {
            valid_document_response(&Response::Created {
                item: Item::new(id, title, ItemKind::Document),
            })
        };
        assert!(created("123", "Draft"));
        assert!(!created("", "Draft"));
        assert!(!created("123", "Draft\nTitle"));
    }

    #[test]
    fn listings_are_bounded_and_unambiguous() {
        let item = Item::new("guide", "Guide", ItemKind::Document);
        let valid = |items| {
            valid_document_response(&Response::List {
                items,
                has_more: false,
            })
        };
        assert!(valid(vec![item.clone()]));
        assert!(!valid(vec![item.clone(), item]));
        let rows = (0..257)
            .map(|id| Item::new(id.to_string(), "Document", ItemKind::Document))
            .collect();
        assert!(!valid(rows));
        assert!(!valid_document_response(&Response::Saved {
            revision: String::new()
        }));
    }
}
