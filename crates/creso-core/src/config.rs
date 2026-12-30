//! Persistent user settings (`config.toml`) stored in the platform config directory.
//!
//! Format version [`SCHEMA_VERSION`] is written on every save. There is no migration chain yet.
//! An invalid value falls back to its default and keeps every other setting; a file that is not
//! TOML or has an unsupported version is backed up and replaced with defaults. Both are reported
//! as a [`ConfigNotice`].
//!
//! Saves use annotated TOML ([`AppConfig::render_toml`]): a contiguous `# share` block
//! (nested prefs as inline tables) then a `# don't share` block for identities, paths,
//! and window layout.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::chat_tips::ChatTipsProgress;

mod extension_lists;
mod extension_settings;
mod extension_status;
mod file_edit;
mod file_sync;
mod folder_move;
mod keybindings;
mod persistence;
mod prompts;
mod recovery;
mod speech_vocabulary;
mod terminal;
mod todo_markers;
mod types;

pub use extension_settings::{ExtensionSettings, ExtensionValues};
pub use file_edit::{edit_agent_delegation, turn_remote_access};
pub use file_sync::{ConfigChange, ConfigFileSync, DiskCheck, WriteOutcome, merge_three_way};
pub use keybindings::KeyOverrides;
pub(crate) use keybindings::split_for_saving as split_keybindings_for_saving;
pub use recovery::{ConfigNotice, LoadedConfig};
pub use terminal::TerminalSettings;
pub use todo_markers::DEFAULT_TODO_MARKERS;
pub use types::{
    AutosaveTiming, ClockFormat, FileDisplay, FindMode, GitProfile, ImageToolbarPosition,
    KeymapPreset, LogLevel, ShortcutStyle, SidebarPosition, StatusBarItems,
};

use crate::{
    app_icon::AppIconChoice,
    icon_pack::FolderIconStyle,
    theme::{DARK_DEFAULT, LIGHT_DEFAULT},
};
use extension_lists::{default_soft_wrap_extensions, normalize_extension_list};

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

/// Narrowest editor minimap in logical pixels.
pub const MIN_MINIMAP_WIDTH: f32 = 40.0;
/// Widest editor minimap in logical pixels.
pub const MAX_MINIMAP_WIDTH: f32 = 200.0;
/// Default editor minimap width in logical pixels.
pub const DEFAULT_MINIMAP_WIDTH: f32 = 80.0;

/// Minimum allowed sidebar width in logical pixels.
pub const MIN_SIDEBAR_WIDTH: f32 = 180.0;
/// Maximum allowed sidebar width in logical pixels.
pub const MAX_SIDEBAR_WIDTH: f32 = 560.0;
/// Default sidebar width in logical pixels.
pub const DEFAULT_SIDEBAR_WIDTH: f32 = 276.0;

/// Minimum allowed AI Agent Dock width in logical pixels.
pub const MIN_AGENT_DOCK_WIDTH: f32 = 260.0;
/// Maximum allowed AI Agent Dock width in logical pixels.
///
/// Wide enough for four chat tabs in one row of the Expanded tab strip, next to its "Show chats
/// in one row" chevron (#161). A tab with its fixed 6rem title is 11rem plus 2px of border (the
/// active tab is 1px narrower), tabs are 0.25rem apart, and the chevron takes 1.5rem with its
/// gap: 46.25rem plus 8px. The dock adds 1.25rem of padding and a 1px border. The dock is drawn
/// at this width times the UI zoom and a rem is 16px times the zoom, while borders stay 1px, so
/// the dock needs `760 + 9 / ui_scale`: about 773 at the smallest zoom (70 %). Pixel rounding
/// moves the measured minimum to 774 (at 80 %); the rest is slack for other display densities.
/// The headless layout check `perf_harness::scenarios::chat_tab_fit` measures every zoom step.
pub const MAX_AGENT_DOCK_WIDTH: f32 = 780.0;
/// Default AI Agent Dock width in logical pixels.
pub const DEFAULT_AGENT_DOCK_WIDTH: f32 = 320.0;

/// Shortest chat title shown in agent chat tab tooltips, in characters.
pub const MIN_AGENT_TOOLTIP_TITLE_CHARS: usize = 16;
/// Longest chat title shown in agent chat tab tooltips, in characters.
pub const MAX_AGENT_TOOLTIP_TITLE_CHARS: usize = 256;
/// Default chat title length in agent chat tab tooltips, in characters.
pub const DEFAULT_AGENT_TOOLTIP_TITLE_CHARS: usize = 64;

/// Minimum allowed per-window UI zoom scale factor.
pub const MIN_UI_SCALE: f32 = 0.7;
/// Maximum allowed per-window UI zoom scale factor.
pub const MAX_UI_SCALE: f32 = 2.0;
/// Slowest [`AppConfig::voice_speed`], in percent.
pub const MIN_VOICE_SPEED: u16 = 50;
/// Fastest [`AppConfig::voice_speed`], in percent.
pub const MAX_VOICE_SPEED: u16 = 200;
/// The voice's own tempo.
pub const DEFAULT_VOICE_SPEED: u16 = 100;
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
    /// App icon in the Dock (macOS) and inside the app: one icon, or the active theme's.
    pub app_icon: AppIconChoice,
    /// Editor monospace font size in logical pixels.
    pub font_size: f32,
    /// Number of columns per indentation level.
    pub tab_size: usize,
    /// Insert tab characters unless a file's `.editorconfig` specifies a different style.
    pub indent_with_tabs: bool,
    /// Whether long lines wrap inside the editor viewport.
    pub soft_wrap: bool,
    /// Lowercase file extensions (without leading dot) that always enable soft wrap even when
    /// global `soft_wrap` is off (defaults to `["md", "txt"]`).
    pub soft_wrap_extensions: Vec<String>,
    /// Whether the editor draws faint markers for spaces and tabs.
    pub show_whitespace: bool,
    /// Whether code editors draw a vertical guide per indentation level.
    pub indent_guides: bool,
    /// Optional allowlist of lowercase file extensions (without leading dot) where inline color
    /// previews and the color picker are active. When empty, all file formats are enabled.
    pub color_picker_extensions: Vec<String>,
    /// Whether a scaled-down overview of the file sits at the right edge of each editor.
    pub minimap: bool,
    /// Minimap width in logical pixels.
    pub minimap_width: f32,
    /// Whether lightweight project symbol indexing, Quick Open symbol search (`@` / `#`),
    /// hover previews, and Go-to-Definition (`Cmd+Click` / `F12`) are enabled.
    pub symbol_navigation: bool,
    /// Whether the completion menu also offers functions, classes, types, and constants from the
    /// project symbol index (needs `symbol_navigation`).
    pub symbol_completions: bool,
    /// Whether brackets in code are colored by nesting depth (off by default).
    pub bracket_pair_colors: bool,
    /// Whether extensions may check open files and show problems, hover text and quick fixes.
    pub extension_language_tools: bool,
    /// Whether extension language tools may draw gutter icons, highlights and inline hints.
    pub extension_decorations: bool,
    /// Extension decoration sets (`extension/set`) the user turned off.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub extension_decorations_hidden: BTreeSet<String>,
    /// Whether typing a quote or opening bracket with text selected wraps the selection in the
    /// pair instead of replacing it.
    pub surround_selection: bool,
    /// Whether the first lines of the scopes around the top visible line stay pinned at the top
    /// of the editor while scrolling.
    pub sticky_scroll: bool,
    /// Most lines sticky scroll pins at once (1–10).
    pub sticky_scroll_max_lines: usize,
    /// Whether the sidebar offers the Outline tab (the active file's symbols).
    pub outline_sidebar: bool,
    /// Whether a project's `.editorconfig` sets indentation per file and the line endings,
    /// final newline, and trailing whitespace on save.
    pub editorconfig: bool,
    /// Whether user and project snippets are offered in the completion menu.
    pub snippets: bool,
    /// Whether deleting files or folders in the Explorer asks for 2-step confirmation first.
    pub confirm_delete: bool,
    /// When `true`, the Explorer and Quick Open hide files matched by `.gitignore` / exclude rules.
    /// When `false`, ignored files stay visible in the tree.
    pub explorer_respect_gitignore: bool,
    /// Whether entries dragged in the Explorer slide from their rows into the card stack under
    /// the cursor (`false` shows the stack at once).
    pub explorer_animate_drags: bool,
    /// Words the TODO Explorer (`!` in Quick Open) finds in comments, matched case-sensitively.
    pub todo_markers: Vec<String>,
    /// User-customized keyboard shortcuts (`action_id -> keys`, e.g. `quick_open = ["cmd-p"]`).
    /// An empty list unbinds the action; omitted entries use the defaults. Stored as a string
    /// per action plus `extra_keybindings` (see [`KeyOverrides`]).
    #[serde(with = "keybindings")]
    pub keybindings: KeyOverrides,
    /// Default keys the shortcuts start from (Default or Emacs); `keybindings` apply on top.
    #[serde(default, skip_serializing_if = "KeymapPreset::is_default")]
    pub keymap_preset: KeymapPreset,
    /// Whether Find in File shows the replacement field.
    pub find_mode: FindMode,
    /// Whether saved files automatically persist on edit.
    pub autosave: bool,
    /// When to save edits while autosave is on.
    pub autosave_timing: AutosaveTiming,
    /// Whether explicit saves (⌘S, Save & Close) run the document formatter first.
    pub format_on_save: bool,
    /// Formatter tools whose "not installed" prompt was turned off for Format on save
    /// ("Don't show again"). Saves skip formatting silently for them.
    pub formatter_prompts_dismissed: Vec<String>,
    /// Whether opening a file offers its language pack when that is not installed.
    pub suggest_language_packs: bool,
    /// Language pack IDs the user answered with "Don't ask again".
    pub language_prompts_dismissed: Vec<String>,
    /// Per language key: the formatter the user picked, `builtin` or `<extension>/<tool>`
    /// (see [`crate::formatter::choice`]). Languages without an entry use the default.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub formatters: BTreeMap<String, String>,
    /// SSH hosts whose user declined installing the remote watcher helper.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_helper_declined: Vec<String>,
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
    /// Whether the agent composer shows Planned Messages (schedule a prompt for later).
    pub planned_messages_enabled: bool,
    /// Whether ordinary agent chats automatically send `continue` after a usage limit resets.
    pub continue_after_usage_limit: bool,
    /// Whether a chat handed to a new agent session lists the files it already changed.
    pub handoff_changed_files: bool,
    /// Whether local agents start with a slightly lower CPU priority than CresoEdit.
    pub agent_lower_priority: bool,
    /// Whether the system shows a notification when an agent waits for an answer and no `CresoEdit`
    /// is open.
    pub notify_agent_questions: bool,
    /// Whether quitting asks what the agents that still work should do.
    pub confirm_quit_with_agents: bool,
    /// Whether Routines (prompts an agent runs on a schedule) are on.
    pub routines_enabled: bool,
    /// Whether CresoEdit exposes its built-in read-only MCP server to started agent chats.
    pub cresoedit_mcp_server: bool,
    /// Whether agent chats may propose CresoEdit settings and setup changes for the user to
    /// confirm (`propose_changes` of the built-in MCP server). Off by default.
    pub agent_setup_changes: bool,
    /// Whether agent chats may also propose new MCP servers (`propose_changes` with an
    /// `mcp_server` change). Needs `agent_setup_changes`. Off by default.
    pub agent_setup_mcp_servers: bool,
    /// Whether typing `@` in the agent composer opens a menu of project files and folders.
    pub agent_file_mentions: bool,
    /// Whether the empty message box suggests the next message after a finished agent turn.
    pub agent_prompt_suggestions: bool,
    /// Whether agent chat messages show the time they were sent next to the author.
    pub agent_message_times: bool,
    /// Whether a new agent chat may show a tip: a prompt to try, at most one a day.
    pub agent_chat_tips: bool,
    /// Which chat tips were shown already.
    #[serde(default, skip_serializing_if = "ChatTipsProgress::is_default")]
    pub chat_tips: ChatTipsProgress,
    /// Whether a PR review by an agent posts its findings to the pull request through `gh`.
    pub github_post_agent_reviews: bool,
    /// Characters of a chat title shown in agent chat tab tooltips before cutting with `…`.
    pub agent_tooltip_title_chars: usize,
    /// 12- or 24-hour clock for times of day, or the OS preference.
    pub clock_format: ClockFormat,
    /// Areas and chat width of the full-window AI workspace.
    pub ai_workspace: crate::ai_workspace::AiWorkspaceSettings,
    /// Whether the Fullscreen AI view displays two agent sessions side-by-side.
    pub agent_fullscreen_split: bool,
    /// Whether the Fullscreen AI Workspace collapses its chat sidebar into a hover-to-peek edge.
    pub agent_rail_collapsed: bool,
    /// Whether the AI Agent Dock shows its chat tabs in one row that scrolls sideways
    /// (`true`) instead of wrapping them onto several lines (`false`, the default).
    pub agent_chat_tabs_compact: bool,
    /// Per-window UI zoom scale factor (kept local via [`Self::preserve_window_layout`]).
    pub ui_scale: f32,
    /// Integrated terminal panel height in logical pixels.
    pub terminal_height: f32,
    /// Integrated terminal font size and scrollback.
    pub terminal: TerminalSettings,
    /// Local interactive shell executable. An empty path uses the system default.
    pub terminal_shell: String,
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
    /// Whether a video tab starts playing as soon as it is shown (off by default).
    pub autoplay_videos: bool,
    /// Keep confirmed edits in memory for recovery of newly opened extension file tabs.
    pub extension_editor_recovery: bool,
    /// Visibility toggles for items in the bottom status bar.
    pub status_bar: StatusBarItems,
    /// Installed Whisper model id (`tiny-q5_1`, `base-q5_1`, `small-q5_1`, `large-v3-turbo-q5_0`).
    pub speech_model: String,
    /// Dictation language (`de-DE`, `en-US`); `None` lets Whisper detect it.
    pub speech_locale: Option<String>,
    /// Names and terms Local Whisper should expect when dictating (`speech_vocabulary`).
    pub speech_vocabulary: Vec<String>,
    /// Whether replies can be read aloud here and in the phone app.
    pub read_aloud: bool,
    /// How fast the voice talks in Live and when reading aloud, in percent of its own tempo.
    pub voice_speed: u16,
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
    /// Local History: recording on or off, and how long and how much each project keeps.
    pub local_history: crate::LocalHistorySettings,
    /// Whether file lists (Git changes, Project Search) show full relative paths or names only.
    #[serde(alias = "git_file_display")]
    pub file_display: FileDisplay,
    /// Whether CresoEdit checks for app updates in the background (release builds: shortly after
    /// launch on macOS, at most once a day on Linux).
    pub auto_check_updates: bool,
    /// Whether each start compares installed catalog extensions with the signed catalog.
    pub auto_check_extension_updates: bool,
    /// Whether outdated agent CLIs (Settings → Providers) are updated without asking whenever
    /// a CLI check finds a newer version (after first use, then every four hours).
    pub auto_update_agent_clis: bool,
    /// Preferred agent provider id for AI commit messages (`claude`, `codex`, …).
    ///
    /// Empty means auto-pick: the only installed+enabled provider, else the Agents default.
    pub commit_message_agent: String,
    /// Preferred agent provider id for Edit with Agent (inline edits of the selection).
    ///
    /// Empty means auto-pick, like [`Self::commit_message_agent`].
    pub inline_edit_agent: String,
    /// Model id for Edit with Agent, used only with an explicit [`Self::inline_edit_agent`].
    ///
    /// Empty means the provider's small fast model.
    pub inline_edit_model: String,
    /// Reusable text snippets for the agent composer.
    #[serde(skip_serializing_if = "crate::prompt_skills::PromptSkills::is_empty")]
    pub prompt_skills: crate::prompt_skills::PromptSkills,
    /// Default tracing verbosity when `CRESO_LOG` / `RUST_LOG` are unset (applied at launch).
    #[serde(default)]
    pub log_level: LogLevel,
    /// Code of the interface language, such as `en`. The UI falls back to English for a language
    /// it does not have, and the file keeps the value.
    pub language: String,
    /// When CresoEdit keeps the computer awake.
    pub keep_awake: crate::keep_awake::KeepAwakeMode,
    /// Optional mobile Remote Companion server settings.
    #[serde(default)]
    pub remote: crate::RemoteAccessConfig,
    /// Whether the first-run setup wizard has been completed or skipped.
    #[serde(default)]
    pub onboarding_completed: bool,
    /// Modifier key of CresoEdit's shortcuts on Linux (ignored on macOS).
    #[serde(default, skip_serializing_if = "ShortcutStyle::is_default")]
    pub shortcut_style: ShortcutStyle,
    /// Linux, macOS shortcut style on Wayland: ask the compositor to send its own Super
    /// shortcuts to a focused CresoEdit window. Off by default.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub capture_desktop_shortcuts: bool,
    /// Per project folder: whether its own formatter (`node_modules/.bin/prettier`) may run.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub local_formatters: crate::formatter::LocalFormatterChoices,
    /// Per project folder: extension status items (`extension/view`) the user hid.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extension_status_hidden: BTreeMap<String, BTreeSet<String>>,
    /// Extension settings changed under Settings → Extensions (global and per project).
    pub extension_settings: ExtensionSettings,
    /// MCP servers the user added under Settings → MCP Servers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_mcp_servers: Vec<crate::user_mcp::UserMcpServer>,
    /// Delegation of subtasks to other agents (Settings → Delegation).
    pub agent_delegation: crate::agent_delegation::AgentDelegationSettings,
    /// Older key for hidden GitHub Stars badges; read once and moved into
    /// `extension_status_hidden` by [`Self::migrate_legacy_values`].
    #[serde(default, skip_serializing)]
    pub github_stars_hidden: BTreeSet<String>,
}

impl Default for AppConfig {
    #[expect(
        clippy::too_many_lines,
        reason = "one line per config field; a struct literal cannot be split up"
    )]
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            theme_id: DARK_DEFAULT.into(),
            last_dark_theme: DARK_DEFAULT.into(),
            last_light_theme: LIGHT_DEFAULT.into(),
            editor_font_family: "Geist Mono".into(),
            icon_pack: "vscode-icons-mac".into(),
            folder_icon_style: FolderIconStyle::Uniform,
            app_icon: AppIconChoice::default(),
            font_size: DEFAULT_FONT_SIZE,
            tab_size: 4,
            indent_with_tabs: false,
            soft_wrap: false,
            soft_wrap_extensions: default_soft_wrap_extensions(),
            show_whitespace: false,
            indent_guides: true,
            color_picker_extensions: Vec::new(),
            minimap: true,
            minimap_width: DEFAULT_MINIMAP_WIDTH,
            symbol_navigation: true,
            symbol_completions: true,
            bracket_pair_colors: false,
            extension_language_tools: true,
            extension_decorations: true,
            extension_decorations_hidden: BTreeSet::new(),
            surround_selection: true,
            sticky_scroll: false,
            sticky_scroll_max_lines: crate::sticky_scroll::DEFAULT_STICKY_SCROLL_LINES,
            outline_sidebar: true,
            editorconfig: true,
            snippets: true,
            confirm_delete: true,
            explorer_respect_gitignore: true,
            todo_markers: todo_markers::defaults(),
            explorer_animate_drags: true,
            keybindings: BTreeMap::new(),
            keymap_preset: KeymapPreset::default(),
            find_mode: FindMode::default(),
            autosave: true,
            autosave_timing: AutosaveTiming::default(),
            format_on_save: false,
            formatter_prompts_dismissed: Vec::new(),
            suggest_language_packs: true,
            language_prompts_dismissed: Vec::new(),
            formatters: BTreeMap::new(),
            remote_helper_declined: Vec::new(),
            sidebar_position: SidebarPosition::Right,
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            sidebar_visible: false,
            agent_dock_visible: false,
            agent_dock_width: DEFAULT_AGENT_DOCK_WIDTH,
            agent_input_font_size: DEFAULT_FONT_SIZE,
            planned_messages_enabled: true,
            continue_after_usage_limit: true,
            handoff_changed_files: true,
            agent_lower_priority: true,
            notify_agent_questions: true,
            confirm_quit_with_agents: true,
            routines_enabled: true,
            cresoedit_mcp_server: true,
            agent_setup_changes: false,
            agent_setup_mcp_servers: false,
            agent_file_mentions: true,
            agent_prompt_suggestions: false,
            agent_message_times: true,
            agent_chat_tips: true,
            chat_tips: ChatTipsProgress::default(),
            github_post_agent_reviews: true,
            agent_tooltip_title_chars: DEFAULT_AGENT_TOOLTIP_TITLE_CHARS,
            clock_format: ClockFormat::System,
            ai_workspace: crate::ai_workspace::AiWorkspaceSettings::default(),
            agent_fullscreen_split: false,
            agent_rail_collapsed: false,
            agent_chat_tabs_compact: false,
            ui_scale: DEFAULT_UI_SCALE,
            terminal_height: DEFAULT_TERMINAL_HEIGHT,
            terminal: TerminalSettings::default(),
            terminal_shell: String::new(),
            show_tab_icons: true,
            show_tab_close_button: true,
            show_tab_bar_new_button: false,
            preview_tabs: true,
            image_toolbar_position: ImageToolbarPosition::Top,
            autoplay_videos: false,
            extension_editor_recovery: false,
            status_bar: StatusBarItems::default(),
            speech_model: String::from("base-q5_1"),
            speech_locale: None,
            speech_vocabulary: Vec::new(),
            read_aloud: false,
            voice_speed: DEFAULT_VOICE_SPEED,
            git_profiles: Vec::new(),
            git_profile_bindings: BTreeMap::new(),
            git_panel_workspaces: BTreeMap::new(),
            git: crate::GitSettings::default(),
            local_history: crate::LocalHistorySettings::default(),
            file_display: FileDisplay::Path,
            auto_check_updates: true,
            auto_check_extension_updates: true,
            auto_update_agent_clis: true,
            commit_message_agent: String::new(),
            inline_edit_agent: String::new(),
            inline_edit_model: String::new(),
            prompt_skills: crate::prompt_skills::PromptSkills::default(),
            log_level: LogLevel::default(),
            language: String::from("en"),
            keep_awake: crate::keep_awake::KeepAwakeMode::default(),
            remote: crate::RemoteAccessConfig::default(),
            onboarding_completed: false,
            shortcut_style: ShortcutStyle::default(),
            capture_desktop_shortcuts: false,
            local_formatters: BTreeMap::new(),
            extension_status_hidden: BTreeMap::new(),
            extension_settings: ExtensionSettings::default(),
            user_mcp_servers: Vec::new(),
            agent_delegation: crate::agent_delegation::AgentDelegationSettings::default(),
            github_stars_hidden: BTreeSet::new(),
        }
    }
}

impl AppConfig {
    /// Clamps numeric settings to safe ranges.
    pub fn clamp_values(&mut self) {
        self.font_size = if self.font_size.is_finite() {
            self.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
        } else {
            DEFAULT_FONT_SIZE
        };
        self.set_agent_input_font_size(self.agent_input_font_size);
        self.set_agent_tooltip_title_chars(self.agent_tooltip_title_chars);
        self.tab_size = self.tab_size.clamp(1, 16);
        self.set_minimap_width(self.minimap_width);
        self.sticky_scroll_max_lines = self.sticky_scroll_max_lines.clamp(
            crate::sticky_scroll::MIN_STICKY_SCROLL_LINES,
            crate::sticky_scroll::MAX_STICKY_SCROLL_LINES,
        );
        self.set_sidebar_width(self.sidebar_width);
        self.set_agent_dock_width(self.agent_dock_width);
        self.ui_scale = if self.ui_scale.is_finite() {
            self.ui_scale.clamp(MIN_UI_SCALE, MAX_UI_SCALE)
        } else {
            DEFAULT_UI_SCALE
        };
        self.set_terminal_height(self.terminal_height);
        self.terminal.clamp_values();
        if !Path::new(&self.terminal_shell).is_absolute() {
            self.terminal_shell.clear();
        }
        self.soft_wrap_extensions = normalize_extension_list(&self.soft_wrap_extensions);
        self.color_picker_extensions = normalize_extension_list(&self.color_picker_extensions);
        self.todo_markers = todo_markers::normalize(&self.todo_markers);
        self.speech_vocabulary = speech_vocabulary::normalize(&self.speech_vocabulary);
        self.voice_speed = self.voice_speed.clamp(MIN_VOICE_SPEED, MAX_VOICE_SPEED);
        self.remote.sanitize();
        self.local_history.clamp_values();
        self.agent_delegation.sanitize();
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

    /// Sets the agent chat tooltip title length, clamped to the supported range.
    pub const fn set_agent_tooltip_title_chars(&mut self, chars: usize) -> usize {
        self.agent_tooltip_title_chars = if chars < MIN_AGENT_TOOLTIP_TITLE_CHARS {
            MIN_AGENT_TOOLTIP_TITLE_CHARS
        } else if chars > MAX_AGENT_TOOLTIP_TITLE_CHARS {
            MAX_AGENT_TOOLTIP_TITLE_CHARS
        } else {
            chars
        };
        self.agent_tooltip_title_chars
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

    /// Sets `minimap_width`, clamping to `MIN_MINIMAP_WIDTH..=MAX_MINIMAP_WIDTH`.
    pub const fn set_minimap_width(&mut self, width: f32) -> f32 {
        self.minimap_width = if width.is_finite() {
            width.clamp(MIN_MINIMAP_WIDTH, MAX_MINIMAP_WIDTH)
        } else {
            DEFAULT_MINIMAP_WIDTH
        };
        self.minimap_width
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
        self.agent_rail_collapsed = local.agent_rail_collapsed;
        self.terminal_height = local.terminal_height;
        self.ui_scale = local.ui_scale;
    }
}

#[cfg(test)]
mod settings_docs;
#[cfg(test)]
mod tests;
