use std::path::Path;

use serde::{Deserialize, Serialize};

/// When to write edits to existing documents while autosave is enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutosaveTiming {
    /// Save immediately after edits.
    #[default]
    Immediate,
    /// Wait until editing has paused for one second.
    AfterDelay,
    /// Save when the editor or its window loses focus.
    FocusLoss,
}

/// Side of the main workspace where the sidebar panel is docked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarPosition {
    /// Sidebar docked on the left edge of the workspace.
    Left,
    /// Sidebar docked on the right edge of the workspace.
    #[default]
    Right,
}

impl SidebarPosition {
    /// Returns the opposite edge of the workspace (used to mirror the AI Agent Dock).
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// Vertical placement of the image / SVG preview toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageToolbarPosition {
    /// Toolbar above the preview / code pane.
    #[default]
    Top,
    /// Toolbar below the preview / code pane.
    Bottom,
}

impl ImageToolbarPosition {
    /// Human-readable label for status toasts and settings.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Bottom => "Bottom",
        }
    }
}

/// How file entries are labelled in the Git changes list and Project Search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileDisplay {
    /// Full path relative to the project / repository root (e.g. `src/app.rs`).
    #[default]
    Path,
    /// Basename only (e.g. `app.rs`).
    Name,
}

impl FileDisplay {
    /// Human-readable label for status toasts and settings.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Path => "Path",
            Self::Name => "Name",
        }
    }

    /// Formats a project-relative path according to this display mode.
    #[must_use]
    pub fn format_path(self, rel_path: &str) -> &str {
        match self {
            Self::Path => rel_path,
            Self::Name => Path::new(rel_path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(rel_path),
        }
    }
}

/// Which speech engine powers Agent dictation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeechEngine {
    /// Platform `SFSpeechRecognizer` / `WinRT` with live partial transcripts.
    #[default]
    System,
    /// Local Whisper model: record with waveform, transcribe on stop.
    Local,
}

impl SpeechEngine {
    /// Whether the platform has live dictation of its own. Linux has none.
    #[must_use]
    pub const fn system_available() -> bool {
        cfg!(any(target_os = "macos", target_os = "windows"))
    }

    /// The engine dictation can use here: Local Whisper stands in for a system engine that does
    /// not exist on this platform.
    #[must_use]
    pub const fn on_this_platform(self) -> Self {
        if Self::system_available() {
            self
        } else {
            Self::Local
        }
    }

    /// Short label for settings and the dictation control.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Local => "Local Whisper",
        }
    }
}

/// Tracing verbosity written to stdout and the rotating log file.
///
/// Environment variables `CRESO_LOG` / `RUST_LOG` override this at process start.
/// Changing the setting applies on the next launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// Only error events.
    Error,
    /// Warnings and errors.
    Warn,
    /// Informational events (default).
    #[default]
    Info,
    /// Debug detail for Creso crates.
    Debug,
    /// Most verbose tracing.
    Trace,
}

impl LogLevel {
    /// All selectable levels in settings order (quiet → verbose).
    pub const ALL: &[Self] = &[
        Self::Error,
        Self::Warn,
        Self::Info,
        Self::Debug,
        Self::Trace,
    ];

    /// `tracing` filter level token (`info`, `debug`, …).
    #[must_use]
    pub const fn as_filter_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }

    /// Short label for settings UI.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::Warn => "Warn",
            Self::Info => "Info",
            Self::Debug => "Debug",
            Self::Trace => "Trace",
        }
    }

    /// Default `EnvFilter` directives for Creso crates at this level.
    ///
    /// `EnvFilter` matches targets by prefix, so `creso` covers every
    /// workspace crate (`creso_*` libraries and the `cresoedit` binary),
    /// including crates added later. Other crates stay off, and so do the
    /// per-render `creso_render` spans, which are opt-in through
    /// `CRESO_LOG`/`RUST_LOG` (`docs/performance.md`).
    #[must_use]
    pub fn default_env_filter(self) -> String {
        format!("creso={},creso_render=off", self.as_filter_str())
    }
}

/// Whether times of day use a 12- or 24-hour clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockFormat {
    /// Follow the operating system's time format.
    #[default]
    System,
    /// `2:32 PM`.
    TwelveHour,
    /// `14:32`.
    TwentyFourHour,
}

/// Last-used layout of the Find in File panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindMode {
    FindOnly,
    #[default]
    FindAndReplace,
}

impl FindMode {
    pub const fn shows_replacement(self) -> bool {
        matches!(self, Self::FindAndReplace)
    }

    pub const fn toggle(&mut self) {
        *self = match self {
            Self::FindOnly => Self::FindAndReplace,
            Self::FindAndReplace => Self::FindOnly,
        };
    }
}

/// Visibility toggles for individual items in the bottom status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Each widget has its own independent boolean key in the existing [status_bar] TOML table"
)]
pub struct StatusBarItems {
    /// Active Git branch and change-count badge on the left side.
    pub git_branch: bool,
    /// Active Git commit identity / profile chip on the left side.
    pub git_identity: bool,
    /// Active project environment next to the Git branch (shown only when the project has
    /// environments).
    pub environment: bool,
    /// Active file path or project name on the left side.
    pub file_path: bool,
    /// Transient status messages on the left side.
    pub status_message: bool,
    /// Cursor line and column indicator (`Ln X, Col Y`).
    pub cursor_position: bool,
    /// Current UI zoom percentage (`100%`).
    pub zoom_level: bool,
    /// Document text encoding (`UTF-8`).
    pub encoding: bool,
    /// Line ending toggle (`LF` / `CRLF`).
    pub line_ending: bool,
    /// Active syntax language selector.
    pub language: bool,
    /// Autosave toggle (`Auto: On` / `Off`).
    pub autosave: bool,
    /// Soft wrap toggle (`Wrap: On` / `Off`).
    pub soft_wrap: bool,
    /// File list Path/Name label toggle (`Labels: Path` / `Name`).
    pub file_display: bool,
    /// Active color theme picker trigger.
    pub theme: bool,
    /// Settings modal icon button.
    pub settings: bool,
}

impl Default for StatusBarItems {
    fn default() -> Self {
        Self {
            git_branch: true,
            git_identity: true,
            environment: true,
            file_path: true,
            status_message: true,
            cursor_position: false,
            zoom_level: false,
            encoding: false,
            line_ending: false,
            language: false,
            autosave: false,
            soft_wrap: false,
            file_display: false,
            theme: false,
            settings: true,
        }
    }
}

/// A named Git author identity the user can bind to a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitProfile {
    /// Stable identifier used in [`super::AppConfig::git_profile_bindings`].
    pub id: String,
    /// User-facing label (e.g. `Work`, `Private`).
    pub label: String,
    /// `user.name` value written into local Git config.
    pub name: String,
    /// `user.email` value written into local Git config.
    pub email: String,
}

impl GitProfile {
    /// Builds a new profile with a fresh random id.
    pub fn new(
        label: impl Into<String>,
        name: impl Into<String>,
        email: impl Into<String>,
    ) -> Self {
        Self {
            id: uuid_v4_simple(),
            label: label.into(),
            name: name.into(),
            email: email.into(),
        }
    }
}

/// Lightweight UUID-ish id without pulling in an extra dependency (hex of random u128 bits).
fn uuid_v4_simple() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{nanos:032x}")
}

/// Which set of default keys the editor uses. User changes in Settings → Shortcuts apply on top
/// of either preset and are kept when switching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeymapPreset {
    /// CresoEdit's own keys.
    #[default]
    Default,
    /// Common Emacs keys (`C-f`, `M-f`, `C-x C-s`, `M-x`, …) on top of the defaults.
    Emacs,
}

impl KeymapPreset {
    /// Human-readable label for settings.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Emacs => "Emacs",
        }
    }

    /// Whether this is the default, which is not written to `config.toml`.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Which modifier key runs CresoEdit's shortcuts on Linux. macOS always uses Cmd and ignores
/// this setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShortcutStyle {
    /// Standard Linux shortcuts on Ctrl (`Ctrl+S`, `Ctrl+Shift+P`).
    #[default]
    Linux,
    /// The macOS layout with the Super (Windows) key in the role of Cmd (`Super+S`), so Ctrl
    /// keeps its terminal meaning.
    Macos,
}

impl ShortcutStyle {
    /// Human-readable label for settings and onboarding.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Linux => "Linux (Ctrl)",
            Self::Macos => "macOS (Super as Cmd)",
        }
    }

    /// Whether this is the default, which is not written to `config.toml`.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
