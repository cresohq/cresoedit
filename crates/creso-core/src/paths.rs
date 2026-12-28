//! Platform paths for CresoEdit support data (config sibling, logs, crash reports).

mod relocate;

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};
use tracing::warn;

pub use relocate::{
    LegacyMove, Relocation, legacy_moves_in, relocate, relocate_legacy_files, repair_worktree_link,
    repair_worktree_links_below,
};

/// The user's global agent instructions in [`app_support_dir`]. In a folder of their own: on macOS
/// the Pilot worktrees are below the support directory, and agents that also read the `AGENTS.md`
/// of parent folders would otherwise get the text twice.
const GLOBAL_INSTRUCTIONS: [&str; 2] = ["instructions", "AGENTS.md"];
/// Directory name under the platform config/data root.
const APP_DIR_NAME: &str = "cresoedit";
/// Subdirectory for rotating application logs and crash reports.
const LOGS_DIR_NAME: &str = "logs";
/// Active crash report written by the panic hook (consumed on next launch).
const CRASH_PENDING_NAME: &str = "crash-pending.log";
/// Preserved copy of the last consumed crash report (for bug reports).
const CRASH_LAST_NAME: &str = "last-crash.log";
/// Multi-window session in [`app_state_dir`].
const SESSION_FILE_NAME: &str = "session.toml";
/// Pilot store (per-project run state and worktrees) in [`app_state_dir`].
const PILOT_DIR_NAME: &str = "pilot";
/// Paired Remote Companion devices in [`app_state_dir`].
const REMOTE_DEVICES_FILE_NAME: &str = "remote-devices.json";
/// Installed add-ons in [`app_data_dir`].
const ADDONS_DIR_NAME: &str = "addons";

/// The isolated profile of a Windows debug build (`CRESO_DEBUG_PROFILE`, absolute paths only).
#[cfg(all(windows, debug_assertions))]
fn debug_profile() -> Option<PathBuf> {
    std::env::var_os("CRESO_DEBUG_PROFILE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Base directory for app configuration, with an isolated Windows debug profile override.
#[must_use]
pub fn config_base() -> Option<PathBuf> {
    #[cfg(all(windows, debug_assertions))]
    if let Some(base) = debug_profile() {
        return Some(base);
    }
    dirs::config_dir()
}

/// Base directory for caches (extracted extension executables and the like). A Windows debug
/// profile keeps them in its own `cache` folder.
#[must_use]
pub fn cache_base() -> Option<PathBuf> {
    #[cfg(all(windows, debug_assertions))]
    if let Some(base) = debug_profile() {
        return Some(base.join("cache"));
    }
    dirs::cache_dir()
}

/// Resolves the CresoEdit application support directory
/// (`~/Library/Application Support/cresoedit` on macOS).
#[must_use]
pub fn app_support_dir() -> PathBuf {
    config_base()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DIR_NAME)
}

/// Resolves the directory for data the app writes itself and that is not configuration: local
/// file history and similar stores.
///
/// On Linux this is `$XDG_DATA_HOME/cresoedit` (`~/.local/share/cresoedit`), so
/// `~/.config/cresoedit` only holds settings. Other platforms keep [`app_support_dir`].
#[must_use]
pub fn app_data_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    if let Some(data) = dirs::data_dir() {
        return data.join(APP_DIR_NAME);
    }
    app_support_dir()
}

/// Resolves the directory for state that can be lost without losing work (logs, crash reports,
/// the window session, the Pilot store, paired Remote Companion devices).
///
/// On Linux this is `$XDG_STATE_HOME/cresoedit` (`~/.local/state/cresoedit`). Other platforms
/// keep [`app_support_dir`].
#[must_use]
pub fn app_state_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    if let Some(state) = dirs::state_dir() {
        return state.join(APP_DIR_NAME);
    }
    app_support_dir()
}

/// Resolves the directory for the lock and socket of the running instance.
///
/// `$XDG_RUNTIME_DIR/cresoedit` on Linux. Without a runtime directory (and on other platforms)
/// it is `run/` in [`app_state_dir`].
#[must_use]
pub fn runtime_dir() -> PathBuf {
    dirs::runtime_dir().map_or_else(
        || app_state_dir().join("run"),
        |runtime| runtime.join(APP_DIR_NAME),
    )
}

/// Resolves the folder for files the user asked to download (`~/Downloads`), or `downloads/` in
/// [`app_data_dir`] when the system names none.
#[must_use]
pub fn downloads_dir() -> PathBuf {
    dirs::download_dir().unwrap_or_else(|| app_data_dir().join("downloads"))
}

/// Path of the global `AGENTS.md`, whose text every agent chat gets in every project.
#[must_use]
pub fn global_instructions_path() -> PathBuf {
    let mut path = app_support_dir();
    path.extend(GLOBAL_INSTRUCTIONS);
    path
}

/// Name of the folder that keeps the app's data about `project`: readable, and unique through a
/// hash of the whole path.
#[must_use]
pub fn project_folder_name(project: &Path) -> String {
    let digest = Sha256::digest(project.to_string_lossy().as_bytes());
    let name: String = project
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    digest.iter().take(6).fold(name + "-", |mut out, byte| {
        // Writing into a `String` cannot fail.
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// Resolves `.` and `..` by name, without asking the disk. `..` at the root stays there.
#[must_use]
pub fn normalize(path: &Path) -> PathBuf {
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            other => resolved.push(other),
        }
    }
    resolved
}

/// Creates an empty file at `path` with its folders, unless there already is one.
///
/// # Errors
///
/// Returns I/O errors from creating the folders or the file.
pub fn create_file_if_missing(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    match OpenOptions::new().write(true).create_new(true).open(path) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
    }
}

/// Path of the multi-window session (`session.toml`) in [`app_state_dir`].
#[must_use]
pub fn session_path() -> PathBuf {
    app_state_dir().join(SESSION_FILE_NAME)
}

/// Folder of the Pilot store (one subfolder per project) in [`app_state_dir`].
#[must_use]
pub fn pilot_dir() -> PathBuf {
    app_state_dir().join(PILOT_DIR_NAME)
}

/// Path of the paired Remote Companion devices (`remote-devices.json`) in [`app_state_dir`].
#[must_use]
pub fn remote_devices_path() -> PathBuf {
    app_state_dir().join(REMOTE_DEVICES_FILE_NAME)
}

/// Folder of installed add-ons in [`app_data_dir`].
#[must_use]
pub fn addons_dir() -> PathBuf {
    app_data_dir().join(ADDONS_DIR_NAME)
}

/// Resolves the directory used for rotating logs and crash reports.
#[must_use]
pub fn logs_dir() -> PathBuf {
    app_state_dir().join(LOGS_DIR_NAME)
}

/// Path of the last consumed crash report kept for bug reports.
#[must_use]
pub fn crash_last_path() -> PathBuf {
    logs_dir().join(CRASH_LAST_NAME)
}

/// Ensures [`logs_dir`] exists.
///
/// # Errors
///
/// Returns I/O errors from directory creation.
pub fn ensure_logs_dir() -> std::io::Result<PathBuf> {
    let dir = logs_dir();
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Writes a panic payload to the pending crash log (best-effort).
pub fn write_crash_report(payload: &str) {
    write_crash_report_in(&logs_dir(), payload);
}

/// If a pending crash report exists, moves it to [`crash_last_path`] and returns a short
/// user-facing notice. Returns `None` when no pending report is present.
pub fn take_pending_crash_notice() -> Option<String> {
    take_pending_crash_notice_in(&logs_dir())
}

/// Writes `payload` into `{logs_dir}/crash-pending.log`.
pub fn write_crash_report_in(logs_dir: &Path, payload: &str) {
    if let Err(err) = fs::create_dir_all(logs_dir) {
        let _ = writeln!(io::stderr(), "cresoedit: failed to create logs dir: {err}");
        return;
    }
    let path = logs_dir.join(CRASH_PENDING_NAME);
    let stamp = crate::clock::unix_secs();
    let body = format!("=== CresoEdit crash @ unix={stamp} ===\n{payload}\n");
    if let Err(err) = write_all_best_effort(&path, body.as_bytes()) {
        let _ = writeln!(
            io::stderr(),
            "cresoedit: failed to write crash report: {err}"
        );
    }
}

/// Consumes a pending crash report under `logs_dir`, archiving it as `last-crash.log`.
pub fn take_pending_crash_notice_in(logs_dir: &Path) -> Option<String> {
    let pending = logs_dir.join(CRASH_PENDING_NAME);
    if !pending.is_file() {
        return None;
    }
    let last = logs_dir.join(CRASH_LAST_NAME);
    if let Err(err) = fs::create_dir_all(logs_dir) {
        warn!(?err, "Could not create logs directory for crash archive");
    }
    if last.exists()
        && let Err(err) = fs::remove_file(&last)
    {
        warn!(?err, path = %last.display(), "Could not replace last-crash.log");
    }
    match fs::rename(&pending, &last) {
        Ok(()) => Some(format!(
            "CresoEdit recovered from a previous crash. Details: {}",
            last.display()
        )),
        Err(err) => {
            warn!(?err, "Could not archive pending crash report");
            let _ = fs::remove_file(&pending);
            Some(String::from(
                "CresoEdit recovered from a previous crash. Check the logs folder for details.",
            ))
        }
    }
}

fn write_all_best_effort(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod naming_tests;

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{
        CRASH_LAST_NAME, CRASH_PENDING_NAME, take_pending_crash_notice_in, write_crash_report_in,
    };

    /// The XDG split: settings, data, and state live in three different base directories.
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_keeps_data_and_state_out_of_the_config_directory() {
        use super::{APP_DIR_NAME, app_data_dir, app_state_dir, app_support_dir, logs_dir};

        let in_base = |base: Option<std::path::PathBuf>| base.map(|base| base.join(APP_DIR_NAME));
        assert_eq!(Some(app_support_dir()), in_base(dirs::config_dir()));
        assert_eq!(Some(app_data_dir()), in_base(dirs::data_dir()));
        assert_eq!(Some(app_state_dir()), in_base(dirs::state_dir()));
        assert_eq!(logs_dir(), app_state_dir().join("logs"));
        assert!(super::session_path().starts_with(app_state_dir()));
        assert!(super::pilot_dir().starts_with(app_state_dir()));
        assert!(super::remote_devices_path().starts_with(app_state_dir()));
        assert!(super::addons_dir().starts_with(app_data_dir()));
        assert_ne!(app_data_dir(), app_support_dir());
        assert_ne!(app_state_dir(), app_support_dir());
    }

    #[cfg(all(windows, debug_assertions))]
    #[test]
    fn debug_profile_is_shared_by_config_and_session() {
        let base = std::env::var_os("CRESO_DEBUG_PROFILE")
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(dirs::config_dir);
        assert_eq!(super::config_base(), base);
        assert!(super::session_path().starts_with(super::app_support_dir()));
        let cache = super::debug_profile().map_or_else(dirs::cache_dir, |p| Some(p.join("cache")));
        assert_eq!(super::cache_base(), cache);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn other_platforms_keep_everything_in_the_support_directory() {
        use super::{app_data_dir, app_state_dir, app_support_dir, logs_dir};

        assert_eq!(app_data_dir(), app_support_dir());
        assert_eq!(app_state_dir(), app_support_dir());
        assert_eq!(logs_dir(), app_support_dir().join("logs"));
    }

    fn unique_temp_logs() -> std::path::PathBuf {
        let nonce = crate::clock::unix_nanos();
        std::env::temp_dir().join(format!("creso-core-paths-{nonce}"))
    }

    #[test]
    fn create_file_if_missing_keeps_an_existing_file() -> Result<(), Box<dyn std::error::Error>> {
        let base = tempfile::tempdir()?;
        let path = base.path().join("instructions").join("AGENTS.md");
        super::create_file_if_missing(&path)?;
        assert_eq!(fs::read_to_string(&path)?, "");
        fs::write(&path, "Answer in German.")?;
        super::create_file_if_missing(&path)?;
        assert_eq!(fs::read_to_string(&path)?, "Answer in German.");
        Ok(())
    }

    #[test]
    fn write_and_take_crash_report_roundtrip() -> Result<(), Box<dyn std::error::Error>> {
        let base = unique_temp_logs();
        fs::create_dir_all(&base)?;

        write_crash_report_in(&base, "unit-test panic");
        let pending = base.join(CRASH_PENDING_NAME);
        assert!(pending.is_file());
        let pending_body = fs::read_to_string(&pending)?;
        assert!(pending_body.contains("unit-test panic"));

        let notice = take_pending_crash_notice_in(&base)
            .ok_or("expected crash notice after writing pending report")?;
        assert!(notice.contains("recovered from a previous crash"));
        assert!(!pending.exists());
        let last = base.join(CRASH_LAST_NAME);
        assert!(last.is_file());
        assert!(fs::read_to_string(&last)?.contains("unit-test panic"));

        assert!(take_pending_crash_notice_in(&base).is_none());

        fs::remove_dir_all(base)?;
        Ok(())
    }
}
