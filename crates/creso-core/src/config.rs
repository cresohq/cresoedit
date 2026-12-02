//! Persistent user settings (`config.toml`) stored in the platform config directory.
//!
//! Format version [`SCHEMA_VERSION`] is written on every save. There is no migration chain yet;
//! an unsupported or corrupt file is backed up and replaced with defaults.
//!
//! Saves use annotated TOML ([`AppConfig::render_toml`]): a contiguous `# share` block
//! (nested prefs as inline tables) then a `# don't share` block for identities, paths,
//! and window layout.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::{
    CoreError, LanguageId, atomic_write,
    icon_pack::FolderIconStyle,
    theme::{DARK_DEFAULT, LIGHT_DEFAULT},
};

/// Default configuration filename inside the CresoEdit config directory.
const CONFIG_FILE_NAME: &str = "config.toml";

/// Current `config.toml` schema. Bump only for breaking field changes after 1.0.
pub const SCHEMA_VERSION: u32 = 1;

/// Minimum allowed configurable font size in logical pixels.
pub const MIN_FONT_SIZE: f32 = 10.0;
/// Maximum allowed configurable font size in logical pixels.
pub const MAX_FONT_SIZE: f32 = 28.0;
/// Default editor font size in logical pixels.
pub const DEFAULT_FONT_SIZE: f32 = 14.0;
/// Default autosave delay in milliseconds (`0` = instant save on edit).
pub const DEFAULT_AUTOSAVE_DELAY_MS: u64 = 0;

/// Minimum allowed sidebar width in logical pixels.
pub const MIN_SIDEBAR_WIDTH: f32 = 180.0;
/// Maximum allowed sidebar width in logical pixels.
pub const MAX_SIDEBAR_WIDTH: f32 = 560.0;
/// Default sidebar width in logical pixels.
pub const DEFAULT_SIDEBAR_WIDTH: f32 = 276.0;

/// Minimum allowed AI Agent Dock width in logical pixels.
pub const MIN_AGENT_DOCK_WIDTH: f32 = 260.0;
/// Maximum allowed AI Agent Dock width in logical pixels.
pub const MAX_AGENT_DOCK_WIDTH: f32 = 720.0;
/// Default AI Agent Dock width in logical pixels.
pub const DEFAULT_AGENT_DOCK_WIDTH: f32 = 320.0;

/// Minimum allowed per-window UI zoom scale factor.
pub const MIN_UI_SCALE: f32 = 0.7;
/// Maximum allowed per-window UI zoom scale factor.
pub const MAX_UI_SCALE: f32 = 2.0;
/// Default per-window UI zoom scale factor.
pub const DEFAULT_UI_SCALE: f32 = 1.0;
/// Increment/decrement step for per-window UI zoom adjustments.
pub const UI_SCALE_STEP: f32 = 0.1;

/// Minimum allowed integrated terminal height in logical pixels.
pub const MIN_TERMINAL_HEIGHT: f32 = 120.0;
/// Maximum allowed integrated terminal height in logical pixels.
pub const MAX_TERMINAL_HEIGHT: f32 = 600.0;
/// Default integrated terminal height in logical pixels.
pub const DEFAULT_TERMINAL_HEIGHT: f32 = 260.0;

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
    #[must_use]
    pub fn default_env_filter(self) -> String {
        let level = self.as_filter_str();
        format!(
            "creso_app={level},creso_ui={level},creso_core={level},creso_projects={level},creso_git={level},creso_terminal={level},creso_agents={level},creso_extensions={level},creso_speech={level}"
        )
    }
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

/// Persistent CresoEdit application settings (`config.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Independent preferences such as autosave, soft wrap, and update checks are top-level boolean keys in config.toml"
)]
pub struct AppConfig {
    /// Format version. Must equal [`SCHEMA_VERSION`].
    pub schema_version: u32,
    /// Active UI theme.
    pub theme_id: String,
    pub last_dark_theme: String,
    pub last_light_theme: String,
    pub editor_font_family: String,
    pub icon_pack: String,
    pub folder_icon_style: FolderIconStyle,
    /// Editor monospace font size in logical pixels.
    pub font_size: f32,
    /// Number of spaces per indentation level.
    pub tab_size: usize,
    /// Whether long lines wrap inside the editor viewport.
    pub soft_wrap: bool,
    /// Lowercase file extensions (without leading dot) that always enable soft wrap even when
    /// global `soft_wrap` is off (defaults to `["md", "txt"]`).
    pub soft_wrap_extensions: Vec<String>,
    /// Whether deleting files or folders in the Explorer asks for 2-step confirmation first.
    pub confirm_delete: bool,
    /// When `true`, the Explorer and Quick Open hide files matched by `.gitignore` / exclude rules.
    /// When `false`, ignored files stay visible in the tree.
    pub explorer_respect_gitignore: bool,
    /// User-customized keyboard shortcut overrides (`action_id -> GPUI keystroke`, e.g.
    /// `"quick_open" = "cmd-p"`). An empty value unbinds the action; omitted entries use defaults.
    pub keybindings: BTreeMap<String, String>,
    /// Whether Find in File shows the replacement field.
    pub find_mode: FindMode,
    /// Whether saved files automatically persist after edits pause.
    pub autosave: bool,
    /// Debounce delay (in milliseconds) before autosave writes to disk.
    pub autosave_delay_ms: u64,
    /// Which side of the workspace the sidebar is docked to.
    pub sidebar_position: SidebarPosition,
    /// Sidebar panel width in logical pixels.
    pub sidebar_width: f32,
    /// Whether the sidebar panel is currently visible.
    pub sidebar_visible: bool,
    /// Whether the mirrored AI Agent Dock (always opposite the sidebar) is visible.
    pub agent_dock_visible: bool,
    /// AI Agent Dock width in logical pixels.
    pub agent_dock_width: f32,
    /// Agent composer font size in logical pixels.
    pub agent_input_font_size: f32,
    /// Whether the Fullscreen AI view displays two agent sessions side-by-side.
    pub agent_fullscreen_split: bool,
    /// Per-window UI zoom scale factor (kept local via [`Self::preserve_window_layout`]).
    pub ui_scale: f32,
    /// Integrated terminal panel height in logical pixels.
    pub terminal_height: f32,
    /// Whether file icons are shown on open editor tabs.
    pub show_tab_icons: bool,
    /// Whether the `×` close button is shown on open editor tabs.
    pub show_tab_close_button: bool,
    /// Whether the `+` new-tab button is shown in the editor tab bar.
    pub show_tab_bar_new_button: bool,
    /// When `true`, browsing a file opens an ephemeral preview tab that the next browse replaces
    /// until the file is edited (or otherwise pinned). When `false`, every open becomes permanent.
    pub preview_tabs: bool,
    /// Whether the image / SVG preview toolbar sits above or below the content.
    pub image_toolbar_position: ImageToolbarPosition,
    /// Visibility toggles for items in the bottom status bar.
    pub status_bar: StatusBarItems,
    /// Dictation backend: OS recognizer or local Whisper.
    pub speech_engine: SpeechEngine,
    /// Installed Whisper model id (`tiny-q5_1`, `base-q5_1`, `small-q5_1`).
    pub speech_model: String,
    /// Installed Piper TTS voice id (`de-thorsten-medium`, `en-lessac-medium`).
    #[serde(default = "default_tts_model")]
    pub tts_model: String,
    /// Last dictation locale (`de-DE`, `en-US`); `None` uses the system language.
    pub speech_locale: Option<String>,
    /// Saved Git author profiles (name + email) selectable per repository.
    pub git_profiles: Vec<GitProfile>,
    /// Maps canonical repository roots to a [`GitProfile::id`].
    pub git_profile_bindings: BTreeMap<String, String>,
    /// Per-workspace Git sidebar layout (collapsed repos/stashes/submodules and custom repo order),
    /// keyed by canonical workspace repository root.
    #[serde(default)]
    pub git_panel_workspaces: BTreeMap<String, crate::WorkspaceGitPanelState>,
    /// Git behavior preferences (sync, pull, push, smart commit, status-bar sync).
    #[serde(default)]
    pub git: crate::GitSettings,
    /// Whether file lists (Git changes, Project Search) show full relative paths or names only.
    #[serde(alias = "git_file_display")]
    pub file_display: FileDisplay,
    /// Whether CresoEdit probes for app updates shortly after launch (macOS release builds).
    pub auto_check_updates: bool,
    /// Preferred agent provider id for AI commit messages (`claude`, `codex`, …).
    ///
    /// Empty means auto-pick: the only installed+enabled provider, else the Agents default.
    pub commit_message_agent: String,
    /// Reusable text snippets for the agent composer.
    #[serde(skip_serializing_if = "crate::prompt_skills::PromptSkills::is_empty")]
    pub prompt_skills: crate::prompt_skills::PromptSkills,
    /// Default tracing verbosity when `CRESO_LOG` / `RUST_LOG` are unset (applied at launch).
    #[serde(default)]
    pub log_level: LogLevel,
    /// Optional mobile Remote Companion server settings.
    #[serde(default)]
    pub remote: crate::RemoteAccessConfig,
    /// Whether the first-run setup wizard has been completed or skipped.
    #[serde(default)]
    pub onboarding_completed: bool,
}

/// A named Git author identity the user can bind to a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitProfile {
    /// Stable identifier used in [`AppConfig::git_profile_bindings`].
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

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            theme_id: DARK_DEFAULT.into(),
            last_dark_theme: DARK_DEFAULT.into(),
            last_light_theme: LIGHT_DEFAULT.into(),
            editor_font_family: "Geist Mono".into(),
            icon_pack: "vscode-icons-mac".into(),
            folder_icon_style: FolderIconStyle::Uniform,
            font_size: DEFAULT_FONT_SIZE,
            tab_size: 4,
            soft_wrap: false,
            soft_wrap_extensions: default_soft_wrap_extensions(),
            confirm_delete: true,
            explorer_respect_gitignore: true,
            keybindings: BTreeMap::new(),
            find_mode: FindMode::default(),
            autosave: true,
            autosave_delay_ms: DEFAULT_AUTOSAVE_DELAY_MS,
            sidebar_position: SidebarPosition::Right,
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            sidebar_visible: false,
            agent_dock_visible: false,
            agent_dock_width: DEFAULT_AGENT_DOCK_WIDTH,
            agent_input_font_size: DEFAULT_FONT_SIZE,
            agent_fullscreen_split: false,
            ui_scale: DEFAULT_UI_SCALE,
            terminal_height: DEFAULT_TERMINAL_HEIGHT,
            show_tab_icons: true,
            show_tab_close_button: false,
            show_tab_bar_new_button: false,
            preview_tabs: true,
            image_toolbar_position: ImageToolbarPosition::Top,
            status_bar: StatusBarItems::default(),
            speech_engine: SpeechEngine::default(),
            speech_model: String::from("base-q5_1"),
            tts_model: default_tts_model(),
            speech_locale: None,
            git_profiles: Vec::new(),
            git_profile_bindings: BTreeMap::new(),
            git_panel_workspaces: BTreeMap::new(),
            git: crate::GitSettings::default(),
            file_display: FileDisplay::Path,
            auto_check_updates: true,
            commit_message_agent: String::new(),
            prompt_skills: crate::prompt_skills::PromptSkills::default(),
            log_level: LogLevel::default(),
            remote: crate::RemoteAccessConfig::default(),
            onboarding_completed: false,
        }
    }
}

impl AppConfig {
    /// Returns the default platform path (`~/Library/Application Support/cresoedit/config.toml` on macOS).
    pub fn default_config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cresoedit")
            .join(CONFIG_FILE_NAME)
    }

    /// Loads configuration from `path`, returning defaults if the file does not exist yet.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if reading or parsing an existing file fails, or if
    /// [`Self::schema_version`] is not [`SCHEMA_VERSION`].
    pub fn load(path: &Path) -> Result<Self, CoreError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)?;
        let mut parsed: Self = toml::from_str(&raw)?;
        if parsed.schema_version != SCHEMA_VERSION {
            return Err(CoreError::UnsupportedSchema {
                found: parsed.schema_version,
                expected: SCHEMA_VERSION,
            });
        }
        parsed.clamp_values();
        Ok(parsed)
    }

    /// Loads the default config file, backing up a corrupt file and using defaults on error.
    pub fn load_default_or_default() -> Self {
        Self::load_or_default(&Self::default_config_path())
    }

    /// Loads `path`, preserving an unreadable file beside it and returning defaults on error.
    pub fn load_or_default(path: &Path) -> Self {
        match Self::load(path) {
            Ok(config) => config,
            Err(err) => {
                if path.is_file()
                    && let Err(backup_err) = preserve_unreadable(path, "config-recovery")
                {
                    warn!(
                        path = %path.display(),
                        ?backup_err,
                        "Failed to preserve unreadable config.toml"
                    );
                }
                warn!(path = %path.display(), ?err, "Failed to load config.toml, using defaults");
                Self::default()
            }
        }
    }

    /// Persists the configuration atomically to `path`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if directory creation, serialization, or atomic writing fails.
    pub fn save_to(&self, path: &Path) -> Result<(), CoreError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut normalized = self.clone();
        normalized.schema_version = SCHEMA_VERSION;
        normalized.clamp_values();
        let serialized = normalized.render_toml()?;
        atomic_write(path, serialized.as_bytes())?;
        Ok(())
    }

    /// Persists the configuration atomically to [`Self::default_config_path`].
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if saving fails.
    pub fn save_default(&self) -> Result<(), CoreError> {
        self.save_to(&Self::default_config_path())
    }

    /// Clamps numeric settings to safe ranges.
    pub fn clamp_values(&mut self) {
        self.font_size = if self.font_size.is_finite() {
            self.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
        } else {
            DEFAULT_FONT_SIZE
        };
        self.set_agent_input_font_size(self.agent_input_font_size);
        self.tab_size = self.tab_size.clamp(1, 16);
        self.autosave_delay_ms = self.autosave_delay_ms.min(30_000);
        self.sidebar_width = if self.sidebar_width.is_finite() {
            self.sidebar_width
                .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH)
        } else {
            DEFAULT_SIDEBAR_WIDTH
        };
        self.agent_dock_width = if self.agent_dock_width.is_finite() {
            self.agent_dock_width
                .clamp(MIN_AGENT_DOCK_WIDTH, MAX_AGENT_DOCK_WIDTH)
        } else {
            DEFAULT_AGENT_DOCK_WIDTH
        };
        self.ui_scale = if self.ui_scale.is_finite() {
            self.ui_scale.clamp(MIN_UI_SCALE, MAX_UI_SCALE)
        } else {
            DEFAULT_UI_SCALE
        };
        self.terminal_height = if self.terminal_height.is_finite() {
            self.terminal_height
                .clamp(MIN_TERMINAL_HEIGHT, MAX_TERMINAL_HEIGHT)
        } else {
            DEFAULT_TERMINAL_HEIGHT
        };
        self.soft_wrap_extensions = normalize_extension_list(&self.soft_wrap_extensions);
        self.remote.sanitize();
    }

    /// Returns whether soft wrap should be enabled for a document with the given `path` and
    /// `language`, accounting for both the global `soft_wrap` toggle and per-extension exceptions.
    pub fn effective_soft_wrap(&self, path: Option<&Path>, language: LanguageId) -> bool {
        if self.soft_wrap {
            return true;
        }
        if let Some(ext) = path
            .and_then(Path::extension)
            .and_then(|os| os.to_str())
            .map(str::to_ascii_lowercase)
            && self
                .soft_wrap_extensions
                .iter()
                .any(|configured| normalize_single_extension(configured) == ext)
        {
            return true;
        }
        if path.is_none() && language == LanguageId::Markdown {
            return self.soft_wrap_extensions.iter().any(|configured| {
                let norm = normalize_single_extension(configured);
                norm == "md" || norm == "markdown"
            });
        }
        false
    }

    /// Parses a comma-, semicolon-, or whitespace-separated list of file extensions into a
    /// normalized, deduplicated list without leading dots.
    pub fn parse_soft_wrap_extensions(raw: &str) -> Vec<String> {
        let tokens: Vec<String> = raw
            .split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
            .map(ToOwned::to_owned)
            .collect();
        normalize_extension_list(&tokens)
    }

    /// Formats `soft_wrap_extensions` as a clean comma-separated string for settings display.
    pub fn format_soft_wrap_extensions(&self) -> String {
        self.soft_wrap_extensions.join(", ")
    }

    /// Adjusts `font_size` by `delta` while respecting safe min/max bounds.
    pub fn adjust_font_size(&mut self, delta: f32) -> f32 {
        self.font_size = (self.font_size + delta).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        self.font_size
    }

    /// Sets the agent composer font size, clamped to the supported range.
    pub const fn set_agent_input_font_size(&mut self, size: f32) {
        self.agent_input_font_size = if size.is_finite() {
            size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
        } else {
            DEFAULT_FONT_SIZE
        };
    }

    /// Resets `font_size` back to [`DEFAULT_FONT_SIZE`].
    pub const fn reset_font_size(&mut self) -> f32 {
        self.font_size = DEFAULT_FONT_SIZE;
        self.font_size
    }

    /// Adjusts `ui_scale` by `delta`, rounding to 2 decimal places to avoid float drift and
    /// clamping to `MIN_UI_SCALE..=MAX_UI_SCALE`.
    pub fn adjust_ui_scale(&mut self, delta: f32) -> f32 {
        let base = if self.ui_scale.is_finite() {
            self.ui_scale
        } else {
            DEFAULT_UI_SCALE
        };
        let next = if delta.is_finite() {
            ((base + delta) * 100.0).round() / 100.0
        } else {
            base
        };
        self.ui_scale = next.clamp(MIN_UI_SCALE, MAX_UI_SCALE);
        self.ui_scale
    }

    /// Resets `ui_scale` back to [`DEFAULT_UI_SCALE`].
    pub const fn reset_ui_scale(&mut self) -> f32 {
        self.ui_scale = DEFAULT_UI_SCALE;
        self.ui_scale
    }

    /// Sets `sidebar_width`, clamping to `MIN_SIDEBAR_WIDTH..=MAX_SIDEBAR_WIDTH`.
    pub const fn set_sidebar_width(&mut self, width: f32) -> f32 {
        self.sidebar_width = if width.is_finite() {
            width.clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH)
        } else {
            DEFAULT_SIDEBAR_WIDTH
        };
        self.sidebar_width
    }

    /// Returns the workspace side where the AI Agent Dock is mounted (always opposite the sidebar).
    pub const fn agent_dock_position(&self) -> SidebarPosition {
        self.sidebar_position.opposite()
    }

    /// Sets `agent_dock_width`, clamping to `MIN_AGENT_DOCK_WIDTH..=MAX_AGENT_DOCK_WIDTH`.
    pub const fn set_agent_dock_width(&mut self, width: f32) -> f32 {
        self.agent_dock_width = if width.is_finite() {
            width.clamp(MIN_AGENT_DOCK_WIDTH, MAX_AGENT_DOCK_WIDTH)
        } else {
            DEFAULT_AGENT_DOCK_WIDTH
        };
        self.agent_dock_width
    }

    /// Sets `terminal_height`, clamping to `MIN_TERMINAL_HEIGHT..=MAX_TERMINAL_HEIGHT`.
    pub const fn set_terminal_height(&mut self, height: f32) -> f32 {
        self.terminal_height = if height.is_finite() {
            height.clamp(MIN_TERMINAL_HEIGHT, MAX_TERMINAL_HEIGHT)
        } else {
            DEFAULT_TERMINAL_HEIGHT
        };
        self.terminal_height
    }

    /// Toggles `sidebar_position` between [`SidebarPosition::Left`] and
    /// [`SidebarPosition::Right`], returning the updated position.
    pub const fn toggle_sidebar_position(&mut self) -> SidebarPosition {
        self.sidebar_position = match self.sidebar_position {
            SidebarPosition::Left => SidebarPosition::Right,
            SidebarPosition::Right => SidebarPosition::Left,
        };
        self.sidebar_position
    }

    /// Restores per-window layout fields from `local` onto `self`.
    ///
    /// Shared preferences (theme, fonts, keybindings, …) still come from the incoming
    /// config, but visibility, dock side, panel sizes, and UI zoom stay local so
    /// changing layout or zoom in one window does not force the same state onto
    /// sibling windows.
    pub const fn preserve_window_layout(&mut self, local: &Self) {
        self.sidebar_position = local.sidebar_position;
        self.sidebar_width = local.sidebar_width;
        self.sidebar_visible = local.sidebar_visible;
        self.agent_dock_visible = local.agent_dock_visible;
        self.agent_dock_width = local.agent_dock_width;
        self.terminal_height = local.terminal_height;
        self.ui_scale = local.ui_scale;
    }
}

/// Copies an unreadable settings file beside itself so the next save can replace it safely.
fn preserve_unreadable(path: &Path, prefix: &str) -> Result<(), CoreError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let raw = fs::read(path)?;
    let mut backup = tempfile::Builder::new()
        .prefix(prefix)
        .suffix(".toml")
        .tempfile_in(parent)?;
    backup.write_all(&raw)?;
    backup.as_file().sync_all()?;
    let (_, backup_path) = backup.keep().map_err(|err| err.error)?;
    warn!(path = %backup_path.display(), "Preserved unreadable config file");
    Ok(())
}

fn default_tts_model() -> String {
    String::from("de-thorsten-medium")
}

/// Default file extensions that keep soft wrap enabled when global soft wrap is off.
fn default_soft_wrap_extensions() -> Vec<String> {
    vec![String::from("md"), String::from("txt")]
}

fn normalize_single_extension(raw: &str) -> String {
    raw.trim().trim_start_matches('.').to_ascii_lowercase()
}

fn normalize_extension_list(entries: &[String]) -> Vec<String> {
    let mut normalized = Vec::with_capacity(entries.len());
    for entry in entries {
        let cleaned = normalize_single_extension(entry);
        if !cleaned.is_empty() && !normalized.contains(&cleaned) {
            normalized.push(cleaned);
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::error::Error;
    use std::fs;
    use std::path::Path;

    use tempfile::tempdir;

    use super::{
        AppConfig, DEFAULT_FONT_SIZE, DEFAULT_SIDEBAR_WIDTH, DEFAULT_TERMINAL_HEIGHT,
        DEFAULT_UI_SCALE, ImageToolbarPosition, MAX_FONT_SIZE, MAX_SIDEBAR_WIDTH,
        MAX_TERMINAL_HEIGHT, MAX_UI_SCALE, MIN_FONT_SIZE, MIN_SIDEBAR_WIDTH, MIN_TERMINAL_HEIGHT,
        MIN_UI_SCALE, SCHEMA_VERSION, SidebarPosition, SpeechEngine, StatusBarItems, UI_SCALE_STEP,
    };
    use crate::{CoreError, LanguageId};

    #[test]
    fn defaults_match_expected_layout_and_scale_values() {
        let cfg = AppConfig::default();
        assert!(cfg.autosave);
        assert_eq!(cfg.autosave_delay_ms, 0);
        assert!(!cfg.soft_wrap);
        assert_eq!(cfg.soft_wrap_extensions, vec!["md", "txt"]);
        assert!(cfg.confirm_delete);
        assert!(cfg.explorer_respect_gitignore);
        assert!(cfg.keybindings.is_empty());
        assert_eq!(cfg.sidebar_position, SidebarPosition::Right);
        assert!((cfg.agent_input_font_size - DEFAULT_FONT_SIZE).abs() < f32::EPSILON);
        assert!((cfg.sidebar_width - DEFAULT_SIDEBAR_WIDTH).abs() < f32::EPSILON);
        assert!(!cfg.sidebar_visible);
        assert!((cfg.ui_scale - DEFAULT_UI_SCALE).abs() < f32::EPSILON);
        assert!((cfg.terminal_height - DEFAULT_TERMINAL_HEIGHT).abs() < f32::EPSILON);
        assert!(cfg.show_tab_icons);
        assert!(!cfg.show_tab_close_button);
        assert!(!cfg.show_tab_bar_new_button);
        assert!(cfg.preview_tabs);
        assert_eq!(cfg.image_toolbar_position, ImageToolbarPosition::Top);
        assert_eq!(cfg.file_display, super::FileDisplay::Path);
        assert_eq!(cfg.status_bar, StatusBarItems::default());
        assert!(cfg.status_bar.git_branch);
        assert!(cfg.status_bar.git_identity);
        assert!(cfg.status_bar.file_path);
        assert!(cfg.status_bar.status_message);
        assert!(cfg.status_bar.settings);
        assert!(!cfg.status_bar.cursor_position);
        assert!(!cfg.status_bar.file_display);
        assert!(!cfg.status_bar.theme);
        assert!(!cfg.onboarding_completed);
    }

    #[test]
    fn onboarding_completed_defaults_false_and_round_trips() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("config.toml");

        fs::write(&path, format!("schema_version = {SCHEMA_VERSION}\n"))?;
        assert!(!AppConfig::load(&path)?.onboarding_completed);

        let cfg = AppConfig {
            onboarding_completed: true,
            ..AppConfig::default()
        };
        cfg.save_to(&path)?;
        assert!(AppConfig::load(&path)?.onboarding_completed);
        Ok(())
    }

    #[test]
    fn file_display_formats_path_or_basename() {
        use super::FileDisplay;

        assert_eq!(
            FileDisplay::Path.format_path("src/app/main.rs"),
            "src/app/main.rs"
        );
        assert_eq!(FileDisplay::Name.format_path("src/app/main.rs"), "main.rs");
        assert_eq!(FileDisplay::Name.format_path("README.md"), "README.md");
        assert_eq!(FileDisplay::Name.format_path(""), "");
    }

    #[test]
    fn file_display_loads_legacy_git_file_display_alias() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            format!("schema_version = {SCHEMA_VERSION}\ngit_file_display = \"name\"\n"),
        )?;
        let loaded = AppConfig::load(&path)?;
        assert_eq!(loaded.file_display, super::FileDisplay::Name);
        Ok(())
    }

    #[test]
    fn explorer_respect_gitignore_round_trips_and_defaults() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("config.toml");

        let mut cfg = AppConfig::default();
        assert!(cfg.explorer_respect_gitignore);
        cfg.explorer_respect_gitignore = false;
        cfg.save_to(&path)?;
        assert!(!AppConfig::load(&path)?.explorer_respect_gitignore);

        fs::write(&path, format!("schema_version = {SCHEMA_VERSION}\n"))?;
        assert!(AppConfig::load(&path)?.explorer_respect_gitignore);
        Ok(())
    }

    #[test]
    fn soft_wrap_exceptions_apply_when_global_wrap_is_off() {
        let mut cfg = AppConfig::default();
        assert!(!cfg.soft_wrap);
        assert!(cfg.effective_soft_wrap(Some(Path::new("README.md")), LanguageId::Markdown));
        assert!(cfg.effective_soft_wrap(Some(Path::new("notes.TXT")), LanguageId::PlainText));
        assert!(!cfg.effective_soft_wrap(Some(Path::new("main.rs")), LanguageId::Rust));
        assert!(cfg.effective_soft_wrap(None, LanguageId::Markdown));
        assert!(!cfg.effective_soft_wrap(None, LanguageId::Rust));

        cfg.soft_wrap_extensions = AppConfig::parse_soft_wrap_extensions(" .rst, MD ; txt, md ");
        assert_eq!(cfg.soft_wrap_extensions, vec!["rst", "md", "txt"]);
        assert_eq!(cfg.format_soft_wrap_extensions(), "rst, md, txt");
        assert!(cfg.effective_soft_wrap(Some(Path::new("doc.rst")), LanguageId::PlainText));

        cfg.soft_wrap = true;
        assert!(cfg.effective_soft_wrap(Some(Path::new("main.rs")), LanguageId::Rust));
    }

    #[test]
    fn config_round_trips_and_clamps_extremes() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("config.toml");

        let mut keybindings = BTreeMap::new();
        keybindings.insert(String::from("quick_open"), String::from("cmd-k"));

        let mut cfg = AppConfig {
            theme_id: "custom-light".into(),
            last_dark_theme: "creso-obsidian".into(),
            last_light_theme: "custom-light".into(),
            editor_font_family: "Menlo".into(),
            folder_icon_style: crate::icon_pack::FolderIconStyle::Semantic,
            icon_pack: "minimal".into(),
            font_size: 16.0,
            tab_size: 2,
            soft_wrap: true,
            soft_wrap_extensions: vec!["md".into(), "txt".into(), "log".into()],
            confirm_delete: false,
            keybindings,
            find_mode: super::FindMode::FindOnly,
            autosave: true,
            autosave_delay_ms: 800,
            sidebar_position: SidebarPosition::Left,
            sidebar_width: 320.0,
            sidebar_visible: false,
            agent_dock_visible: true,
            agent_dock_width: 410.0,
            agent_input_font_size: 19.0,
            agent_fullscreen_split: true,
            ui_scale: 1.2,
            terminal_height: 300.0,
            show_tab_icons: false,
            show_tab_close_button: true,
            show_tab_bar_new_button: true,
            preview_tabs: false,
            image_toolbar_position: ImageToolbarPosition::Bottom,
            status_bar: StatusBarItems {
                git_branch: false,
                cursor_position: true,
                theme: true,
                ..StatusBarItems::default()
            },
            speech_engine: SpeechEngine::Local,
            speech_model: String::from("small-q5_1"),
            tts_model: String::from("en-lessac-medium"),
            speech_locale: Some(String::from("de-DE")),
            git_profiles: Vec::new(),
            git_profile_bindings: BTreeMap::new(),
            git_panel_workspaces: BTreeMap::new(),
            git: crate::GitSettings::default(),
            auto_check_updates: false,
            commit_message_agent: String::from("claude"),
            ..AppConfig::default()
        };
        cfg.save_to(&path)?;

        let loaded = AppConfig::load(&path)?;
        assert_eq!(loaded, cfg);

        cfg.adjust_font_size(100.0);
        assert!((cfg.font_size - MAX_FONT_SIZE).abs() < f32::EPSILON);
        cfg.adjust_font_size(-100.0);
        assert!((cfg.font_size - MIN_FONT_SIZE).abs() < f32::EPSILON);
        cfg.reset_font_size();
        assert!((cfg.font_size - DEFAULT_FONT_SIZE).abs() < f32::EPSILON);
        Ok(())
    }

    #[test]
    fn clamping_and_helpers_handle_bounds_and_non_finite_values() {
        let mut cfg = AppConfig {
            font_size: f32::NAN,
            agent_input_font_size: f32::INFINITY,
            sidebar_width: f32::INFINITY,
            ui_scale: f32::NEG_INFINITY,
            terminal_height: f32::NAN,
            ..AppConfig::default()
        };
        cfg.clamp_values();
        assert!((cfg.font_size - DEFAULT_FONT_SIZE).abs() < f32::EPSILON);
        assert!((cfg.agent_input_font_size - DEFAULT_FONT_SIZE).abs() < f32::EPSILON);
        cfg.set_agent_input_font_size(MIN_FONT_SIZE - 1.0);
        assert!((cfg.agent_input_font_size - MIN_FONT_SIZE).abs() < f32::EPSILON);
        cfg.set_agent_input_font_size(MAX_FONT_SIZE + 1.0);
        assert!((cfg.agent_input_font_size - MAX_FONT_SIZE).abs() < f32::EPSILON);
        assert!((cfg.sidebar_width - DEFAULT_SIDEBAR_WIDTH).abs() < f32::EPSILON);
        assert!((cfg.ui_scale - DEFAULT_UI_SCALE).abs() < f32::EPSILON);
        assert!((cfg.terminal_height - DEFAULT_TERMINAL_HEIGHT).abs() < f32::EPSILON);

        assert!((cfg.set_sidebar_width(50.0) - MIN_SIDEBAR_WIDTH).abs() < f32::EPSILON);
        assert!((cfg.set_sidebar_width(999.0) - MAX_SIDEBAR_WIDTH).abs() < f32::EPSILON);
        assert!((cfg.set_sidebar_width(f32::NAN) - DEFAULT_SIDEBAR_WIDTH).abs() < f32::EPSILON);

        assert!((cfg.set_terminal_height(20.0) - MIN_TERMINAL_HEIGHT).abs() < f32::EPSILON);
        assert!((cfg.set_terminal_height(2000.0) - MAX_TERMINAL_HEIGHT).abs() < f32::EPSILON);
        assert!(
            (cfg.set_terminal_height(f32::INFINITY) - DEFAULT_TERMINAL_HEIGHT).abs() < f32::EPSILON
        );

        assert_eq!(cfg.toggle_sidebar_position(), SidebarPosition::Left);
        assert_eq!(cfg.toggle_sidebar_position(), SidebarPosition::Right);
    }

    #[test]
    fn adjust_ui_scale_avoids_float_drift_and_clamps() {
        let mut cfg = AppConfig::default();

        assert!((cfg.adjust_ui_scale(UI_SCALE_STEP) - 1.1).abs() < 1e-6);
        assert!((cfg.adjust_ui_scale(UI_SCALE_STEP) - 1.2).abs() < 1e-6);
        assert!((cfg.adjust_ui_scale(UI_SCALE_STEP) - 1.3).abs() < 1e-6);
        assert_eq!(format!("{:.2}", cfg.ui_scale), "1.30");

        assert!((cfg.adjust_ui_scale(5.0) - MAX_UI_SCALE).abs() < f32::EPSILON);
        assert!((cfg.adjust_ui_scale(-5.0) - MIN_UI_SCALE).abs() < f32::EPSILON);
        assert!((cfg.reset_ui_scale() - DEFAULT_UI_SCALE).abs() < f32::EPSILON);
    }

    #[test]
    fn preserve_window_layout_keeps_panel_state_while_adopting_shared_prefs() {
        let local = AppConfig {
            sidebar_visible: false,
            agent_dock_visible: false,
            sidebar_position: SidebarPosition::Right,
            sidebar_width: 280.0,
            agent_dock_width: 360.0,
            terminal_height: 220.0,
            ui_scale: 1.3,
            theme_id: "local-theme".into(),
            soft_wrap: false,
            ..AppConfig::default()
        };
        let mut incoming = AppConfig {
            sidebar_visible: true,
            agent_dock_visible: true,
            sidebar_position: SidebarPosition::Left,
            sidebar_width: 400.0,
            agent_dock_width: 500.0,
            terminal_height: 340.0,
            ui_scale: 0.8,
            theme_id: "shared-theme".into(),
            soft_wrap: true,
            autosave: false,
            ..AppConfig::default()
        };

        incoming.preserve_window_layout(&local);

        assert!(!incoming.sidebar_visible);
        assert!(!incoming.agent_dock_visible);
        assert_eq!(incoming.sidebar_position, SidebarPosition::Right);
        assert!((incoming.sidebar_width - 280.0).abs() < f32::EPSILON);
        assert!((incoming.agent_dock_width - 360.0).abs() < f32::EPSILON);
        assert!((incoming.terminal_height - 220.0).abs() < f32::EPSILON);
        assert!((incoming.ui_scale - 1.3).abs() < f32::EPSILON);
        assert_eq!(incoming.theme_id, "shared-theme");
        assert!(incoming.soft_wrap);
        assert!(!incoming.autosave);
    }

    #[test]
    fn schema_v1_config_round_trips_and_rejects_unsupported_versions() -> Result<(), Box<dyn Error>>
    {
        let dir = tempdir()?;
        let path = dir.path().join("config.toml");
        let cfg = AppConfig {
            font_size: 15.0,
            tab_size: 2,
            soft_wrap: true,
            autosave_delay_ms: 900,
            ..AppConfig::default()
        };
        cfg.save_to(&path)?;

        let loaded = AppConfig::load(&path)?;
        assert_eq!(loaded.schema_version, SCHEMA_VERSION);
        assert!((loaded.font_size - 15.0).abs() < f32::EPSILON);
        assert_eq!(loaded.tab_size, 2);
        assert!(loaded.soft_wrap);
        assert_eq!(loaded.autosave_delay_ms, 900);

        fs::write(&path, "schema_version = 9\ntheme_id = \"one-dark\"\n")?;
        assert!(matches!(
            AppConfig::load(&path),
            Err(CoreError::UnsupportedSchema {
                found: 9,
                expected: SCHEMA_VERSION
            })
        ));

        let recovered = AppConfig::load_or_default(&path);
        assert_eq!(recovered, AppConfig::default());
        let backups = fs::read_dir(dir.path())?
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("config-recovery")
            })
            .count();
        assert_eq!(backups, 1);
        Ok(())
    }
}
