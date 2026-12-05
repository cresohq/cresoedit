//! Shared vs per-window config apply helpers for the workspace.

use creso_core::{AppConfig, FileDisplay};
use gpui_kit::{App, Context, Window};

use super::CresoWorkspace;
use crate::app_state;
use crate::modals::ActiveModal;
use crate::theme::ThemeCatalog;

impl CresoWorkspace {
    pub(crate) fn persist_config_async(&self, cx: &mut Context<'_, Self>) {
        self.sync_agent_panel_config(cx);
        app_state::update_and_persist_config(self.window_id, self.config.clone(), cx);
    }

    /// Applies this workspace's UI zoom to its window only (see [`crate::ui_scale`]).
    ///
    /// Must not touch the global GPUI `Theme::font_size`, which every window shares.
    pub(crate) fn apply_window_ui_scale(&self, window: &mut Window, cx: &mut App) {
        crate::ui_scale::apply(self.config.ui_scale, window, cx);
    }

    pub(crate) fn set_file_display(&mut self, display: FileDisplay, cx: &mut Context<'_, Self>) {
        self.config.file_display = display;
        self.persist_config_async(cx);
        self.set_info(format!("File list labels: {}", display.display_name()));
        cx.notify();
    }

    pub(crate) fn toggle_file_display(&mut self, cx: &mut Context<'_, Self>) {
        let next = match self.config.file_display {
            FileDisplay::Path => FileDisplay::Name,
            FileDisplay::Name => FileDisplay::Path,
        };
        self.set_file_display(next, cx);
    }

    pub(super) fn reapply_keybindings(&self, cx: &mut Context<'_, Self>) {
        app_state::reapply_keybindings(&self.config.keybindings, cx);
    }

    pub(crate) fn sync_shared_config(
        &mut self,
        mut next: AppConfig,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        // Keep this window's panel layout and UI zoom local while adopting shared
        // preferences (theme, fonts, keybindings, …) from a sibling's config persist.
        let explorer_ignore_changed =
            next.explorer_respect_gitignore != self.config.explorer_respect_gitignore;
        let color_exts_changed =
            next.color_picker_extensions != self.config.color_picker_extensions;
        let symbol_nav_changed = next.symbol_navigation != self.config.symbol_navigation;
        let show_whitespace_changed = next.show_whitespace != self.config.show_whitespace;
        next.preserve_window_layout(&self.config);
        self.config = next;
        self.sync_agent_panel_config(cx);
        self.apply_window_ui_scale(window, cx);
        self.sync_all_editor_soft_wrap(window, cx);
        if show_whitespace_changed {
            self.sync_all_editor_show_whitespace(window, cx);
        }
        self.sync_all_editor_indent_guides(window, cx);
        self.sync_terminal_grid_size(window, cx);
        for id in self.editors.keys().copied() {
            self.recompute_editor_gutter_in_memory(id, cx);
        }
        if color_exts_changed {
            self.refresh_all_color_previews(window, cx);
        }
        if symbol_nav_changed {
            self.apply_symbol_navigation_setting(window, cx);
        }
        if explorer_ignore_changed {
            self.refresh_explorer_ignore_rules(cx);
        }
        cx.notify();
    }

    pub(super) fn apply_config_live(
        &mut self,
        next: AppConfig,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let explorer_ignore_changed =
            next.explorer_respect_gitignore != self.config.explorer_respect_gitignore;
        let color_exts_changed =
            next.color_picker_extensions != self.config.color_picker_extensions;
        let symbol_nav_changed = next.symbol_navigation != self.config.symbol_navigation;
        let show_whitespace_changed = next.show_whitespace != self.config.show_whitespace;
        self.config = next;
        self.sync_all_editor_soft_wrap(window, cx);
        if show_whitespace_changed {
            self.sync_all_editor_show_whitespace(window, cx);
        }
        self.sync_all_editor_indent_guides(window, cx);
        self.reapply_keybindings(cx);
        self.sync_terminal_grid_size(window, cx);
        self.refresh_appearance(window, cx);
        if color_exts_changed {
            self.refresh_all_color_previews(window, cx);
        }
        if symbol_nav_changed {
            self.apply_symbol_navigation_setting(window, cx);
        }
        if explorer_ignore_changed {
            self.refresh_explorer_ignore_rules(cx);
        }
        self.persist_config_async(cx);
    }

    pub(crate) fn active_theme_id(&self) -> &str {
        if let Some(ActiveModal::ThemePicker {
            selected: Some(id), ..
        }) = &self.modal.active
        {
            return id;
        }
        &self.config.theme_id
    }

    pub(crate) fn refresh_appearance(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(scheme_config) = app_state::themes(cx).scheme_config(self.active_theme_id()) {
            ThemeCatalog::apply_scheme_and_font(&scheme_config, &self.config, window, cx);
        }
        for id in self.editors.keys().copied() {
            self.recompute_editor_gutter_in_memory(id, cx);
        }
        cx.notify();
    }
}
