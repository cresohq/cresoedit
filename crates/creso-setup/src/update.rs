//! Update mode (`--update`): CresoEdit started the verified setup program and quit. Setup waits
//! until the old program is no longer in use, upgrades the existing install (restoring the
//! previous version if a step fails), starts CresoEdit again, and leaves the outcome in a file
//! the app reads on its next start (`creso_update::take_setup_result`).

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::{APP_EXE, InstallOptions, Manifest, Payload, Registry, SetupError, Shell, install};

/// What an update did, as the app reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateOutcome {
    /// The version this setup program installs.
    pub version: String,
    /// Whether it is installed now.
    pub ok: bool,
    /// Why not, and which version stays. Empty on success.
    pub message: String,
    /// Whether CresoEdit was started again.
    pub restarted: bool,
}

/// Upgrades the install in `options` to this setup program's version.
///
/// `wait` is called while the old version is still running (or another setup holds the lock);
/// it pauses and returns `false` once setup should give up. Only an existing install is
/// upgraded, never downgraded. Nothing is started: [`finish_update`] reports and restarts.
pub fn update(
    payload: &mut Payload,
    options: &InstallOptions,
    registry: &mut dyn Registry,
    shell: &dyn Shell,
    wait: &mut dyn FnMut() -> bool,
) -> UpdateOutcome {
    let install_dir = &options.locations.install_dir;
    let result = match Manifest::read(install_dir) {
        Ok(Some(_)) => {
            let options = InstallOptions {
                allow_downgrade: false,
                ..options.clone()
            };
            loop {
                match install(payload, &options, registry, shell) {
                    // Nothing has changed yet: try again once CresoEdit has exited.
                    Err(SetupError::InUse(_) | SetupError::Busy(_)) if wait() => {}
                    other => break other.map(drop),
                }
            }
        }
        Ok(None) => Err(SetupError::NotInstalled(install_dir.clone())),
        Err(err) => Err(err),
    };
    match result {
        Ok(()) => UpdateOutcome {
            version: options.version.clone(),
            ok: true,
            message: String::new(),
            restarted: false,
        },
        Err(err) => failure(&options.version, &err),
    }
}

/// The outcome of an update that failed with `err` before or while installing `version`.
#[must_use]
pub fn failure(version: &str, err: &SetupError) -> UpdateOutcome {
    UpdateOutcome {
        version: version.to_owned(),
        ok: false,
        message: describe(err),
        restarted: false,
    }
}

/// Reports `outcome`, then (with `restart`) starts the program in `install_dir`.
///
/// The program is the new version, or the previous one when the update did not happen. The
/// report comes first, so the started app finds it; a start that fails is reported again.
pub fn finish_update(
    mut outcome: UpdateOutcome,
    install_dir: &Path,
    shell: &dyn Shell,
    restart: bool,
    report: &mut dyn FnMut(&UpdateOutcome),
) -> UpdateOutcome {
    let program = install_dir.join(APP_EXE);
    outcome.restarted = restart && program.is_file();
    report(&outcome);
    if outcome.restarted
        && let Err(err) = shell.start(&program)
    {
        tracing::warn!("could not start {}: {err}", program.display());
        outcome.restarted = false;
        report(&outcome);
    }
    outcome
}

/// The failure as the app shows it: what went wrong and what is installed now.
fn describe(err: &SetupError) -> String {
    match err {
        SetupError::RolledBack(cause) => {
            format!("{cause} The previous version was restored.")
        }
        SetupError::RollbackIncomplete { .. } => err.to_string(),
        SetupError::InUse(_) => format!(
            "{err} Programs that run CresoEdit's MCP server or SSH helper keep it in use too. \
             The previous version was kept."
        ),
        SetupError::Busy(_) => format!("{err} The previous version was kept."),
        other => format!("{other} Nothing was changed."),
    }
}

/// Writes `outcome` to `path` for the app.
///
/// # Errors
///
/// [`SetupError::Io`] when the file cannot be written.
pub fn write_outcome(path: &Path, outcome: &UpdateOutcome) -> Result<(), SetupError> {
    let text = serde_json::to_vec(outcome)
        .map_err(|err| SetupError::io("Could not write", path, err.into()))?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|err| SetupError::io("Could not create", dir, err))?;
    }
    fs::write(path, text).map_err(|err| SetupError::io("Could not write", path, err))
}

#[cfg(test)]
mod tests;
