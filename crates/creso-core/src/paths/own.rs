//! The folders with what the app writes itself: data, state, caches, and sockets.
//!
//! This is the one place that decides where a debug build keeps them. It has folders of its own,
//! `cresoedit-dev` next to `cresoedit`, so that it never touches the chats and data of the
//! installed app. A throwaway folder from the environment (`HOME`, `XDG_*`, `CRESO_DEBUG_PROFILE`)
//! wins for both kinds of builds: only the name of the folder in it differs. Settings
//! ([`super::app_support_dir`]) are the same for both.

use std::path::{Path, PathBuf};

use tracing::info;

/// Longest folder a socket may be in: the path of a socket is limited to 104 bytes on macOS.
const MAX_SOCKET_BASE_LEN: usize = 72;

/// Whose folders to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Build {
    /// The installed app.
    Release,
    /// Any build with debug assertions, tests included.
    Debug,
}

impl Build {
    const CURRENT: Self = if cfg!(debug_assertions) {
        Self::Debug
    } else {
        Self::Release
    };

    /// `name` for this kind of build.
    fn name(self, name: &str) -> String {
        match self {
            Self::Release => name.to_owned(),
            Self::Debug => format!("{name}-dev"),
        }
    }

    /// The app's folder in `base`.
    fn dir_in(self, base: &Path) -> PathBuf {
        base.join(self.name(super::APP_DIR_NAME))
    }

    /// The app's folder in `own`, the base for this kind of files, or in the config folder on
    /// platforms without one.
    fn dir(self, own: Option<PathBuf>, config: Option<PathBuf>) -> PathBuf {
        self.dir_in(&own.or(config).unwrap_or_else(|| PathBuf::from(".")))
    }

    fn runtime_dir(self, runtime: Option<&Path>, state: &Path) -> PathBuf {
        runtime.map_or_else(|| state.join("run"), |runtime| self.dir_in(runtime))
    }

    fn socket_dir(self, runtime: Option<PathBuf>, name: &str) -> PathBuf {
        let own_name = self.name(name);
        let longest = MAX_SOCKET_BASE_LEN - (own_name.len() - name.len());
        runtime
            .filter(|dir| dir.as_os_str().len() <= longest)
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join(own_name)
    }
}

/// The base for data, on platforms that keep it apart from the configuration.
fn data_base() -> Option<PathBuf> {
    cfg!(target_os = "linux").then(dirs::data_dir).flatten()
}

/// The base for state, on platforms that keep it apart from the configuration.
fn state_base() -> Option<PathBuf> {
    cfg!(target_os = "linux").then(dirs::state_dir).flatten()
}

/// Resolves the directory for data the app writes itself and that is not configuration: chats,
/// local file history, and similar stores.
///
/// On Linux this is `$XDG_DATA_HOME/cresoedit` (`~/.local/share/cresoedit`), so
/// `~/.config/cresoedit` only holds settings. On other platforms it is next to the settings in
/// [`super::app_support_dir`]. A debug build uses `cresoedit-dev` instead of `cresoedit`.
#[must_use]
pub fn app_data_dir() -> PathBuf {
    Build::CURRENT.dir(data_base(), super::config_base())
}

/// Resolves the directory for state that can be lost without losing work (logs, crash reports,
/// the window session, the Pilot store, paired Remote Companion devices).
///
/// On Linux this is `$XDG_STATE_HOME/cresoedit` (`~/.local/state/cresoedit`). On other platforms
/// it is [`app_data_dir`]. A debug build uses `cresoedit-dev` instead of `cresoedit`.
#[must_use]
pub fn app_state_dir() -> PathBuf {
    Build::CURRENT.dir(state_base(), super::config_base())
}

/// Resolves the directory for files that can be made again, such as extracted extension
/// executables: `cresoedit` in [`super::cache_base`], `cresoedit-dev` for a debug build.
#[must_use]
pub fn app_cache_dir() -> Option<PathBuf> {
    super::cache_base().map(|base| Build::CURRENT.dir_in(&base))
}

/// Resolves the directory for the lock and socket of the running instance.
///
/// `$XDG_RUNTIME_DIR/cresoedit` on Linux, `cresoedit-dev` for a debug build, so it starts next to
/// an installed CresoEdit instead of handing its launch over to it. Without a runtime directory
/// (and on other platforms) it is `run/` in [`app_state_dir`].
#[must_use]
pub fn runtime_dir() -> PathBuf {
    Build::CURRENT.runtime_dir(dirs::runtime_dir().as_deref(), &app_state_dir())
}

/// Resolves the folder `name` for sockets whose full path must stay short.
///
/// It is in `$XDG_RUNTIME_DIR` when that is short enough, and in `/tmp` otherwise. A debug build
/// adds `-dev` to the name. The caller creates the folder and checks that it is private.
#[must_use]
pub fn socket_dir(name: &str) -> PathBuf {
    Build::CURRENT.socket_dir(dirs::runtime_dir(), name)
}

/// Says in the log of a debug build where its data and state are. Call it once per start.
pub fn log_debug_folders() {
    if Build::CURRENT == Build::Debug {
        info!(
            data = %app_data_dir().display(),
            state = %app_state_dir().display(),
            "Debug build: chats and data are in folders of its own"
        );
    }
}

#[cfg(test)]
mod tests;
