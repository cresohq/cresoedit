//! Shared vs per-window config apply helpers for the workspace.

use creso_core::AppConfig;
use gpui_kit::{Context, Window, px};

use super::{BASE_REM_SIZE_PX, CresoWorkspace};
use crate::app_state;
use crate::modals::ActiveModal;
use crate::theme::ThemeCatalog;

impl CresoWorkspace {
    pub(crate) fn persist_config_async(&self, cx: &mut Context<'_, Self>) {
        app_state::update_and_persist_config(self.window_id, self.config.clone(), cx);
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
        // Keep this window's panel layout local while adopting shared preferences
        // (theme, fonts, keybindings, …) from a sibling's config persist.
        next.preserve_window_layout(&self.config);
        self.config = next;
        window.set_rem_size(px(BASE_REM_SIZE_PX * self.config.ui_scale));
        self.sync_all_editor_soft_wrap(window, cx);
        self.sync_terminal_grid_size(window);
        for id in self.editors.keys().copied() {
            self.recompute_editor_gutter_in_memory(id, cx);
        }
        cx.notify();
    }

    pub(super) fn apply_config_live(
        &mut self,
        next: AppConfig,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.config = next;
        self.sync_all_editor_soft_wrap(window, cx);
        self.reapply_keybindings(cx);
        self.sync_terminal_grid_size(window);
        self.refresh_appearance(window, cx);
        self.persist_config_async(cx);
    }

    pub(crate) fn active_theme_id(&self) -> &str {
        if let Some(ActiveModal::ThemePicker {
            selected: Some(id), ..
        }) = &self.active_modal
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
