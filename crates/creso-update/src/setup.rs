//! Hand-over to the Windows setup program: the app starts the verified setup program and quits;
//! setup waits for it to exit, installs (restoring the previous version if a step fails), starts
//! CresoEdit again, and leaves its result in a file the app reads on the next start.

use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use serde::Deserialize;

/// Name of the result file in the state folder.
pub const SETUP_RESULT_FILE: &str = "update-result.json";

/// Upper bound for the result file.
const MAX_RESULT_BYTES: u64 = 16 * 1024;

/// What the setup program reports about an update. Written by `creso-setup` (`update.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SetupResult {
    /// The version the setup program installs.
    pub version: String,
    /// Whether that version is now installed.
    pub ok: bool,
    /// Why it is not: the error, and whether the previous version was restored.
    #[serde(default)]
    pub message: String,
}

/// Starts the verified setup program at `setup` to install the update once this process has
/// exited. It runs without a window, restarts CresoEdit afterwards, and writes `result`.
///
/// # Errors
///
/// When the program cannot be started.
pub fn start_setup(setup: &Path, result: &Path) -> io::Result<()> {
    let mut command = Command::new(setup);
    command
        .args(["install", "--update", "--restart", "--result"])
        .arg(result)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(sandbox) = crate::rehearsal::current().sandbox {
        command.arg("--sandbox").arg(sandbox);
    }
    if let Some(dir) = setup.parent() {
        command.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        /// `CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP`: no console, and no Ctrl+C from ours.
        const FLAGS: u32 = 0x0800_0000 | 0x0000_0200;
        command.creation_flags(FLAGS);
    }
    command.spawn().map(drop)
}

/// Reads and removes the result the setup program left at `path`. `None` when there is none or
/// it cannot be read (a damaged file is removed too, so it is reported at most once).
#[must_use]
pub fn take_setup_result(path: &Path) -> Option<SetupResult> {
    let too_large = fs::metadata(path).ok()?.len() > MAX_RESULT_BYTES;
    let bytes = if too_large { None } else { fs::read(path).ok() };
    let _ = fs::remove_file(path);
    serde_json::from_slice(&bytes?).ok()
}

/// Removes setup programs and partial downloads that earlier updates left in `dir`. Only names
/// a Windows update downloads are touched; a file still in use stays for the next time.
pub fn clean_staged(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let staged = name.starts_with("cresoedit-")
            && (name.ends_with("-setup.exe") || name.ends_with("-setup.exe.part"));
        if staged && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests;
