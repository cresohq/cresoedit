//! Carries events to a package's executable. A package with views, custom editors, language
//! tools or agent targets handles them in its running session. Any other package has nothing to
//! keep running, so its executable starts for every event and ends with the answer.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use creso_extension_api::extension::{EVENT_CAPABILITY, Effect, Event};
use creso_extension_api::protocol::Response;
use creso_extension_api::settings::Settings;

use super::compat;
use crate::ExtensionError;
use crate::addons::AddonManifest;
use crate::addons::settings::LiveSettings;
use crate::environment::Environment;
use crate::native_binary::NativeBinary;
use crate::session::{CallOptions, SessionKey, SessionProgram, SessionRegistry, package};

/// Longest error message shown to the user.
const MAX_ERROR: usize = 4096;
/// Time an event may take in a session. The user can cancel it when it reports progress.
const SESSION_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a session stays after its last command when nothing else uses it, so the next
/// command or the answer to a dialog finds the state again.
const LINGER: Duration = Duration::from_mins(10);

/// How one package runs its events.
#[derive(Debug)]
pub(crate) struct Runner {
    id: String,
    binary: Arc<NativeBinary>,
    /// The manifest's `api_version`: requests and replies use that version's wire shape.
    api_version: u32,
    environment: Environment,
    /// Present only when the manifest declares settings.
    settings: Option<LiveSettings>,
    /// Whether the package runs a session.
    session: bool,
    /// Capabilities its session needs.
    required: Vec<String>,
    window: OnceLock<Window>,
}

/// The window whose session handles the events.
#[derive(Debug)]
struct Window {
    id: u64,
    registry: Arc<SessionRegistry>,
}

impl Runner {
    pub(crate) fn new(
        manifest: &AddonManifest,
        binary: Arc<NativeBinary>,
        settings: Option<LiveSettings>,
    ) -> Self {
        Self {
            id: manifest.id.clone(),
            binary,
            api_version: manifest.api_version,
            environment: Environment::new(&manifest.environment),
            settings,
            session: !manifest.views.is_empty()
                || !manifest.editors.is_empty()
                || !manifest.language_tools.is_empty()
                || !manifest.execution_targets.is_empty(),
            required: package::required(manifest),
            window: OnceLock::new(),
        }
    }

    pub(super) const fn binary(&self) -> &Arc<NativeBinary> {
        &self.binary
    }

    pub(super) const fn settings(&self) -> Option<&LiveSettings> {
        self.settings.as_ref()
    }

    /// Whether events are handled in a session.
    pub(super) const fn has_session(&self) -> bool {
        self.session
    }

    /// Uses the sessions of window `id`. Only the first call counts.
    pub(super) fn attach(&self, id: u64, registry: Arc<SessionRegistry>) {
        let _ = self.window.set(Window { id, registry });
    }

    pub(super) fn program(&self) -> SessionProgram {
        SessionProgram::new(Arc::clone(&self.binary))
            .with_environment(self.environment.clone())
            .with_settings(self.settings.clone())
            .requiring(self.required.clone())
    }

    /// Runs `event` and returns its effect. An error effect becomes an error. `timeout` counts
    /// when the event is not handled in a session.
    pub(crate) fn invoke(&self, event: Event, timeout: Duration) -> Result<Effect, ExtensionError> {
        let effect = if self.session {
            self.in_session(event, timeout).inspect_err(|error| {
                if matches!(
                    error,
                    ExtensionError::Provider(_) | ExtensionError::Incompatible(_)
                ) {
                    self.binary.record_error(error);
                }
            })?
        } else {
            self.once(event, timeout)?
        };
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
        let error = if message.len() > MAX_ERROR {
            ExtensionError::InvalidResponse
        } else if needs_credentials {
            // The sidebar asks for the credential again.
            ExtensionError::Credentials(message)
        } else {
            ExtensionError::Provider(message)
        };
        self.binary.record_error(&error);
        Err(error)
    }

    fn in_session(&self, event: Event, timeout: Duration) -> Result<Effect, ExtensionError> {
        let window = self.window.get_or_init(|| Window {
            id: 0,
            registry: Arc::default(),
        });
        let key = SessionKey::package(window.id, self.id.as_str());
        // The user asked for this, so a session that crashed earlier gets another chance.
        window.registry.retry(&key);
        let session = window.registry.package_session(&key, &self.program())?;
        // Built with an SDK up to 3.8.0, whose sessions know no events.
        if !session.supports(EVENT_CAPABILITY) {
            return self.once(event, timeout);
        }
        let params = serde_json::to_value(event).map_err(ExtensionError::Request)?;
        let call = session.call(
            EVENT_CAPABILITY,
            params,
            CallOptions::within(SESSION_TIMEOUT),
        )?;
        window.registry.keep(&key, session, LINGER);
        call.wait_as()
    }

    fn once(&self, event: Event, timeout: Duration) -> Result<Effect, ExtensionError> {
        let process = Process {
            binary: &self.binary,
            environment: &self.environment,
            timeout,
        };
        let settings = self
            .settings
            .as_ref()
            .map_or_else(Settings::default, LiveSettings::resolve);
        compat::protocol(self.api_version)
            .and_then(|protocol| protocol.call(event, settings, process))
            .inspect_err(|error| {
                if matches!(error, ExtensionError::Incompatible(_)) {
                    self.binary.record_error(error);
                }
            })
    }
}

/// One process run that carries a request to the executable and reads its reply.
struct Process<'a> {
    binary: &'a NativeBinary,
    environment: &'a Environment,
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

#[cfg(all(test, unix))]
mod tests;
