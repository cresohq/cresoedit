use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use thiserror::Error;

use crate::native_binary::NativeBinary;
use crate::protocol::{Action, Request, Response, VERSION};

const MANIFEST: &str = "extension.toml";
const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(25);
static SAVE_LOCK: Mutex<()> = Mutex::new(());

/// An error during discovery or an extension operation.
#[derive(Debug, Error)]
pub enum ExtensionError {
    #[error("Could not locate the user configuration directory")]
    NoConfigDirectory,
    #[error("{0}")]
    Manifest(String),
    #[error("{0}")]
    Provider(String),
    #[error("{0}")]
    Credentials(String),
    #[error("The extension did not respond in time")]
    Timeout,
    #[error("The extension exited with {0}")]
    Exit(std::process::ExitStatus),
    #[error("The extension response exceeds 16 MiB")]
    ResponseTooLarge,
    #[error("The extension returned invalid JSON")]
    Protocol(#[from] serde_json::Error),
    /// The host could not encode its own request, e.g. for a path that is not valid UTF-8.
    #[error("Could not send the request to the extension: {0}")]
    Request(serde_json::Error),
    #[error("The extension returned invalid data")]
    InvalidResponse,
    /// The extension does not support the session API or capabilities this editor needs.
    #[error("{0}")]
    Incompatible(String),
    /// Too many requests are waiting for this extension.
    #[error("The extension is busy. Try again in a moment")]
    Busy,
    /// The request was cancelled before it finished.
    #[error("The request was cancelled")]
    Cancelled,
    /// The session ended. It starts again only after the extension is re-enabled or updated.
    #[error("The extension stopped. Disable and enable it to start it again")]
    Stopped,
    #[error("The file changed on disk after it was opened. Use Save As… to keep your changes")]
    Conflict,
    #[error("{0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    id: String,
    name: String,
    api_version: u32,
    executable: PathBuf,
    #[serde(default)]
    icon: ExtensionIcon,
    #[serde(default)]
    search_placeholder: Option<String>,
    #[serde(default)]
    credential_help: Option<String>,
}

/// Built-in icon used to identify an extension in the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionIcon {
    Notebook,
    /// Also used for icon names this version does not know yet.
    #[default]
    #[serde(other)]
    Puzzle,
}

/// A validated extension installed in the user's extensions folder.
#[derive(Debug, Clone)]
pub struct Extension {
    pub id: String,
    pub name: String,
    pub icon: ExtensionIcon,
    pub search_placeholder: Option<String>,
    pub credential_help: Option<String>,
    program: Program,
    /// Settings of a `kind = "extension"` package that declares any.
    settings: Option<crate::addons::settings::LiveSettings>,
}

/// Where an extension's executable lives.
#[derive(Debug, Clone)]
enum Program {
    /// Inside a package in the user's extensions folder.
    Installed(PathBuf),
    /// Multi-purpose package, dispatched through the versioned extension API.
    /// The `u32` is the manifest's `api_version`.
    Contributions(Arc<NativeBinary>, u32),
}

impl Extension {
    /// The document sidebar of a `kind = "extension"` package.
    pub(crate) fn sidebar(
        manifest: &crate::addons::AddonManifest,
        placeholder: String,
        binary: Arc<NativeBinary>,
        settings: Option<crate::addons::settings::LiveSettings>,
    ) -> Self {
        Self {
            id: manifest.id.clone(),
            name: manifest.name.clone(),
            icon: manifest.document_icon.unwrap_or_default(),
            search_placeholder: Some(placeholder),
            credential_help: manifest.credential_help.clone(),
            program: Program::Contributions(binary, manifest.api_version),
            settings,
        }
    }
}

/// Discovered packages and validation errors from individual folders.
#[derive(Debug, Default)]
pub struct Catalog {
    pub extensions: Vec<Extension>,
    pub errors: Vec<String>,
}

/// Manages discovery, credentials, and subprocess calls for native extensions.
#[derive(Debug, Clone)]
pub struct ExtensionStore {
    root: PathBuf,
    credentials: PathBuf,
}

impl ExtensionStore {
    /// Uses CresoEdit's application directory under the user's platform config directory.
    ///
    /// # Errors
    /// Returns an error when the user's configuration directory cannot be located.
    pub fn for_user() -> Result<Self, ExtensionError> {
        let config = creso_core::paths::config_base()
            .ok_or(ExtensionError::NoConfigDirectory)?
            .join("cresoedit");
        Ok(Self::new(&config))
    }

    fn new(config: &Path) -> Self {
        Self {
            root: config.join("extensions"),
            credentials: config.join("extension-credentials"),
        }
    }

    /// Creates the extensions folder if needed and returns its path.
    ///
    /// # Errors
    /// Returns an error if the folder cannot be created.
    pub fn ensure_folder(&self) -> Result<&Path, ExtensionError> {
        fs::create_dir_all(&self.root)?;
        Ok(&self.root)
    }

    /// Discovers direct child packages. Invalid packages do not hide valid ones.
    ///
    /// # Errors
    /// Returns an error if the extensions folder cannot be read.
    pub fn discover(&self) -> Result<Catalog, ExtensionError> {
        let mut catalog = Catalog::default();
        for entry in fs::read_dir(self.ensure_folder()?)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() || entry.file_name().to_string_lossy().starts_with('.')
            {
                continue;
            }
            match load_extension(&entry.path()) {
                Ok(extension) => catalog.extensions.push(extension),
                Err(error) => catalog
                    .errors
                    .push(format!("{} · {error}", entry.file_name().to_string_lossy())),
            }
        }
        catalog
            .extensions
            .sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        catalog.errors.sort();
        Ok(catalog)
    }

    /// Runs one operation and reads its response. Call off the UI thread.
    ///
    /// # Errors
    /// Returns an error on process, protocol, provider, or credential failures.
    pub fn call(&self, extension: &Extension, action: Action) -> Result<Response, ExtensionError> {
        let secret = if extension.credential_help.is_some() {
            match fs::read_to_string(self.credentials.join(&extension.id)) {
                Ok(secret) => Some(secret),
                Err(err) if err.kind() == io::ErrorKind::NotFound => {
                    return Err(ExtensionError::Credentials(
                        "Set up the extension connection".into(),
                    ));
                }
                Err(err) => return Err(err.into()),
            }
        } else {
            None
        };
        // Serialize saves across workspaces so revision checks see earlier edits.
        let _save_guard = matches!(action, Action::Save { .. })
            .then(|| SAVE_LOCK.lock().unwrap_or_else(PoisonError::into_inner));
        if let Program::Contributions(binary, api_version) = &extension.program {
            return crate::addons::NativeExtension::documents(
                binary,
                *api_version,
                action,
                secret,
                extension.settings.as_ref(),
            );
        }
        run(extension, &Request { action, secret })
    }

    /// Checks a credential against the provider, then saves it for future calls.
    ///
    /// # Errors
    /// Returns an error if the provider rejects the credential or it cannot be stored.
    pub fn connect(&self, extension: &Extension, secret: &str) -> Result<Response, ExtensionError> {
        let action = Action::List {
            parent: None,
            query: String::new(),
            page: 1,
        };
        let response = match &extension.program {
            Program::Contributions(binary, api_version) => {
                crate::addons::NativeExtension::documents(
                    binary,
                    *api_version,
                    action,
                    Some(secret.to_owned()),
                    extension.settings.as_ref(),
                )?
            }
            Program::Installed(_) => run(
                extension,
                &Request {
                    action,
                    secret: Some(secret.to_owned()),
                },
            )?,
        };
        if !matches!(response, Response::List { .. }) {
            return Err(ExtensionError::Provider("Expected a list of items".into()));
        }
        fs::create_dir_all(&self.credentials)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.credentials)?;
        file.write_all(secret.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(self.credentials.join(&extension.id))
            .map_err(|error| error.error)?;
        Ok(response)
    }
}

fn load_extension(directory: &Path) -> Result<Extension, ExtensionError> {
    let manifest_text = fs::read_to_string(directory.join(MANIFEST))?;
    let manifest: Manifest = toml::from_str(&manifest_text)
        .map_err(|error| ExtensionError::Manifest(format!("Invalid {MANIFEST}: {error}")))?;
    let valid_id = !manifest.id.is_empty()
        && manifest.id.len() <= 100
        && manifest.id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b".-_".contains(&byte)
        });
    if !valid_id || directory.file_name().and_then(|name| name.to_str()) != Some(&manifest.id) {
        return Err(ExtensionError::Manifest(
            "The extension ID must match the folder name".into(),
        ));
    }
    if manifest.name.trim().is_empty() || manifest.api_version != VERSION {
        return Err(ExtensionError::Manifest(format!(
            "A name and API version {VERSION} are required"
        )));
    }

    let executable = if cfg!(windows) && manifest.executable.extension().is_none() {
        manifest.executable.with_extension("exe")
    } else {
        manifest.executable
    };
    if executable.as_os_str().is_empty()
        || !executable
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(ExtensionError::Manifest(
            "The executable must be inside the extension folder".into(),
        ));
    }
    let directory = directory.canonicalize()?;
    let executable = directory.join(executable).canonicalize()?;
    if !executable.starts_with(directory) || !executable.is_file() {
        return Err(ExtensionError::Manifest(
            "The executable must be a file inside the extension folder".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if executable.metadata()?.permissions().mode() & 0o111 == 0 {
            return Err(ExtensionError::Manifest(
                "The file is not executable".into(),
            ));
        }
    }
    Ok(Extension {
        id: manifest.id,
        name: manifest.name,
        icon: manifest.icon,
        search_placeholder: manifest.search_placeholder,
        credential_help: manifest.credential_help,
        program: Program::Installed(executable),
        settings: None,
    })
}

fn run(extension: &Extension, request: &Request) -> Result<Response, ExtensionError> {
    let (executable, binary) = match &extension.program {
        Program::Installed(executable) => (executable.clone(), None),
        Program::Contributions(..) => return Err(ExtensionError::InvalidResponse),
    };
    let mut command = Command::new(&executable);
    if let Some(directory) = executable.parent() {
        command.current_dir(directory);
    }
    match run_json(command, binary, request, TIMEOUT)? {
        Response::Error {
            message,
            needs_credentials: true,
        } => Err(ExtensionError::Credentials(message)),
        Response::Error {
            message,
            needs_credentials: false,
        } => Err(ExtensionError::Provider(message)),
        response => Ok(response),
    }
}

/// Runs `command` with `request` on stdin and decodes its stdout. A command for a managed
/// executable is spawned through `binary`, which repairs a missing or unusable executable.
pub(crate) fn run_json<T: serde::de::DeserializeOwned>(
    command: Command,
    binary: Option<&NativeBinary>,
    request: &impl serde::Serialize,
    timeout: Duration,
) -> Result<T, ExtensionError> {
    run_bounded_json(command, binary, request, timeout, u64::MAX)
}

pub(crate) fn run_bounded_json<T: serde::de::DeserializeOwned>(
    command: Command,
    binary: Option<&NativeBinary>,
    request: &impl serde::Serialize,
    timeout: Duration,
    max_input: u64,
) -> Result<T, ExtensionError> {
    let log = binary.and_then(NativeBinary::log_id);
    let result = run_capturing(command, binary, request, timeout, max_input, log);
    if let (Some(binary), Err(error)) = (binary, &result) {
        binary.record_error(error);
    }
    result
}

/// Waits for the stderr reader, so the log is complete when the request returns.
fn join_drain(drain: Option<std::thread::JoinHandle<()>>) {
    if let Some(drain) = drain {
        let _ = drain.join();
    }
}

fn run_capturing<T: serde::de::DeserializeOwned>(
    mut command: Command,
    binary: Option<&NativeBinary>,
    request: &impl serde::Serialize,
    timeout: Duration,
    max_input: u64,
    log: Option<&str>,
) -> Result<T, ExtensionError> {
    let mut input = tempfile::tempfile()?;
    serde_json::to_writer(&mut input, request).map_err(ExtensionError::Request)?;
    if input.stream_position()? > max_input {
        return Err(ExtensionError::Provider(
            "Data exceeds the extension request limit".into(),
        ));
    }
    input.rewind()?;
    let mut output = tempfile::tempfile()?;
    command
        .stdin(input)
        .stdout(File::try_clone(&output)?)
        .stderr(if log.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
    let mut child = match binary {
        Some(binary) => binary.spawn(&mut command)?,
        None => crate::spawn::spawn_retrying_busy(&mut command)?,
    };
    // Lines go straight into the bounded log; the pipe closes when the process group ends.
    let drain = log.zip(child.stderr.take()).and_then(|(id, stderr)| {
        let id = id.to_owned();
        std::thread::Builder::new()
            .name("extension-stderr".into())
            .spawn(move || crate::logs::drain_stderr(&id, stderr))
            .ok()
    });
    let waited = crate::spawn::wait_exit(&mut child, timeout);
    let status = match waited {
        Ok(Some(status)) => status,
        result => {
            crate::spawn::kill_group(&mut child);
            let _ = child.wait();
            join_drain(drain);
            return Err(result
                .err()
                .map_or(ExtensionError::Timeout, ExtensionError::Io));
        }
    };
    join_drain(drain);
    if !status.success() {
        return Err(ExtensionError::Exit(status));
    }
    output.rewind()?;
    let mut bytes = Vec::new();
    output
        .take(MAX_RESPONSE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).is_ok_and(|size| size > MAX_RESPONSE_BYTES) {
        return Err(ExtensionError::ResponseTooLarge);
    }
    Ok(serde_json::from_slice(&bytes)?)
}

#[cfg(all(test, unix))]
mod tests;
