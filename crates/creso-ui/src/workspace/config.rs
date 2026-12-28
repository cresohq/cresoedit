//! Shared vs per-window config apply helpers for the workspace, including attaching bracket
//! pair colorizers to editors in line with the setting, language, large-file mode, and theme, and
//! applying `.editorconfig` indentation to open editors.

use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;

use creso_core::theme::DEFAULT_DARK;
use creso_core::{AppConfig, Document, DocumentId, FileDisplay};
use gpui_kit::base::input::VisibleStyleProvider;
use gpui_kit::component::input::TabSize;
use gpui_kit::{App, Context, Window};

use super::CresoWorkspace;
use crate::app_state;
use crate::bracket_colors::{BracketColorizer, BracketPalette};
use crate::modals::ActiveModal;
use crate::theme::ThemeCatalog;

impl CresoWorkspace {
    pub(crate) fn toggle_extension_editor_recovery(&mut self, cx: &mut Context<'_, Self>) {
        self.config.extension_editor_recovery = !self.config.extension_editor_recovery;
        super::extensions::custom_editors::rebuild(self, &HashSet::new(), cx);
        self.persist_config_async(cx);
        cx.notify();
    }

    pub(crate) fn toggle_auto_check_extension_updates(&mut self, cx: &mut Context<'_, Self>) {
        self.config.auto_check_extension_updates = !self.config.auto_check_extension_updates;
        self.persist_config_async(cx);
        cx.notify();
    }

    pub(crate) fn toggle_auto_update_agent_clis(&mut self, cx: &mut Context<'_, Self>) {
        self.config.auto_update_agent_clis = !self.config.auto_update_agent_clis;
        self.persist_switch(
            self.config.auto_update_agent_clis,
            tr!("workspace.config.automatic_agent_cli_updates_on"),
            tr!("workspace.config.automatic_agent_cli_updates_off"),
            cx,
        );
    }

    fn replace_config(&mut self, next: AppConfig, window: &Window, cx: &mut Context<'_, Self>) {
        let changed = self.config.extension_editor_recovery != next.extension_editor_recovery;
        let autosave_changed = self.config.autosave != next.autosave
            || self.config.autosave_timing != next.autosave_timing;
        self.modal.language_prompts.setting_changed(
            self.config.suggest_language_packs,
            next.suggest_language_packs,
        );
        self.config = next;
        if autosave_changed {
            self.reschedule_autosaves(window, cx);
        }
        super::extensions::settings_sync::apply(self, cx);
        if changed {
            // Existing tabs retain their original mode and any confirmed edits.
            super::extensions::custom_editors::rebuild(self, &HashSet::new(), cx);
        }
    }

    pub(crate) fn persist_config_async(&self, cx: &mut Context<'_, Self>) {
        self.apply_config_services(cx);
        app_state::update_and_persist_config(self.window_id, self.config.clone(), cx);
    }

    /// Saves a switch that was just set and says in the status bar whether it is on.
    pub(crate) fn persist_switch(
        &mut self,
        enabled: bool,
        on: &'static str,
        off: &'static str,
        cx: &mut Context<'_, Self>,
    ) {
        self.persist_config_async(cx);
        self.set_info(if enabled { on } else { off });
        cx.notify();
    }

    /// Hands this window's config to the agent panel, Local History, and extensions.
    fn apply_config_services(&self, cx: &mut Context<'_, Self>) {
        self.sync_agent_panel_config(cx);
        crate::local_history::LocalHistory::apply_settings(&self.config.local_history, cx);
        crate::whisper_recognizer::WhisperDictation::set_vocabulary(
            &self.config.speech_vocabulary,
            cx,
        );
        super::extensions::settings_sync::apply(self, cx);
    }

    /// Applies an edit that another program made to `config.toml` without writing the file
    /// back. Settings this window has changed since `previous`, such as its own panel layout,
    /// stay unless the file changed them too. `notice` names values of the file that could not be used.
    pub(crate) fn apply_external_config(
        &mut self,
        previous: &AppConfig,
        theirs: &AppConfig,
        notice: Option<&creso_core::ConfigNotice>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let next = creso_core::merge_three_way(previous, &self.config, theirs);
        if next != self.config {
            self.apply_config_changes(next, window, cx);
            self.apply_config_services(cx);
            self.apply_window_ui_scale(window, cx);
        }
        if let Some(notice) = notice {
            self.set_error(notice.message());
            cx.notify();
        }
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
        self.set_info(tr!(
            "workspace.config.file_list_labels",
            value = creso_i18n::library_text(display.display_name())
        ));
        cx.notify();
    }

    pub(crate) fn toggle_file_display(&mut self, cx: &mut Context<'_, Self>) {
        let next = match self.config.file_display {
            FileDisplay::Path => FileDisplay::Name,
            FileDisplay::Name => FileDisplay::Path,
        };
        self.set_file_display(next, cx);
    }

    /// Applies this window's shortcut style (Linux) and keybinding overrides to the whole app,
    /// together with the desktop shortcut capture that depends on the style.
    pub(crate) fn reapply_keybindings(&self, cx: &mut Context<'_, Self>) {
        app_state::reapply_keybindings(&self.config, cx);
        crate::desktop_shortcuts::apply(&self.config);
    }

    /// Turns "Capture desktop shortcuts" on or off (Linux, macOS shortcut style).
    pub(crate) fn set_capture_desktop_shortcuts(
        &mut self,
        enabled: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.capture_desktop_shortcuts == enabled {
            return;
        }
        self.config.capture_desktop_shortcuts = enabled;
        crate::desktop_shortcuts::apply(&self.config);
        self.persist_config_async(cx);
        cx.notify();
    }

    /// Switches between Ctrl and Super-as-Cmd shortcuts (Linux only; macOS ignores the value).
    pub(crate) fn set_shortcut_style(
        &mut self,
        style: creso_core::ShortcutStyle,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.shortcut_style == style {
            return;
        }
        self.config.shortcut_style = style;
        self.reapply_keybindings(cx);
        self.persist_config_async(cx);
        self.set_info(tr!(
            "workspace.config.shortcut_style",
            style = creso_i18n::library_text(style.display_name())
        ));
        cx.notify();
    }

    /// Switches the keymap preset (Default or Emacs); user key changes stay on top of it.
    pub(crate) fn set_keymap_preset(
        &mut self,
        preset: creso_core::KeymapPreset,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.keymap_preset == preset {
            return;
        }
        self.config.keymap_preset = preset;
        self.reapply_keybindings(cx);
        self.persist_config_async(cx);
        self.set_info(tr!(
            "workspace.config.keymap_preset",
            preset = creso_i18n::library_text(preset.display_name())
        ));
        cx.notify();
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
        let blame_was_enabled = self.config.git.inline_blame;
        next.preserve_window_layout(&self.config);
        self.replace_config(next, window, cx);
        self.sync_inline_blame_setting(blame_was_enabled, window, cx);
        crate::language_tools::rebuild(self, cx);
        self.apply_outline_sidebar_setting();
        self.sync_local_history_recording(true, cx);
        self.release_minimaps_when_off(cx);
        self.sync_agent_panel_config(cx);
        self.apply_window_ui_scale(window, cx);
        self.sync_all_editor_soft_wrap(window, cx);
        if show_whitespace_changed {
            self.sync_all_editor_show_whitespace(window, cx);
        }
        self.sync_all_editor_surround_selection(cx);
        self.sync_all_editor_indent_guides(window, cx);
        self.sync_all_editor_sticky_scroll(cx);
        self.sync_terminal_grid_size(window, cx);
        for id in self.editors.keys().copied() {
            self.recolor_editor_gutter(id, cx);
        }
        if color_exts_changed {
            crate::language_tools::colors::refresh(self, cx);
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

    pub(crate) fn apply_config_live(
        &mut self,
        next: AppConfig,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.apply_config_changes(next, window, cx);
        self.persist_config_async(cx);
    }

    /// Replaces this window's config with `next` and updates everything that depends on it.
    fn apply_config_changes(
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
        let blame_was_enabled = self.config.git.inline_blame;
        let auto_check_changed = next.auto_check_updates != self.config.auto_check_updates;
        self.replace_config(next, window, cx);
        self.sync_inline_blame_setting(blame_was_enabled, window, cx);
        crate::language_tools::rebuild(self, cx);
        self.apply_outline_sidebar_setting();
        self.sync_local_history_recording(true, cx);
        if auto_check_changed {
            crate::updater::set_auto_check(self.config.auto_check_updates, cx);
        }
        self.release_minimaps_when_off(cx);
        self.sync_all_editor_soft_wrap(window, cx);
        if show_whitespace_changed {
            self.sync_all_editor_show_whitespace(window, cx);
        }
        self.sync_all_editor_surround_selection(cx);
        self.sync_all_editor_indent_guides(window, cx);
        self.sync_all_editor_sticky_scroll(cx);
        self.reapply_keybindings(cx);
        self.sync_terminal_grid_size(window, cx);
        self.refresh_appearance(window, cx);
        if color_exts_changed {
            crate::language_tools::colors::refresh(self, cx);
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
    }

    /// Starts or stops recording this window's project into Local History to match the setting.
    /// `resume` re-reads the project first, for recording turned on while it was open.
    pub(crate) fn sync_local_history_recording(&mut self, resume: bool, cx: &Context<'_, Self>) {
        if !self.config.local_history.enabled {
            self.explorer.history_recording = None;
            return;
        }
        if self.explorer.history_recording.is_some() {
            return;
        }
        let (Some(root), Some(watcher)) = (self.explorer.root_path(), &self.explorer.watcher)
        else {
            return;
        };
        // Local History keeps copies of local files only.
        if creso_ssh::is_remote(root) {
            return;
        }
        let task = crate::local_history::start_recording(root, watcher.change_feed(), resume, cx);
        self.explorer.history_recording = Some(task);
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

    /// The app icon picked in the settings for the active theme, as an image of `size`.
    pub(crate) fn app_icon_image(&self, size: gpui_kit::Rems) -> Option<gpui_kit::Img> {
        crate::app_icons::resolve(&self.config.app_icon, self.active_theme_id()).map(|icon| {
            use gpui_kit::Styled as _;
            gpui_kit::img(icon.path.clone()).size(size).flex_shrink_0()
        })
    }

    pub(crate) fn refresh_appearance(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let theme_id = self.active_theme_id();
        // The committed theme, not a picker preview: the icon outside the app changes on commit.
        let icon = crate::app_icons::resolve(&self.config.app_icon, &self.config.theme_id);
        crate::dock_icon::apply(icon, cx);
        if let Some(scheme_config) = app_state::themes(cx).scheme_config(theme_id) {
            ThemeCatalog::apply_scheme_and_font(&scheme_config, theme_id, &self.config, window, cx);
        }
        for id in self.editors.keys().copied() {
            self.recolor_editor_gutter(id, cx);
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
        self.persist_switch(
            self.config.bracket_pair_colors,
            tr!("workspace.config.bracket_pair_colors_on"),
            tr!("workspace.config.bracket_pair_colors_off"),
            cx,
        );
    }
}

/// `.editorconfig` glue: resolve properties off the UI thread and apply the indentation to open
/// editors. Save rules live in `documents/save.rs`.
impl CresoWorkspace {
    /// Tab settings for the editor of `doc_id`: its `.editorconfig` over the global defaults.
    pub(in crate::workspace) fn editor_tab_size(&self, doc_id: DocumentId) -> TabSize {
        self.explorer.editorconfig.tab_size(doc_id, &self.config)
    }

    pub(crate) fn set_indent_with_tabs(&mut self, tabs: bool, cx: &mut Context<'_, Self>) {
        if self.config.indent_with_tabs != tabs {
            self.config.indent_with_tabs = tabs;
            self.sync_all_editor_indentation(cx);
            self.persist_config_async(cx);
            cx.notify();
        }
    }

    /// Re-applies indentation to every open editor whose effective value changed.
    pub(crate) fn sync_all_editor_indentation(&mut self, cx: &mut Context<'_, Self>) {
        for (&doc_id, slot) in &self.editors {
            let tab = self.editor_tab_size(doc_id);
            if self.explorer.editorconfig.mark_applied(doc_id, tab) {
                slot.state
                    .update(cx, |editor, cx| editor.set_tab_size(tab, cx));
            }
        }
    }

    /// Resolves the `.editorconfig` properties of `doc_id` off the UI thread and applies them.
    pub(in crate::workspace) fn resolve_editorconfig(
        &mut self,
        doc_id: DocumentId,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let editors = &self.editors;
        self.explorer
            .editorconfig
            .retain_open(|id| editors.contains_key(id));
        if !self.config.editorconfig {
            return;
        }
        let Some(path) = self
            .tabs
            .document(doc_id)
            .and_then(|doc| doc.path().map(Path::to_path_buf))
        else {
            self.explorer.editorconfig.forget(doc_id);
            return;
        };
        let ticket = self.explorer.editorconfig.begin_resolve();
        cx.spawn_in(window, async move |this, cx| {
            let cache = ticket.cache;
            let (path, props) = cx
                .background_executor()
                .spawn(async move {
                    let props = cache.resolve(&path);
                    (path, props)
                })
                .await;
            let _ = this.update(cx, |ws, cx| {
                let current_path = ws.tabs.document(doc_id).and_then(Document::path);
                let current = ws.config.editorconfig
                    && current_path == Some(path.as_path())
                    && ws.editors.contains_key(&doc_id);
                if current
                    && (ws.explorer.editorconfig).finish_resolve(doc_id, ticket.generation, props)
                {
                    ws.sync_all_editor_indentation(cx);
                }
            });
        })
        .detach();
    }

    fn resolve_all_editorconfig(&mut self, window: &Window, cx: &Context<'_, Self>) {
        let ids: Vec<DocumentId> = self.editors.keys().copied().collect();
        for doc_id in ids {
            self.resolve_editorconfig(doc_id, window, cx);
        }
    }

    /// Re-resolves open documents after the watcher reported a changed `.editorconfig`.
    pub(in crate::workspace) fn editorconfig_paths_changed(
        &mut self,
        changed: &creso_projects::ChangedPaths,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        if self.config.editorconfig
            && !changed.is_empty()
            && self.explorer.editorconfig.invalidate(changed)
        {
            self.resolve_all_editorconfig(window, cx);
        }
    }

    /// Applies the `editorconfig` setting live.
    pub(crate) fn apply_editorconfig_setting(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.explorer
            .editorconfig
            .set_enabled(self.config.editorconfig);
        if self.config.editorconfig {
            self.resolve_all_editorconfig(window, cx);
        } else {
            self.sync_all_editor_indentation(cx);
        }
    }

    pub(crate) fn toggle_editorconfig(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.editorconfig = !self.config.editorconfig;
        self.apply_editorconfig_setting(window, cx);
        self.persist_switch(
            self.config.editorconfig,
            tr!("workspace.config.editorconfig_on"),
            tr!("workspace.config.editorconfig_off"),
            cx,
        );
    }
}
