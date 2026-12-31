//! Layout and panel dimension helpers for [`AppConfig`].

use super::{
    AppConfig, DEFAULT_AGENT_DOCK_WIDTH, DEFAULT_MINIMAP_WIDTH, DEFAULT_SIDEBAR_WIDTH,
    DEFAULT_TERMINAL_HEIGHT, MAX_AGENT_DOCK_WIDTH, MAX_MINIMAP_WIDTH, MAX_SIDEBAR_WIDTH,
    MAX_TERMINAL_HEIGHT, MIN_AGENT_DOCK_WIDTH, MIN_MINIMAP_WIDTH, MIN_SIDEBAR_WIDTH,
    MIN_TERMINAL_HEIGHT, SidebarPosition,
};

impl AppConfig {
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

    /// Keeps the chat list readable and scales its width with the interface font.
    pub const fn set_agent_rail_width(&mut self, width: f32) -> f32 {
        self.agent_rail_width = if width.is_finite() {
            width.clamp(12.0, 30.0)
        } else {
            16.0
        };
        self.agent_rail_width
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
        self.agent_fullscreen_start = local.agent_fullscreen_start;
        self.agent_rail_collapsed = local.agent_rail_collapsed;
        self.agent_rail_width = local.agent_rail_width;
        self.terminal_height = local.terminal_height;
        self.ui_scale = local.ui_scale;
    }
}
