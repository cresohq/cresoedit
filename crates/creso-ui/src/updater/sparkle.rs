//! Sparkle backend of the updater (macOS): probes and installs through the `sparkle` helper of
//! the app bundle.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::UpdateError;

#[derive(Debug, Clone, Copy)]
pub(super) enum SparkleMode {
    Probe,
    InstallAndRelaunch,
}

#[expect(
    clippy::disallowed_methods,
    reason = "only called from background executor tasks or worker threads"
)]
pub(super) fn run_sparkle(mode: SparkleMode) -> Result<bool, UpdateError> {
    let (sparkle, bundle) = sparkle_paths()?;
    let output = sparkle_command(&sparkle, &bundle, mode).output()?;
    match (mode, output.status.code()) {
        (SparkleMode::Probe, Some(4)) => Ok(false),
        (SparkleMode::Probe | SparkleMode::InstallAndRelaunch, Some(0)) => Ok(true),
        _ => Err(UpdateError::Sparkle {
            status: output.status,
            detail: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        }),
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "only called from background executor tasks or worker threads"
)]
pub(super) fn sparkle_paths() -> Result<(PathBuf, PathBuf), UpdateError> {
    let executable = std::env::current_exe()?;
    let bundle = executable
        .ancestors()
        .nth(3)
        .filter(|path| path.extension().is_some_and(|ext| ext == "app"))
        .ok_or(UpdateError::Unbundled)?;
    let sparkle = bundle.join("Contents/Helpers/sparkle.app/Contents/MacOS/sparkle");
    if !sparkle.is_file() {
        return Err(UpdateError::Unbundled);
    }
    Ok((sparkle, bundle.to_path_buf()))
}

fn sparkle_command(sparkle: &Path, bundle: &Path, mode: SparkleMode) -> Command {
    let mut command = Command::new(sparkle);
    creso_core::child_env::sanitize(&mut command);
    command.args([
        "--user-agent-name",
        "CresoEdit",
        "--allow-major-upgrades",
        // Skip Sparkle's first-run permission prompt so automatic probes can proceed.
        "--grant-automatic-checks",
    ]);
    match mode {
        SparkleMode::Probe => {
            // Probing already checks immediately and Sparkle rejects combining the flags.
            command.arg("--probe");
        }
        SparkleMode::InstallAndRelaunch => {
            // No --defer-install: Sparkle terminates the app, installs, and relaunches.
            // --interactive only allows an authorization prompt when replacing a protected
            // install location — not Sparkle's update UI.
            command.args(["--check-immediately", "--interactive"]);
        }
    }
    command.arg(bundle);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparkle_probe_passes_only_probe_compatible_options() {
        let command = sparkle_command(
            Path::new("sparkle"),
            Path::new("CresoEdit.app"),
            SparkleMode::Probe,
        );
        assert!(command.get_args().eq([
            "--user-agent-name",
            "CresoEdit",
            "--allow-major-upgrades",
            "--grant-automatic-checks",
            "--probe",
            "CresoEdit.app",
        ]));
    }

    #[test]
    fn sparkle_install_checks_immediately_and_allows_authorization() {
        let command = sparkle_command(
            Path::new("sparkle"),
            Path::new("CresoEdit.app"),
            SparkleMode::InstallAndRelaunch,
        );
        assert!(command.get_args().eq([
            "--user-agent-name",
            "CresoEdit",
            "--allow-major-upgrades",
            "--grant-automatic-checks",
            "--check-immediately",
            "--interactive",
            "CresoEdit.app",
        ]));
    }
}
