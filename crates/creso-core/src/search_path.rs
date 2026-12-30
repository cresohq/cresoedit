//! `PATH` for child processes, enriched with the usual install folders.
//!
//! A GUI app started from Finder, the Dock, or a desktop launcher gets a bare `PATH`
//! (`/usr/bin:/bin:/usr/sbin:/sbin` on macOS). Every child process inherits it: Git hooks,
//! Git LFS, `gpg`, credential helpers, `gh`, formatters, and agent CLIs then fail with
//! "command not found" although they work in a terminal.
//!
//! [`enriched_path`] keeps the entries of the process `PATH` in their order and adds the common
//! install folders that exist and are not already listed, in front of the operating system's own
//! folders ([`OS_BIN_DIRS`]) as in a terminal. Otherwise macOS' old `/usr/bin/python3` would hide
//! the Homebrew one. A tool the user put first in `PATH` (nix profile, asdf/mise shims, a custom
//! build) still wins. Binaries are resolved in the same order, so a CLI the user's `PATH` selects
//! wins over an older copy in an install folder.
//!
//! On Windows, folders added to the system's or the user's `PATH` after the app started come last
//! (see `registry_path`).
//!
//! The result is cached for a short time; call [`invalidate`] after installing a tool.

use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

mod cache;
#[cfg(windows)]
mod registry_path;
#[cfg(unix)]
mod terminal;

#[cfg(windows)]
pub use registry_path::dirs as registry_dirs;
#[cfg(unix)]
pub use terminal::{terminal_dirs, terminal_shell};

/// The search path shared by every caller in the process.
static CACHE: cache::Cache = cache::Cache::new();

/// Install folders below the home directory, added in this order.
#[cfg(not(windows))]
pub const HOME_BIN_DIRS: [&str; 10] = [
    ".local/bin",
    "bin",
    ".cargo/bin",
    ".npm-global/bin",
    ".volta/bin",
    ".bun/bin",
    ".nix-profile/bin",
    ".antigravity/bin",
    ".opencode/bin",
    ".grok/bin",
];

/// Install folders below the home directory, added in this order.
///
/// The agent CLI installers add theirs only to the `PATH` of programs started later, so
/// CresoEdit finds a CLI it just installed here.
#[cfg(windows)]
pub const HOME_BIN_DIRS: [&str; 10] = [
    ".local/bin",
    "bin",
    ".cargo/bin",
    ".volta/bin",
    ".bun/bin",
    ".opencode/bin",
    ".grok/bin",
    "AppData/Local/agy/bin",
    "AppData/Local/Programs/OpenAI/Codex/bin",
    "AppData/Local/Microsoft/WinGet/Links",
];

/// System-wide install folders, added in this order after [`HOME_BIN_DIRS`].
///
/// None on Windows: installers extend `PATH`, and the Unix folders would name folders on the
/// current drive (`C:\usr\bin`) that any local user may create and fill with programs.
#[cfg(windows)]
pub const SYSTEM_BIN_DIRS: [&str; 0] = [];

/// System-wide install folders, added in this order after [`HOME_BIN_DIRS`].
#[cfg(not(windows))]
pub const SYSTEM_BIN_DIRS: [&str; 9] = [
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
    "/home/linuxbrew/.linuxbrew/bin",
    "/nix/var/nix/profiles/default/bin",
    "/run/current-system/sw/bin",
    "/usr/local/go/bin",
    "/snap/bin",
];

/// Folders of the operating system itself. Install folders go in front of them.
///
/// None on Windows, where `PATH` starts with the system's folders and the user's own come last:
/// install folders go to the end there.
#[cfg(windows)]
pub const OS_BIN_DIRS: [&str; 0] = [];

/// Folders of the operating system itself. Install folders go in front of them.
#[cfg(not(windows))]
pub const OS_BIN_DIRS: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// Folders of the process `PATH` with the existing install folders it is missing.
///
/// Blocking (checks which install folders exist unless the result is cached): call it off the
/// UI thread.
pub fn enriched_dirs() -> Arc<[PathBuf]> {
    enriched().dirs
}

/// [`enriched_dirs`] joined into a `PATH` value.
///
/// Falls back to the unchanged process `PATH` when the folders cannot be joined (a home
/// directory containing the path separator).
pub fn enriched_path() -> OsString {
    enriched().joined
}

/// Forgets the cached search path, so install folders created since then are found.
///
/// Call it after installing a tool, before looking for it.
pub fn invalidate() {
    CACHE.clear();
}

fn enriched() -> cache::Enriched {
    let key = cache::Key {
        process_path: env::var_os("PATH"),
        home: dirs::home_dir(),
    };
    CACHE.get(key, Instant::now(), |key| {
        let dirs = enriched_dirs_from(key.process_path.as_deref(), key.home.as_deref(), |dir| {
            dir.is_dir()
        });
        #[cfg(windows)]
        let dirs = with_later_dirs(dirs, registry_path::dirs());
        let joined = env::join_paths(&dirs).unwrap_or_else(|err| {
            // A folder whose name holds the separator. Said once: the path is read again often.
            static LOGGED: std::sync::Once = std::sync::Once::new();
            LOGGED.call_once(|| {
                tracing::warn!(%err, "Programs outside the inherited PATH are not found");
            });
            key.process_path.clone().unwrap_or_default()
        });
        cache::Enriched {
            dirs: dirs.into(),
            joined,
        }
    })
}

/// `dirs` followed by the folders of `later` it does not list yet: what was added to `PATH` since
/// the app started never hides a program found before.
#[cfg(any(windows, test))]
fn with_later_dirs(mut dirs: Vec<PathBuf>, later: Vec<PathBuf>) -> Vec<PathBuf> {
    for dir in later {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// Sets `command`'s `PATH` to [`enriched_path`].
pub fn apply(command: &mut Command) {
    command.env("PATH", enriched_path());
}

/// A command that starts the program `name` from [`enriched_path`], with that `PATH` set.
///
/// Prefer it to [`apply`] for programs that run often. Given only a name and a changed `PATH`,
/// the standard library has to `fork` the whole app to look the program up, which takes several
/// times as long as starting a full path. A program that is not found keeps its name, so
/// starting it reports the usual error.
#[must_use]
pub fn command(name: &str) -> Command {
    let enriched = enriched();
    #[cfg(unix)]
    let program = find_executable(name, &enriched.dirs);
    // Windows never forks, and its lookup also knows the file extensions.
    #[cfg(not(unix))]
    let program: Option<PathBuf> = None;
    let mut command = program.map_or_else(|| Command::new(name), Command::new);
    command.env("PATH", enriched.joined);
    command
}

/// The first file called `name` in `dirs` that this user may execute, as `execvp` finds it.
#[cfg(unix)]
fn find_executable(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter().map(|dir| dir.join(name)).find(|path| {
        path.is_file() && rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
    })
}

/// Pure core of [`enriched_dirs`].
///
/// Keeps the absolute entries of `existing` in order (dropping empty, relative, and duplicate
/// entries, which would resolve against the child's working directory). Every install folder for
/// which `exists` returns `true` and that is not listed yet goes in front of the first of the
/// [`OS_BIN_DIRS`], or at the end when `existing` has none.
pub fn enriched_dirs_from(
    existing: Option<&OsStr>,
    home: Option<&Path>,
    exists: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let is_os_dir = |dir: &Path| OS_BIN_DIRS.iter().any(|os_dir| dir == Path::new(os_dir));
    let listed: Vec<PathBuf> = existing.map_or_default(|existing| {
        env::split_paths(existing)
            .filter(|dir| dir.is_absolute())
            .collect()
    });
    let first_os_dir = listed
        .iter()
        .position(|dir| is_os_dir(dir))
        .unwrap_or(listed.len());
    let (before, from_os_dir) = listed.split_at(first_os_dir);
    let missing = home
        .into_iter()
        .flat_map(|home| HOME_BIN_DIRS.map(|rel| home.join(rel)))
        .chain(SYSTEM_BIN_DIRS.map(PathBuf::from))
        .filter(|dir| !listed.contains(dir) && exists(dir));
    let os_dirs = OS_BIN_DIRS.map(PathBuf::from).into_iter();

    let mut dirs_list: Vec<PathBuf> = Vec::new();
    for dir in before
        .iter()
        .cloned()
        .chain(missing)
        .chain(from_os_dir.iter().cloned())
        .chain(os_dirs.filter(|dir| exists(dir)))
    {
        if !dirs_list.contains(&dir) {
            dirs_list.push(dir);
        }
    }
    dirs_list
}

#[cfg(test)]
mod tests;
