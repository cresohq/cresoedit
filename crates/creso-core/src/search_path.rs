//! `PATH` for child processes, enriched with the usual install folders.
//!
//! A GUI app started from Finder, the Dock, or a desktop launcher gets a bare `PATH`
//! (`/usr/bin:/bin:/usr/sbin:/sbin` on macOS). Every child process inherits it: Git hooks,
//! Git LFS, `gpg`, credential helpers, `gh`, formatters, and agent CLIs then fail with
//! "command not found" although they work in a terminal.
//!
//! [`enriched_path`] keeps the entries of the process `PATH` first, in their order, and appends
//! the common install folders that exist and are not already listed. A tool the user put first
//! in `PATH` (nix profile, asdf/mise shims, a custom build) therefore still wins. Binaries are
//! resolved in the same order, so a CLI the user's `PATH` selects wins over an older copy in an
//! install folder.
//!
//! The result is cached for a short time; call [`invalidate`] after installing a tool.

use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Instant;

mod cache;

/// The search path shared by every caller in the process.
static CACHE: cache::Cache = cache::Cache::new();

/// Install folders below the home directory, appended in this order.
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

/// Install folders below the home directory, appended in this order.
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

/// System-wide install folders, appended in this order after [`HOME_BIN_DIRS`].
///
/// None on Windows: installers extend `PATH`, and the Unix folders would name folders on the
/// current drive (`C:\usr\bin`) that any local user may create and fill with programs.
#[cfg(windows)]
pub const SYSTEM_BIN_DIRS: [&str; 0] = [];

/// System-wide install folders, appended in this order after [`HOME_BIN_DIRS`].
#[cfg(not(windows))]
pub const SYSTEM_BIN_DIRS: [&str; 13] = [
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/usr/local/bin",
    "/usr/local/sbin",
    "/home/linuxbrew/.linuxbrew/bin",
    "/nix/var/nix/profiles/default/bin",
    "/run/current-system/sw/bin",
    "/usr/local/go/bin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
    "/snap/bin",
];

/// Folders of the process `PATH` followed by the existing install folders it is missing.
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
        let joined =
            env::join_paths(&dirs).unwrap_or_else(|_| key.process_path.clone().unwrap_or_default());
        cache::Enriched {
            dirs: dirs.into(),
            joined,
        }
    })
}

/// Sets `command`'s `PATH` to [`enriched_path`].
pub fn apply(command: &mut Command) {
    command.env("PATH", enriched_path());
}

/// Pure core of [`enriched_dirs`].
///
/// Keeps the absolute entries of `existing` in order (dropping empty, relative, and duplicate
/// entries, which would resolve against the child's working directory), then appends every
/// install folder for which `exists` returns `true` and that is not listed yet.
pub fn enriched_dirs_from(
    existing: Option<&OsStr>,
    home: Option<&Path>,
    exists: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let mut dirs_list: Vec<PathBuf> = Vec::new();
    let mut push_unique = |dir: PathBuf| {
        if !dirs_list.contains(&dir) {
            dirs_list.push(dir);
        }
    };
    if let Some(existing) = existing {
        env::split_paths(existing)
            .filter(|dir| dir.is_absolute())
            .for_each(&mut push_unique);
    }
    let home_dirs = home
        .into_iter()
        .flat_map(|home| HOME_BIN_DIRS.map(|rel| home.join(rel)));
    home_dirs
        .chain(SYSTEM_BIN_DIRS.map(PathBuf::from))
        .filter(|dir| exists(dir))
        .for_each(&mut push_unique);
    dirs_list
}

#[cfg(test)]
mod tests;
