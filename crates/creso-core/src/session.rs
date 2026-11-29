//! Persistent multi-window session state (`session.toml`) stored in the platform config directory.
//!
//! Captures every open editor window's project folder, open files, active tab, and screen geometry
//! so quitting CresoEdit (`⌘Q`) and relaunching restores all windows exactly as the user left them.
//!
//! Format version [`SCHEMA_VERSION`] is required. Corrupt or unsupported files are discarded (with
//! a backup on the next successful save).

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{CoreError, atomic_write};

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
#[serde(deny_unknown_fields)]
pub struct WindowGeometry {
    /// Horizontal origin relative to the window's display in logical pixels.
    pub x: f32,
    /// Vertical origin relative to the window's display in logical pixels.
    pub y: f32,
    /// Window width in logical pixels.
    pub width: f32,
    /// Window height in logical pixels.
    pub height: f32,
    /// Windowed, maximized, or fullscreen presentation state.
    #[serde(default)]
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
#[serde(default, deny_unknown_fields)]
pub struct WindowSession {
    /// Canonical root folder of the project open in this window, if any.
    pub project_path: Option<PathBuf>,
    /// File paths open in tabs inside this window (in tab order).
    pub open_files: Vec<PathBuf>,
    /// Active/focused file tab path inside this window, if any.
    pub active_file: Option<PathBuf>,
    /// Window placement and presentation mode.
    pub geometry: Option<WindowGeometry>,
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
}

/// Persisted multi-window application session (`session.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppSession {
    /// Format version. Must equal [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Saved windows ordered back-to-front so restoring in sequence leaves the previously active
    /// window focused on top.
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
mod tests {
    use std::error::Error;
    use std::fs;
    use std::path::PathBuf;

    use tempfile::tempdir;

    use super::{
        AppSession, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, SCHEMA_VERSION, WindowGeometry,
        WindowMode, WindowSession,
    };

    #[test]
    fn missing_session_file_loads_as_empty() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let loaded = AppSession::load(&dir.path().join("session.toml"))?;
        assert_eq!(loaded.windows, Vec::new());
        Ok(())
    }

    #[test]
    fn invalid_sessions_fall_back_and_are_preserved_on_the_next_save() -> Result<(), Box<dyn Error>>
    {
        let inputs: &[&[u8]] = &[
            b"[[windows]\n",
            b"\xff\x00",
            b"schema_version = 8\nwindows = []\n",
            b"[[windows]]\nnew_layout = true\n",
            b"[[windows]]\n[windows.geometry]\nx = 0\ny = 0\nwidth = 800\nheight = 600\nmode = \"unknown\"\n",
            b"some_other_format = []\n",
            b"",
        ];
        for raw in inputs {
            let dir = tempdir()?;
            let path = dir.path().join("session.toml");
            fs::write(&path, raw)?;
            assert!(AppSession::load(&path).is_err());
            assert_eq!(AppSession::load_or_empty(&path).windows, Vec::new());
            assert_eq!(fs::read(&path)?, *raw);

            let next = AppSession {
                schema_version: SCHEMA_VERSION,
                windows: vec![WindowSession::default()],
            };
            next.save_to(&path)?;
            next.save_to(&path)?;
            assert_eq!(AppSession::load(&path)?, next);
            let backups = fs::read_dir(dir.path())?
                .filter_map(Result::ok)
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with("session-recovery-")
                })
                .collect::<Vec<_>>();
            assert_eq!(backups.len(), 1);
            assert_eq!(
                fs::read(backups.first().ok_or("missing recovery file")?.path())?,
                *raw
            );
        }
        Ok(())
    }

    #[test]
    fn invalid_geometry_and_active_path_keep_the_remaining_window_state()
    -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("session.toml");
        fs::write(
            &path,
            r#"
schema_version = 1

[[windows]]
open_files = ["/tmp/one.txt", "/tmp/one.txt", "/tmp/two.txt"]
active_file = "/tmp/not-open.txt"
[windows.geometry]
x = nan
y = 0
width = 800
height = 600

[[windows]]
open_files = ["/tmp/three.txt"]
active_file = "/tmp/three.txt"
"#,
        )?;
        let session = AppSession::load(&path)?;
        let first = session.windows.first().ok_or("missing first window")?;
        assert_eq!(
            first.open_files,
            [PathBuf::from("/tmp/one.txt"), PathBuf::from("/tmp/two.txt")]
        );
        assert!(first.active_file.is_none());
        assert!(first.geometry.is_none());
        let second = session.windows.get(1).ok_or("missing second window")?;
        assert_eq!(
            second.active_file.as_deref(),
            Some(std::path::Path::new("/tmp/three.txt"))
        );
        Ok(())
    }

    #[test]
    fn multi_window_session_round_trips_preserving_order_and_geometry() -> Result<(), Box<dyn Error>>
    {
        let dir = tempdir()?;
        let path = dir.path().join("session.toml");

        let session = AppSession {
            windows: vec![
                WindowSession {
                    project_path: Some(PathBuf::from("/tmp/project-alpha")),
                    open_files: vec![
                        PathBuf::from("/tmp/project-alpha/src/main.rs"),
                        PathBuf::from("/tmp/project-alpha/Cargo.toml"),
                        PathBuf::from("/tmp/project-alpha/src/main.rs"),
                    ],
                    active_file: Some(PathBuf::from("/tmp/project-alpha/Cargo.toml")),
                    geometry: Some(WindowGeometry {
                        x: 80.0,
                        y: 60.0,
                        width: 1400.0,
                        height: 900.0,
                        mode: WindowMode::Windowed,
                        display_uuid: Some(String::from("display-1")),
                    }),
                },
                WindowSession {
                    project_path: Some(PathBuf::from("/tmp/project-beta")),
                    open_files: vec![PathBuf::from("/tmp/project-beta/index.ts")],
                    active_file: Some(PathBuf::from("/tmp/project-beta/index.ts")),
                    geometry: Some(WindowGeometry {
                        x: 120.0,
                        y: 90.0,
                        width: 1280.0,
                        height: 800.0,
                        mode: WindowMode::Fullscreen,
                        display_uuid: Some(String::from("display-2")),
                    }),
                },
                WindowSession {
                    project_path: None,
                    open_files: vec![PathBuf::from("/tmp/scratch.md")],
                    active_file: Some(PathBuf::from("/tmp/scratch.md")),
                    geometry: None,
                },
            ],
            ..AppSession::default()
        };

        session.save_to(&path)?;
        let reloaded = AppSession::load(&path)?;
        assert_eq!(reloaded.windows.len(), 3);

        let first = reloaded.windows.first().ok_or("missing first window")?;
        assert_eq!(
            first.project_path.as_deref(),
            Some(PathBuf::from("/tmp/project-alpha").as_path())
        );
        assert_eq!(
            first.open_files,
            vec![
                PathBuf::from("/tmp/project-alpha/src/main.rs"),
                PathBuf::from("/tmp/project-alpha/Cargo.toml"),
            ]
        );
        assert_eq!(
            first.active_file.as_deref(),
            Some(PathBuf::from("/tmp/project-alpha/Cargo.toml").as_path())
        );

        let second = reloaded.windows.get(1).ok_or("missing second window")?;
        assert_eq!(
            second.project_path.as_deref(),
            Some(PathBuf::from("/tmp/project-beta").as_path())
        );
        assert_eq!(
            second.geometry.as_ref().map(|g| g.mode),
            Some(WindowMode::Fullscreen)
        );
        assert_eq!(
            second
                .geometry
                .as_ref()
                .and_then(|g| g.display_uuid.as_deref()),
            Some("display-2")
        );

        let third = reloaded.windows.get(2).ok_or("missing third window")?;
        assert!(third.project_path.is_none());
        assert_eq!(third.open_files, vec![PathBuf::from("/tmp/scratch.md")]);
        Ok(())
    }

    #[test]
    fn geometry_sanitization_rejects_non_finite_and_clamps_minimums() {
        let invalid = WindowGeometry {
            x: f32::NAN,
            y: 10.0,
            width: 1200.0,
            height: 800.0,
            mode: WindowMode::Windowed,
            display_uuid: None,
        };
        assert!(invalid.sanitized().is_none());

        let tiny = WindowGeometry {
            x: 20.0,
            y: 40.0,
            width: 50.0,
            height: 20.0,
            mode: WindowMode::Maximized,
            display_uuid: Some(String::from("   ")),
        };
        let cleaned = tiny.sanitized();
        assert!(cleaned.is_some());
        if let Some(geom) = cleaned {
            assert!((geom.width - MIN_WINDOW_WIDTH).abs() < f32::EPSILON);
            assert!((geom.height - MIN_WINDOW_HEIGHT).abs() < f32::EPSILON);
            assert!(geom.display_uuid.is_none());
            assert_eq!(geom.mode, WindowMode::Maximized);
        }
    }
}
