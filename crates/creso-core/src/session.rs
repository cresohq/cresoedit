//! Persistent multi-window session state (`session.toml`) stored in the platform config directory.
//!
//! Captures every open editor window's project folder, open files, active tab, and screen geometry
//! so quitting CresoEdit (`⌘Q`) and relaunching restores all windows exactly as the user left them.
//!
//! Format version [`SCHEMA_VERSION`] is required. Fields written by a newer version are ignored,
//! and a value this version does not know (such as a new window mode) reads as that field's
//! default, so the rest of the session still restores. A window that cannot be read is left out
//! without dropping the others. Corrupt or unsupported files are discarded (with a backup on the
//! next successful save).

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};
use tracing::warn;

use crate::{CoreError, EditorSession, atomic_write};

/// Default filename inside the CresoEdit config directory.
const SESSION_FILE_NAME: &str = "session.toml";

/// Current `session.toml` schema. Bump only for breaking field changes after 1.0.
pub const SCHEMA_VERSION: u32 = 1;

/// Default logical window width when no saved geometry exists.
pub const DEFAULT_WINDOW_WIDTH: f32 = 1280.0;
/// Default logical window height when no saved geometry exists.
pub const DEFAULT_WINDOW_HEIGHT: f32 = 800.0;
/// Minimum allowed restored window width in logical pixels.
pub const MIN_WINDOW_WIDTH: f32 = 480.0;
/// Minimum allowed restored window height in logical pixels.
pub const MIN_WINDOW_HEIGHT: f32 = 320.0;
/// Maximum plausible restored window dimension to guard against corrupted session files.
const MAX_WINDOW_DIMENSION: f32 = 16_384.0;

/// Presentation state of a restored desktop window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowMode {
    /// Standard floating desktop window.
    #[default]
    Windowed,
    /// Zoomed/maximized window occupying the display work area.
    Maximized,
    /// Native OS fullscreen space.
    Fullscreen,
}

/// Saved window bounds and target display identity in logical pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowGeometry {
    /// Horizontal origin relative to the window's display in logical pixels.
    pub x: f32,
    /// Vertical origin relative to the window's display in logical pixels.
    pub y: f32,
    /// Window width in logical pixels.
    pub width: f32,
    /// Window height in logical pixels.
    pub height: f32,
    /// Windowed, maximized, or fullscreen presentation state. A mode this version does not know
    /// reads as [`WindowMode::Windowed`].
    #[serde(
        default,
        deserialize_with = "crate::editor_session::deserialize_lenient"
    )]
    pub mode: WindowMode,
    /// Stable platform display UUID so multi-monitor setups restore on the same screen.
    #[serde(default)]
    pub display_uuid: Option<String>,
}

impl WindowGeometry {
    /// Returns a validated copy with finite coordinates and safe dimensions, or `None` if any
    /// coordinate or dimension is non-finite.
    pub fn sanitized(&self) -> Option<Self> {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
        {
            return None;
        }
        let display_uuid = self
            .display_uuid
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(ToOwned::to_owned);
        Some(Self {
            x: self.x,
            y: self.y,
            width: self.width.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_DIMENSION),
            height: self.height.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_DIMENSION),
            mode: self.mode,
            display_uuid,
        })
    }
}

/// Persisted state for a single editor window.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSession {
    /// Canonical root folder of the project open in this window, if any.
    pub project_path: Option<PathBuf>,
    /// File paths open in tabs inside this window (in tab order).
    pub open_files: Vec<PathBuf>,
    /// Active/focused file tab path inside this window, if any.
    pub active_file: Option<PathBuf>,
    /// Window placement and presentation mode.
    pub geometry: Option<WindowGeometry>,
    /// Split panes and each open file's caret and scroll position.
    #[serde(
        deserialize_with = "crate::editor_session::deserialize_lenient",
        skip_serializing_if = "EditorSession::is_empty"
    )]
    pub editor: EditorSession,
}

impl WindowSession {
    /// Sanitizes geometry and deduplicates `open_files` while preserving their order.
    pub fn sanitize(&mut self) {
        self.geometry = self.geometry.as_ref().and_then(WindowGeometry::sanitized);
        let mut seen = HashSet::new();
        self.open_files.retain(|path| seen.insert(path.clone()));
        if self
            .active_file
            .as_ref()
            .is_some_and(|path| !seen.contains(path))
        {
            self.active_file = None;
        }
    }

    /// Whether replacing this snapshot with `next` changes what is saved. Without `with_views`,
    /// `next` carries no file positions and they are not compared, so caret moves and scrolling
    /// alone never cause a write.
    pub fn differs_from(&self, next: &Self, with_views: bool) -> bool {
        if with_views {
            return self != next;
        }
        self.project_path != next.project_path
            || self.open_files != next.open_files
            || self.active_file != next.active_file
            || self.geometry != next.geometry
            || !self.editor.same_layout(&next.editor)
    }

    /// Replaces this snapshot with `next`, keeping the current positions of the files still
    /// open unless `with_views`.
    pub fn replace_with(&mut self, mut next: Self, with_views: bool) {
        if !with_views {
            let mut files = std::mem::take(&mut self.editor.files);
            files.retain(|view| next.open_files.contains(&view.path));
            next.editor.files = files;
        }
        *self = next;
    }
}

/// Persisted multi-window application session (`session.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSession {
    /// Format version. Must equal [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Saved windows ordered back-to-front so restoring in sequence leaves the previously active
    /// window focused on top. A window that cannot be read is left out; the others still load.
    #[serde(deserialize_with = "deserialize_windows")]
    pub windows: Vec<WindowSession>,
}

impl Default for AppSession {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            windows: Vec::new(),
        }
    }
}

impl AppSession {
    /// Resolves the default platform path (`~/Library/Application Support/cresoedit/session.toml` on macOS).
    pub fn default_session_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cresoedit")
            .join(SESSION_FILE_NAME)
    }

    /// Loads the session from `path`, returning an empty session if the file does not exist yet.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if reading or parsing an existing session file fails.
    pub fn load(path: &Path) -> Result<Self, CoreError> {
        let Some(raw) = read_session(path)? else {
            return Ok(Self::default());
        };
        let mut parsed = Self::parse(&raw)?;
        parsed.sanitize();
        Ok(parsed)
    }

    /// Loads the default session file, falling back to an empty session on error.
    pub fn load_default_or_empty() -> Self {
        Self::load_or_empty(&Self::default_session_path())
    }

    fn load_or_empty(path: &Path) -> Self {
        match Self::load(path) {
            Ok(session) => session,
            Err(err) => {
                warn!(path = %path.display(), ?err, "Failed to load session.toml, starting fresh");
                Self::default()
            }
        }
    }

    fn parse(raw: &[u8]) -> Result<Self, CoreError> {
        let text = std::str::from_utf8(raw)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        let parsed: Self = toml::from_str(text)?;
        if parsed.schema_version != SCHEMA_VERSION {
            return Err(CoreError::UnsupportedSchema {
                found: parsed.schema_version,
                expected: SCHEMA_VERSION,
            });
        }
        Ok(parsed)
    }

    /// Persists the session atomically to `path` after backing up any unrecognized file.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if directory creation, serialization, backup, or writing fails.
    pub fn save_to(&self, path: &Path) -> Result<(), CoreError> {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let mut normalized = self.clone();
        normalized.schema_version = SCHEMA_VERSION;
        normalized.sanitize();
        normalized.retain_utf8_paths();
        let serialized = toml::to_string_pretty(&normalized)?;
        if let Some(raw) = read_session(path)?
            && Self::parse(&raw).is_err()
        {
            let mut backup = tempfile::Builder::new()
                .prefix("session-recovery-")
                .suffix(".toml")
                .tempfile_in(parent)?;
            backup.write_all(&raw)?;
            backup.as_file().sync_all()?;
            let (_, backup_path) = backup.keep().map_err(|err| err.error)?;
            warn!(path = %backup_path.display(), "Preserved unreadable session file");
        }
        atomic_write(path, serialized.as_bytes())?;
        Ok(())
    }

    /// Persists the session atomically to [`Self::default_session_path`].
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if saving fails.
    pub fn save_default(&self) -> Result<(), CoreError> {
        self.save_to(&Self::default_session_path())
    }

    /// Normalizes all contained window entries.
    pub fn sanitize(&mut self) {
        for window in &mut self.windows {
            window.sanitize();
        }
    }

    /// Leaves out what TOML cannot store: windows whose project folder is not valid UTF-8, and
    /// tabs, the active tab, and file positions whose path is not. One such path used to fail the
    /// whole `session.toml` write.
    fn retain_utf8_paths(&mut self) {
        let windows = self.windows.len();
        self.windows.retain(|window| {
            window
                .project_path
                .as_deref()
                .is_none_or(|path| path.to_str().is_some())
        });
        let mut tabs = 0;
        for window in &mut self.windows {
            let before = window.open_files.len();
            window.open_files.retain(|path| path.to_str().is_some());
            tabs += before - window.open_files.len();
            if window
                .active_file
                .as_deref()
                .is_some_and(|path| path.to_str().is_none())
            {
                window.active_file = None;
            }
            window.editor.retain_utf8_paths();
        }
        let windows = windows - self.windows.len();
        if windows > 0 || tabs > 0 {
            warn!(
                windows,
                tabs, "Leaving windows and tabs with a path that is not UTF-8 out of session.toml"
            );
        }
    }
}

/// Reads the saved windows one by one, leaving out each window that does not parse so a single
/// damaged or newer window never costs the others.
fn deserialize_windows<'de, D>(deserializer: D) -> Result<Vec<WindowSession>, D::Error>
where
    D: Deserializer<'de>,
{
    let windows = Vec::<toml::Value>::deserialize(deserializer)?;
    Ok(windows
        .into_iter()
        .filter_map(|value| {
            value
                .try_into()
                .map_err(|err| warn!(%err, "Leaving an unreadable window out of the session"))
                .ok()
        })
        .collect())
}

fn read_session(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => fs::read(path).map(Some),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "session path is not a regular file",
        )),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests;
