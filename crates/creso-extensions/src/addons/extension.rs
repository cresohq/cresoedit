//! Dispatch for packages with multiple contributions. No process lives between actions.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use creso_extension_api::extension::{Effect, Event, MAX_LABEL, Selection};
use creso_extension_api::protocol::{Action, Response};

use super::settings::{LiveSettings, SecretStore};
use super::{AddonCommand, AddonManifest, AddonRuntime, EditorAccess};
use crate::editor_api::{CommandEffect, CommandRequest};
use crate::native_binary::NativeBinary;
use crate::{Extension, ExtensionError};

pub(crate) mod compat;

pub use compat::{OLDEST_EXTENSION_API, SUPPORTED_EXTENSION_APIS};

/// Time a command or status button may take.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
/// Time a document action may take: sidebars often talk to another program (Joplin's Web
/// Clipper) or a server, and a save that is cut off may already have been written.
const DOCUMENT_TIMEOUT: Duration = Duration::from_secs(25);

/// One shared executable and its manifest-derived activation points.
#[derive(Debug)]
pub struct NativeExtension {
    binary: Arc<NativeBinary>,
    /// The manifest's `api_version`: requests and replies use that version's wire shape.
    api_version: u32,
    commands: Vec<AddonCommand>,
    running: Mutex<()>,
    sidebar: Option<Extension>,
    views: Vec<crate::views::ViewContribution>,
    topics: Vec<creso_extension_api::ui::Topic>,
    editors: Vec<crate::editors::EditorContribution>,
    language_tools: Vec<crate::language_tools::LanguageToolContribution>,
    environment: crate::environment::Environment,
    /// Present only when the manifest declares settings.
    settings: Option<LiveSettings>,
    mcp_servers: Vec<super::mcp_servers::McpServerContribution>,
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
}

impl NativeExtension {
    pub(super) fn runtime(manifest: &AddonManifest, binary: Arc<NativeBinary>) -> AddonRuntime {
        let settings = LiveSettings::new(&manifest.id, &manifest.settings, SecretStore::for_user());
        let sidebar = manifest.document_search.as_ref().map(|placeholder| {
            Extension::sidebar(
                manifest,
                placeholder.clone(),
                Arc::clone(&binary),
                settings.clone(),
            )
        });
        AddonRuntime::Extension(Arc::new(Self {
            binary,
            api_version: manifest.api_version,
            commands: manifest.commands.clone(),
            running: Mutex::new(()),
            sidebar,
            views: manifest.views.clone(),
            topics: manifest.events.clone(),
            editors: manifest.editors.clone(),
            language_tools: manifest.language_tools.clone(),
            environment: crate::environment::Environment::new(&manifest.environment),
            settings,
            mcp_servers: manifest.mcp_servers.clone(),
        }))
    }

    /// The extension's settings in this window, when its manifest declares any.
    pub const fn settings(&self) -> Option<&LiveSettings> {
        self.settings.as_ref()
    }

    /// MCP servers the package offers to agent chats.
    pub fn mcp_servers(&self) -> &[super::mcp_servers::McpServerContribution] {
        &self.mcp_servers
    }

    /// Path of the extension's executable, extracted on first use and kept while this runtime
    /// lives. Blocking: call off the UI thread.
    ///
    /// # Errors
    /// Fails when the executable cannot be extracted.
    pub fn executable(&self) -> Result<std::path::PathBuf, ExtensionError> {
        self.binary.path()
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
        &self.binary
    }

    /// Language tools declared by the package.
    pub fn language_tools(&self) -> &[crate::language_tools::LanguageToolContribution] {
        &self.language_tools
    }

    /// The executable as a session program, for long-lived views.
    pub fn session_program(&self) -> crate::session::SessionProgram {
        crate::session::SessionProgram::new(Arc::clone(&self.binary))
            .with_environment(self.environment.clone())
            .with_settings(self.settings.clone())
    }

    /// Run one declared command on a background executor.
    ///
    /// # Errors
    /// Fails for missing context, protocol violations, timeouts and process errors.
    pub fn run(&self, request: &CommandRequest<'_>) -> Result<CommandOutcome, ExtensionError> {
        let command = self
            .commands
            .iter()
            .find(|item| item.id == request.command)
            .ok_or(ExtensionError::InvalidResponse)?;
        let access = command.access.unwrap_or_default();
        let selection = if access == EditorAccess::None {
            None
        } else {
            let (language, text) = request
                .language
                .zip(request.selection)
                .ok_or(ExtensionError::InvalidResponse)?;
            if text.len() > 32 * 1024 {
                return Err(ExtensionError::InvalidResponse);
            }
            Some(Selection {
                language: language.to_owned(),
                text: text.to_owned(),
            })
        };
        let event = Event::Command {
            id: command.id.clone(),
            selection,
            target: request.target.clone(),
            item: request.item.clone(),
            file: request.file.clone().filter(|_| command.focused_file),
        };
        // Do not queue obsolete selection snapshots or let repeated clicks flood the executor.
        let _running = self.running.try_lock().map_err(|_| {
            ExtensionError::Provider("An extension command is already running".into())
        })?;
        let settings = resolve(self.settings.as_ref());
        let result = invoke(
            &self.binary,
            &self.environment,
            self.api_version,
            (event, settings),
            COMMAND_TIMEOUT,
        )?;
        let effect = match result {
            Effect::None => CommandEffect::None,
            Effect::Message { text } if text.len() <= 4096 => CommandEffect::Message { text },
            Effect::ReplaceSelection { text }
                if access == EditorAccess::EditSelection && text.len() <= 256 * 1024 =>
            {
                CommandEffect::ReplaceSelection { text }
            }
            Effect::Status { label }
                if command.status_label.is_some()
                    && !label.trim().is_empty()
                    && label.len() <= MAX_LABEL
                    && !label.chars().any(char::is_control) =>
            {
                return Ok(CommandOutcome::Status(label));
            }
            Effect::Dialog { dialog } => return dialog_outcome(dialog),
            _ => return Err(ExtensionError::InvalidResponse),
        };
        Ok(CommandOutcome::Editor(effect))
    }

    /// Sends the user's answer to a dialog that `command` showed. The extension may answer
    /// with nothing, a message, an error or the next dialog.
    ///
    /// # Errors
    /// Fails for undeclared commands, protocol violations, timeouts and process errors.
    pub fn answer(
        &self,
        command: &str,
        answer: creso_extension_api::dialog::Answer,
    ) -> Result<CommandOutcome, ExtensionError> {
        if !self.commands.iter().any(|item| item.id == command) {
            return Err(ExtensionError::InvalidResponse);
        }
        // An answer waits for a command that is still running, so it is never lost.
        let _running = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let event = Event::Answer {
            command: command.to_owned(),
            answer,
        };
        let settings = resolve(self.settings.as_ref());
        match invoke(
            &self.binary,
            &self.environment,
            self.api_version,
            (event, settings),
            COMMAND_TIMEOUT,
        )? {
            Effect::None => Ok(CommandOutcome::Editor(CommandEffect::None)),
            Effect::Message { text } if text.len() <= 4096 => {
                Ok(CommandOutcome::Editor(CommandEffect::Message { text }))
            }
            Effect::Dialog { dialog } => dialog_outcome(dialog),
            _ => Err(ExtensionError::InvalidResponse),
        }
    }

    /// Runs one document action. `secret` is the stored credential of a package that declares
    /// `credential_help`; no other package receives one. `settings` are the package's settings.
    pub(crate) fn documents(
        binary: &NativeBinary,
        api_version: u32,
        action: Action,
        secret: Option<String>,
        settings: Option<&LiveSettings>,
    ) -> Result<Response, ExtensionError> {
        let expected: fn(&Response) -> bool = match &action {
            Action::List { .. } => |result: &Response| matches!(result, Response::List { .. }),
            Action::Open { .. } => |result: &Response| matches!(result, Response::Document { .. }),
            Action::Save { .. } => |result: &Response| matches!(result, Response::Saved { .. }),
        };
        // Document sidebars keep an empty environment.
        let environment = crate::environment::Environment::default();
        let secret = secret.map(creso_extension_api::extension::Secret::new);
        let event = Event::Documents { action, secret };
        match invoke(
            binary,
            &environment,
            api_version,
            (event, resolve(settings)),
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

fn valid_document_response(response: &Response) -> bool {
    let field = |text: &str| {
        !text.trim().is_empty() && text.len() <= 1024 && !text.chars().any(char::is_control)
    };
    match response {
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
        Response::Error { .. } => false,
    }
}

fn dialog_outcome(
    dialog: creso_extension_api::dialog::Dialog,
) -> Result<CommandOutcome, ExtensionError> {
    dialog.validate().map_err(|error| {
        ExtensionError::Provider(format!("The extension showed an invalid dialog: {error}"))
    })?;
    Ok(CommandOutcome::Dialog(dialog))
}

/// Effective setting values for a request; empty for packages without settings.
fn resolve(settings: Option<&LiveSettings>) -> creso_extension_api::settings::Settings {
    settings.map_or_else(Default::default, LiveSettings::resolve)
}

/// One process run that carries a request to the executable and reads its reply.
struct Process<'a> {
    binary: &'a NativeBinary,
    environment: &'a crate::environment::Environment,
    timeout: Duration,
}

impl compat::Transport for Process<'_> {
    fn exchange<T: serde::de::DeserializeOwned>(
        self,
        request: &impl serde::Serialize,
    ) -> Result<T, ExtensionError> {
        let mut command = self.binary.command()?;
        self.environment.apply(&mut command);
        crate::host::run_bounded_json(
            command,
            Some(self.binary),
            request,
            self.timeout,
            creso_extension_api::extension::MAX_BYTES,
        )
    }
}

fn invoke(
    binary: &NativeBinary,
    environment: &crate::environment::Environment,
    api_version: u32,
    (event, settings): (Event, creso_extension_api::settings::Settings),
    timeout: Duration,
) -> Result<Effect, ExtensionError> {
    let process = Process {
        binary,
        environment,
        timeout,
    };
    let effect = compat::protocol(api_version)
        .and_then(|protocol| protocol.call(event, settings, process))
        .inspect_err(|error| {
            if matches!(error, ExtensionError::Incompatible(_)) {
                binary.record_error(error);
            }
        })?;
    let (message, needs_credentials) = match effect {
        Effect::Error { message } => (message, false),
        Effect::Documents {
            response:
                Response::Error {
                    message,
                    needs_credentials,
                },
        } => (message, needs_credentials),
        effect => return Ok(effect),
    };
    let error = if message.len() > 4096 {
        ExtensionError::InvalidResponse
    } else if needs_credentials {
        // The sidebar asks for the credential again.
        ExtensionError::Credentials(message)
    } else {
        ExtensionError::Provider(message)
    };
    binary.record_error(&error);
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Item, ItemKind};

    #[test]
    fn listings_are_bounded_and_unambiguous() {
        let item = Item {
            id: "guide".into(),
            label: "Guide".into(),
            kind: ItemKind::Document,
        };
        let valid = |items| {
            valid_document_response(&Response::List {
                items,
                has_more: false,
            })
        };
        assert!(valid(vec![item.clone()]));
        assert!(!valid(vec![item.clone(), item]));
        let rows = (0..257)
            .map(|id| Item {
                id: id.to_string(),
                label: "Document".into(),
                kind: ItemKind::Document,
            })
            .collect();
        assert!(!valid(rows));
        assert!(!valid_document_response(&Response::Saved {
            revision: String::new()
        }));
    }
}
