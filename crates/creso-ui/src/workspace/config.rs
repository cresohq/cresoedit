//! Shared vs per-window config apply helpers for the workspace, including attaching bracket
//! pair colorizers to editors in line with the setting, language, large-file mode, and theme.

use std::rc::Rc;

use creso_core::theme::DEFAULT_DARK;
use creso_core::{AppConfig, DocumentId, FileDisplay};
use gpui_kit::base::input::VisibleStyleProvider;
use gpui_kit::{App, Context, Window};

use super::CresoWorkspace;
use crate::app_state;
use crate::bracket_colors::{BracketColorizer, BracketPalette};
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
        let brackets_changed = next.bracket_pair_colors != self.config.bracket_pair_colors;
        let editorconfig_changed = next.editorconfig != self.config.editorconfig;
        next.preserve_window_layout(&self.config);
        self.config = next;
        self.release_minimaps_when_off(cx);
        self.sync_agent_panel_config(cx);
        self.apply_window_ui_scale(window, cx);
        self.sync_all_editor_soft_wrap(window, cx);
        if show_whitespace_changed {
            self.sync_all_editor_show_whitespace(window, cx);
        }
        self.sync_all_editor_indent_guides(window, cx);
        self.sync_all_editor_sticky_scroll(cx);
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
        if brackets_changed {
            self.sync_all_bracket_colors(cx);
        }
        // Another window may have switched the shared theme.
        self.refresh_bracket_palette(cx);
        if editorconfig_changed {
            self.apply_editorconfig_setting(window, cx);
        }
        self.sync_all_editor_indentation(cx);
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
        let brackets_changed = next.bracket_pair_colors != self.config.bracket_pair_colors;
        let editorconfig_changed = next.editorconfig != self.config.editorconfig;
        self.config = next;
        self.release_minimaps_when_off(cx);
        self.sync_all_editor_soft_wrap(window, cx);
        if show_whitespace_changed {
            self.sync_all_editor_show_whitespace(window, cx);
        }
        self.sync_all_editor_indent_guides(window, cx);
        self.sync_all_editor_sticky_scroll(cx);
        self.reapply_keybindings(cx);
        self.sync_terminal_grid_size(window, cx);
        self.refresh_appearance(window, cx);
        if color_exts_changed {
            self.refresh_all_color_previews(window, cx);
        }
        if symbol_nav_changed {
            self.apply_symbol_navigation_setting(window, cx);
        }
        if brackets_changed {
            self.sync_all_bracket_colors(cx);
        }
        if editorconfig_changed {
            self.apply_editorconfig_setting(window, cx);
        }
        self.sync_all_editor_indentation(cx);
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
        self.refresh_bracket_palette(cx);
        cx.notify();
    }
}

// Bracket pair colors.
impl CresoWorkspace {
    fn bracket_palette(&self, cx: &Context<'_, Self>) -> Rc<BracketPalette> {
        let ansi = app_state::themes(cx)
            .get(self.active_theme_id())
            .map_or(&DEFAULT_DARK.ansi, |scheme| &scheme.ansi);
        Rc::new(BracketPalette::from_ansi(ansi))
    }

    /// Attaches, replaces, or removes the colorizer of one editor. Costs nothing while the
    /// setting is off and no colorizer is attached.
    pub(super) fn sync_bracket_colors(&self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };
        let current = slot.bracket_colors.take();
        let had_colorizer = current.is_some();
        let language = self
            .tabs
            .document(doc_id)
            .filter(|doc| self.config.bracket_pair_colors && !doc.exceeds_syntax_highlight_limits())
            .map(creso_core::Document::language);
        let Some(language) = language else {
            if current.is_some() {
                slot.state
                    .update(cx, |editor, cx| editor.set_visible_style_provider(None, cx));
            }
            return;
        };
        if let Some(existing) = current.filter(|c| c.language() == language) {
            slot.bracket_colors.set(Some(existing));
            return;
        }
        let text_len = slot.state.read(cx).text().len();
        let colorizer =
            BracketColorizer::new(language, self.bracket_palette(cx), text_len).map(Rc::new);
        if colorizer.is_none() && !had_colorizer {
            // A language without bracket colors and nothing to detach: no notify.
            return;
        }
        let provider = colorizer.clone().map(|c| c as Rc<dyn VisibleStyleProvider>);
        slot.state.update(cx, |editor, cx| {
            editor.set_visible_style_provider(provider, cx);
        });
        slot.bracket_colors.set(colorizer);
    }

    /// Forgets the bracket depths of an editor whose whole text was replaced without edit
    /// events (reload from disk, project-wide replace), and re-checks large-file mode.
    pub(super) fn reset_bracket_colors(&self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        self.sync_bracket_colors(doc_id, cx);
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };
        if let Some(colorizer) = slot.bracket_colors.take() {
            colorizer.edited(0, slot.state.read(cx).text().len());
            slot.bracket_colors.set(Some(colorizer));
        }
    }

    /// Applies the bracket pair colors setting to every open editor.
    pub(crate) fn sync_all_bracket_colors(&self, cx: &mut Context<'_, Self>) {
        let ids: Vec<DocumentId> = self.editors.keys().copied().collect();
        for id in ids {
            self.sync_bracket_colors(id, cx);
        }
    }

    /// Recolors attached colorizers after a theme change; editors whose colors stay the same
    /// are not notified.
    pub(super) fn refresh_bracket_palette(&self, cx: &mut Context<'_, Self>) {
        if !self.config.bracket_pair_colors {
            return;
        }
        let palette = self.bracket_palette(cx);
        for slot in self.editors.values() {
            let Some(colorizer) = slot.bracket_colors.take() else {
                continue;
            };
            if colorizer.set_palette(palette.clone()) {
                slot.state.update(cx, |_, cx| cx.notify());
            }
            slot.bracket_colors.set(Some(colorizer));
        }
    }

    pub(crate) fn toggle_bracket_pair_colors(&mut self, cx: &mut Context<'_, Self>) {
        self.config.bracket_pair_colors = !self.config.bracket_pair_colors;
        self.sync_all_bracket_colors(cx);
        self.persist_config_async(cx);
        self.set_info(if self.config.bracket_pair_colors {
            "Bracket pair colors: On"
        } else {
            "Bracket pair colors: Off"
        });
        cx.notify();
    }
}
