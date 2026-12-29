//! Fetching a provider's current model list straight from its CLI, so model pickers never
//! depend on a hard-coded list.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tracing::warn;

use crate::custom_server::{self, CustomServerChat, supports_custom_server};
use crate::ollama::launch::model_option_value;
use crate::protocol::acp::probe_acp_models;
use crate::protocol::codex::probe_codex_models;
use crate::{
    AccountProfile, AgentError, ConfigOption, CredentialStore, ModelInfo, ProviderId,
    fetch_ollama_models, supports_ollama,
};

#[cfg(test)]
mod tests;

/// What a provider's CLI reported without a chat.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProbedModels {
    /// Models the provider offers.
    pub models: Vec<ModelInfo>,
    /// Thinking / reasoning-effort options of a new chat (see [`ConfigOption::is_thought_option`]);
    /// empty when the CLI reports none.
    pub thought_options: Vec<ConfigOption>,
}

/// Scratch folder a probe session runs in (keeps it out of project histories). The agent CLIs
/// load project configuration (hooks, instructions) from it, so only this user may write it.
#[derive(Debug)]
enum ProbeDir {
    /// The per-user folder in the cache directory, reused by every probe.
    Cached(PathBuf),
    /// A fresh private temp folder, removed when the probe ends.
    Temp(tempfile::TempDir),
}

impl ProbeDir {
    fn path(&self) -> &Path {
        match self {
            Self::Cached(path) => path,
            Self::Temp(dir) => dir.path(),
        }
    }
}

/// Picks the probe's folder: the per-user cache folder when it is private, otherwise a new
/// private temp folder.
fn probe_dir(cache_dir: Option<&Path>) -> io::Result<ProbeDir> {
    if let Some(cache_dir) = cache_dir {
        let dir = cache_dir.join("cresoedit").join("model-probe");
        match ensure_private_dir(&dir) {
            Ok(()) => return Ok(ProbeDir::Cached(dir)),
            Err(err) => warn!(dir = %dir.display(), %err, "Not using the model probe folder"),
        }
    }
    let mut builder = tempfile::Builder::new();
    builder.prefix("cresoedit-model-probe-");
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
    builder.tempdir().map(ProbeDir::Temp)
}

/// A folder builder that makes folders only this user can open (`0o700` on Unix).
pub(crate) fn private_dir_builder() -> fs::DirBuilder {
    #[cfg(unix)]
    {
        let mut builder = fs::DirBuilder::new();
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
    }
    #[cfg(not(unix))]
    {
        fs::DirBuilder::new()
    }
}

/// Creates `dir` with mode `0700` when it is missing and checks that it is a real folder (not
/// a link) that belongs to this user and that nobody else can access.
///
/// # Errors
///
/// Returns an error when the folder cannot be created or fails the check.
fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent)?;
    }
    let builder = private_dir_builder();
    match builder.create(dir) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() {
        return Err(io::Error::other("not a folder"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let user = rustix::process::geteuid().as_raw();
        if !is_private(meta.uid(), meta.mode(), user) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "folder belongs to another user or is open to others",
            ));
        }
    }
    Ok(())
}

/// Whether a folder with `owner` and `mode` is private to `user`: owned by them, and no
/// permission bits for group or others.
#[cfg(unix)]
const fn is_private(owner: u32, mode: u32, user: u32) -> bool {
    // The low six bits are the group and others permissions (`0o077`).
    owner == user && mode.trailing_zeros() >= 6
}

/// Asks the provider's CLI which models and thinking options it offers. Blocking (starts a
/// short-lived process): call it off the UI thread.
///
/// # Errors
///
/// Returns [`AgentError`] when the CLI cannot be started or does not answer.
pub fn probe_models(
    provider: ProviderId,
    binary: &Path,
    profile: Option<&AccountProfile>,
) -> Result<ProbedModels, AgentError> {
    if let Some(backend) = profile.and_then(|p| p.ollama.as_ref())
        && supports_ollama(provider)
    {
        return probe_ollama_models(provider, &backend.host);
    }
    if let Some(backend) = profile.and_then(|p| p.custom_server.as_ref())
        && supports_custom_server(provider)
    {
        let store = CredentialStore::for_user();
        let models = CustomServerChat::connect(backend, store.as_ref())?.model_infos();
        let id = |model: &str| custom_server::model_option_value(provider, model);
        return Ok(named_models(models, id));
    }
    let dir = probe_dir(dirs::cache_dir().as_deref())?;
    let cwd = dir.path();
    match provider {
        ProviderId::Codex => probe_codex_models(binary, profile, cwd),
        _ => probe_acp_models(provider, binary, profile, cwd),
    }
}

/// The models installed on the Ollama server at `host`, as `provider`'s chats name them.
fn probe_ollama_models(provider: ProviderId, host: &str) -> Result<ProbedModels, AgentError> {
    let id = |model: &str| model_option_value(provider, model);
    Ok(named_models(fetch_ollama_models(host)?, id))
}

/// The models of a server with the IDs `id_of` gives them.
fn named_models(models: Vec<ModelInfo>, id_of: impl Fn(&str) -> String) -> ProbedModels {
    let models = models
        .into_iter()
        .map(|info| ModelInfo {
            id: id_of(&info.id),
            ..info
        })
        .collect();
    ProbedModels {
        models,
        thought_options: Vec::new(),
    }
}
