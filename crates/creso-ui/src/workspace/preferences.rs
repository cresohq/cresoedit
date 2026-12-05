use super::CresoWorkspace;

use crate::actions::{
    CopyAbsolutePath, CopyRelativePath, ImageToolbarBottom, ImageToolbarTop, SHORTCUT_SPECS,
    ShowLocalHistory, TogglePreviewTabs, ToggleTabCloseButton, ToggleTabIcons,
    format_shortcut_display,
};
use crate::app_state;
use crate::icon_pack_registry::IconPackRegistry;
use crate::language_addons::LanguageAddons;
use crate::modals::ActiveModal;
use crate::settings_modal::{SettingsCategory, SettingsModalState, SkillSettings};
use crate::theme::pack_directory;
use creso_core::sticky_scroll::{MAX_STICKY_SCROLL_LINES, MIN_STICKY_SCROLL_LINES};
use creso_core::{
    AppConfig, Document, DocumentId, ImageToolbarPosition, LanguageId, language_addons::AddonSpec,
};
use gpui_kit::component::input::{EditorState, InputEvent, InputState, TabSize};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{AppContext, Context, Entity, Pixels, Point, Window};
use std::path::{Path, PathBuf};
use tracing::warn;

impl CresoWorkspace {
    pub(super) fn load_icon_packs(window: &Window, cx: &Context<'_, Self>) {
        cx.spawn_in(window, async |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async { IconPackRegistry::load_user_packs(&pack_directory("icon-packs")) })
                .await;
            match loaded {
                Ok(packs) => {
                    let _ = this.update(cx, |ws, cx| {
                        ws.icon_packs = std::sync::Arc::new(packs);
                        cx.notify();
                    });
                }
                Err(err) => {
                    warn!(?err, "Could not load user icon packs");
                    let _ = this.update(cx, |ws, cx| {
                        ws.set_error(format!("Could not load icon packs: {err}"));
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn effective_soft_wrap_for_doc(&self, doc_id: DocumentId) -> bool {
        self.tabs
            .document(doc_id)
            .map_or(self.config.soft_wrap, |doc| {
                !doc.exceeds_syntax_highlight_limits()
                    && self.config.effective_soft_wrap(doc.path(), doc.language())
            })
    }

    /// Re-applies path-dependent editor settings (syntax, soft wrap, `.editorconfig`).
    pub(super) fn sync_editor_path_settings(
        &mut self,
        doc_id: DocumentId,
        previous_language: LanguageId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let (Some(doc), Some(slot)) = (self.tabs.document(doc_id), self.editors.get(&doc_id))
        else {
            return;
        };
        let syntax = self.editor_syntax_key_for_doc(doc);
        let previous_syntax = if doc.exceeds_syntax_highlight_limits() {
            LanguageId::PlainText.syntax_key()
        } else {
            self.editor_syntax_key(previous_language)
        };
        let wrap = self.effective_soft_wrap_for_doc(doc_id);
        slot.soft_wrap.set(wrap);
        slot.state.update(cx, |editor, cx| {
            // GPUI rebuilds the highlighter even when given the same syntax key.
            if syntax != previous_syntax {
                editor.set_highlighter(syntax, cx);
            }
            editor.set_soft_wrap(wrap, window, cx);
        });
        self.sync_bracket_colors(doc_id, cx);
        self.apply_sticky_scroll(doc_id, cx);
        self.resolve_editorconfig(doc_id, window, cx);
    }

    pub(super) fn editor_syntax_key(&self, language: LanguageId) -> &'static str {
        if !self.language_installed(language) {
            return LanguageId::PlainText.syntax_key();
        }
        language.syntax_key()
    }

    pub(super) fn editor_syntax_key_for_doc(&self, doc: &Document) -> &'static str {
        if doc.exceeds_syntax_highlight_limits() {
            return LanguageId::PlainText.syntax_key();
        }
        self.editor_syntax_key(doc.language())
    }

    pub(super) fn language_installed(&self, language: LanguageId) -> bool {
        AddonSpec::for_language(language)
            .is_none_or(|spec| self.installed_languages.contains_key(spec.id))
    }

    pub(super) fn sync_language_addons(&mut self, cx: &mut Context<'_, Self>) {
        let installed = cx.global::<LanguageAddons>().installed();
        if self.installed_languages != installed {
            let previous = std::mem::replace(&mut self.installed_languages, installed);
            for doc in self.tabs.documents() {
                let language = doc.language();
                if let Some(spec) = AddonSpec::for_language(language)
                    && previous.get(spec.id) != self.installed_languages.get(spec.id)
                    && let Some(slot) = self.editors.get(&doc.id())
                {
                    let syntax = self.editor_syntax_key_for_doc(doc);
                    slot.state.update(cx, |editor, cx| {
                        editor.set_highlighter(syntax, cx);
                    });
                }
            }
        }
        cx.notify();
    }

    pub(super) fn sync_all_editor_soft_wrap(
        &self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        for (&doc_id, slot) in &self.editors {
            let wrap = self.effective_soft_wrap_for_doc(doc_id);
            slot.soft_wrap.set(wrap);
            slot.state
                .update(cx, |ed, cx| ed.set_soft_wrap(wrap, window, cx));
        }
    }

    /// Applies the global show-whitespace setting to every open editor.
    pub(super) fn sync_all_editor_show_whitespace(
        &self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let show = self.config.show_whitespace;
        for slot in self.editors.values() {
            slot.state
                .update(cx, |ed, cx| ed.set_show_whitespaces(show, window, cx));
        }
    }

    /// Tab settings for the editor of `doc_id`: its `.editorconfig` over the global tab size.
    pub(super) fn editor_tab_size(&self, doc_id: DocumentId) -> TabSize {
        let enabled = self.config.editorconfig;
        (self.explorer.editorconfig).tab_size(enabled, doc_id, self.config.tab_size)
    }

    /// Re-applies indentation to every open editor whose effective value changed.
    pub(crate) fn sync_all_editor_indentation(&mut self, cx: &mut Context<'_, Self>) {
        for (&doc_id, slot) in &self.editors {
            let enabled = self.config.editorconfig;
            let tab = (self.explorer.editorconfig).tab_size(enabled, doc_id, self.config.tab_size);
            if self.explorer.editorconfig.mark_applied(doc_id, tab) {
                slot.state
                    .update(cx, |editor, cx| editor.set_tab_size(tab, cx));
            }
        }
    }

    /// Resolves the `.editorconfig` properties of `doc_id` off the UI thread and applies them.
    pub(super) fn resolve_editorconfig(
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
    pub(super) fn editorconfig_paths_changed(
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

    pub(crate) fn open_settings_modal(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.cancel_theme_preview(window, cx);
        let initial_exts = self.config.format_soft_wrap_extensions();
        let wrap_extensions_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("md, txt")
                .default_value(initial_exts)
        });
        let initial_color_exts = self.config.format_color_picker_extensions();
        let color_picker_extensions_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("All files (e.g. json, css)")
                .default_value(initial_color_exts)
        });
        let (remote_port_input, remote_public_url_input, mut subs) =
            self.build_remote_settings_inputs(window, cx);
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings…"));

        let wrap_sub = cx.subscribe_in(
            &wrap_extensions_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                    let raw = state.read(cx).value().to_string();
                    this.config.soft_wrap_extensions = AppConfig::parse_soft_wrap_extensions(&raw);
                    this.sync_all_editor_soft_wrap(window, cx);
                    this.persist_config_async(cx);
                    cx.notify();
                }
            },
        );
        let color_ext_sub = cx.subscribe_in(
            &color_picker_extensions_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                    let raw = state.read(cx).value().to_string();
                    let next = AppConfig::parse_extension_list(&raw);
                    if this.config.color_picker_extensions != next {
                        this.config.color_picker_extensions = next;
                        this.refresh_all_color_previews(window, cx);
                        this.persist_config_async(cx);
                        cx.notify();
                    }
                }
            },
        );
        let search_sub = cx.subscribe_in(
            &search_input,
            window,
            |_this, _, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        let shortcut_search_sub = Self::intercept_settings_search(cx);
        subs.extend([wrap_sub, color_ext_sub, search_sub, shortcut_search_sub]);

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        self.modal.active = Some(ActiveModal::Settings(Box::new(SettingsModalState {
            category: SettingsCategory::default(),
            focus_handle,
            search_input,
            wrap_extensions_input,
            color_picker_extensions_input,
            remote_port_input,
            remote_public_url_input,
            skills: SkillSettings::default(),
            recording_action: None,
            _subscriptions: subs,
        })));
        cx.notify();
    }

    pub(crate) fn set_settings_category(
        &mut self,
        category: SettingsCategory,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let search = if let Some(ActiveModal::Settings(state)) = &mut self.modal.active {
            state.category = category;
            state.recording_action = None;
            Some(state.search_input.clone())
        } else {
            None
        };
        if let Some(search) = search {
            search.update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }

    pub(crate) fn begin_recording_shortcut(
        &mut self,
        action_id: &'static str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(ActiveModal::Settings(state)) = &mut self.modal.active {
            state.recording_action = Some(action_id);
            state.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn set_shortcut_override(
        &mut self,
        action_id: &'static str,
        binding: &str,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let default_key = SHORTCUT_SPECS
            .iter()
            .find(|spec| spec.id == action_id)
            .map_or("", |spec| spec.default_key);

        if binding == default_key {
            self.config.keybindings.remove(action_id);
        } else {
            self.config
                .keybindings
                .insert(action_id.to_owned(), binding.to_owned());
        }
        self.reapply_keybindings(cx);
        self.persist_config_async(cx);
        let display = format_shortcut_display(binding);
        self.set_info(format!("Shortcut updated: {display}"));
        cx.notify();
    }

    pub(crate) fn reset_shortcut_override(
        &mut self,
        action_id: &'static str,
        cx: &mut Context<'_, Self>,
    ) {
        if self.config.keybindings.remove(action_id).is_some() {
            self.reapply_keybindings(cx);
            self.persist_config_async(cx);
            self.set_info("Shortcut reset to default");
            cx.notify();
        }
    }

    pub(crate) fn reset_all_shortcuts(&mut self, cx: &mut Context<'_, Self>) {
        if !self.config.keybindings.is_empty() {
            self.config.keybindings.clear();
            self.reapply_keybindings(cx);
            self.persist_config_async(cx);
            self.set_info("All shortcuts reset to defaults");
            cx.notify();
        }
    }

    pub(crate) fn toggle_symbol_navigation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.symbol_navigation = !self.config.symbol_navigation;
        self.apply_symbol_navigation_setting(window, cx);
        self.persist_config_async(cx);
        self.set_info(if self.config.symbol_navigation {
            "Symbol search & Go to Definition: On"
        } else {
            "Symbol search & Go to Definition: Off"
        });
        cx.notify();
    }

    pub(crate) fn toggle_editorconfig(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.editorconfig = !self.config.editorconfig;
        self.apply_editorconfig_setting(window, cx);
        self.persist_config_async(cx);
        self.set_info(if self.config.editorconfig {
            "EditorConfig: On"
        } else {
            "EditorConfig: Off"
        });
        cx.notify();
    }

    pub(crate) fn toggle_confirm_delete(&mut self, cx: &mut Context<'_, Self>) {
        self.config.confirm_delete = !self.config.confirm_delete;
        if !self.config.confirm_delete {
            self.modal.pending_delete.clear();
        }
        self.persist_config_async(cx);
        self.set_info(if self.config.confirm_delete {
            "Confirm file deletion: On"
        } else {
            "Confirm file deletion: Off"
        });
        cx.notify();
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn toggle_auto_check_updates(&mut self, cx: &mut Context<'_, Self>) {
        self.config.auto_check_updates = !self.config.auto_check_updates;
        self.persist_config_async(cx);
        self.set_info(if self.config.auto_check_updates {
            "Automatic update checks: On"
        } else {
            "Automatic update checks: Off"
        });
        cx.notify();
    }

    pub(crate) fn open_settings_file(&self, window: &Window, cx: &Context<'_, Self>) {
        let config_path = AppConfig::default_config_path();
        let snapshot = self.config.clone();
        cx.spawn_in(window, async move |this, cx| {
            let ensure_res = cx
                .background_executor()
                .spawn(
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "runs on the background executor"
                    )]
                    async move {
                        if !config_path.exists() {
                            snapshot.save_to(&config_path)?;
                        }
                        Ok::<PathBuf, creso_core::CoreError>(config_path)
                    },
                )
                .await;

            let _ = this.update_in(cx, |ws, window, cx| match ensure_res {
                Ok(path) => {
                    ws.git.active_diff = None;
                    ws.open_paths_async(vec![path], window, cx);
                    ws.set_info("Opened config.toml (save to apply changes)");
                    cx.notify();
                }
                Err(err) => {
                    ws.set_error(format!("Could not open config.toml: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn commit_theme(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(is_dark) = app_state::themes(cx)
            .get(&id)
            .map(|entry| entry.config.mode.is_dark())
        else {
            return;
        };
        if is_dark {
            self.config.last_dark_theme.clone_from(&id);
        } else {
            self.config.last_light_theme.clone_from(&id);
        }
        self.config.theme_id = id;
        self.refresh_appearance(window, cx);
        self.persist_config_async(cx);
    }

    /// Gives the editor of `doc_id` sticky scroll when the setting is on and the file is not over
    /// the large-file limits; removes it otherwise.
    pub(super) fn apply_sticky_scroll(&self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };
        let enabled = self.config.sticky_scroll
            && self
                .tabs
                .document(doc_id)
                .is_some_and(|doc| !doc.exceeds_syntax_highlight_limits());
        let wanted = enabled.then_some(self.config.sticky_scroll_max_lines);
        let current = slot
            .state
            .read(cx)
            .sticky_scroll()
            .map(gpui_kit::base::input::StickyScroll::max_lines);
        if current != wanted {
            slot.state.update(cx, |editor, cx| {
                editor.set_sticky_scroll(wanted.map(crate::sticky_scroll::sticky_scroll), cx);
            });
        }
    }

    pub(super) fn sync_all_editor_sticky_scroll(&self, cx: &mut Context<'_, Self>) {
        let doc_ids: Vec<DocumentId> = self.editors.keys().copied().collect();
        for doc_id in doc_ids {
            self.apply_sticky_scroll(doc_id, cx);
        }
    }

    pub(crate) fn toggle_sticky_scroll(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.sticky_scroll = !self.config.sticky_scroll;
        self.sync_all_editor_sticky_scroll(cx);
        self.persist_config_async(cx);
        self.set_info(if self.config.sticky_scroll {
            "Sticky scroll: On"
        } else {
            "Sticky scroll: Off"
        });
        cx.notify();
    }

    pub(crate) fn adjust_sticky_scroll_max_lines(
        &mut self,
        delta: isize,
        cx: &mut Context<'_, Self>,
    ) {
        let lines = self
            .config
            .sticky_scroll_max_lines
            .saturating_add_signed(delta)
            .clamp(MIN_STICKY_SCROLL_LINES, MAX_STICKY_SCROLL_LINES);
        if lines == self.config.sticky_scroll_max_lines {
            return;
        }
        self.config.sticky_scroll_max_lines = lines;
        self.sync_all_editor_sticky_scroll(cx);
        self.persist_config_async(cx);
        self.set_info(format!("Sticky scroll max lines: {lines}"));
        cx.notify();
    }

    pub(crate) fn set_tab_size(&mut self, size: usize, cx: &mut Context<'_, Self>) {
        self.config.tab_size = size.clamp(1, 16);
        self.sync_all_editor_indentation(cx);
        self.persist_config_async(cx);
        self.set_info(format!("Tab size: {}", self.config.tab_size));
        cx.notify();
    }

    pub(crate) fn set_image_toolbar_position(
        &mut self,
        position: ImageToolbarPosition,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.image_toolbar_position = position;
        self.persist_config_async(cx);
        self.set_info(format!("Image toolbar: {}", position.display_name()));
        cx.notify();
    }

    pub(crate) fn open_image_toolbar_context_menu(
        &self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let toolbar = self.config.image_toolbar_position;
        NativeMenu::new()
            .menu_with_check(
                "Toolbar Top",
                toolbar == ImageToolbarPosition::Top,
                Box::new(ImageToolbarTop),
            )
            .menu_with_check(
                "Toolbar Bottom",
                toolbar == ImageToolbarPosition::Bottom,
                Box::new(ImageToolbarBottom),
            )
            .show(position, window, cx);
    }

    /// Shows a native right-click menu on an editor tab for path copy and tab-bar display settings.
    pub(crate) fn open_tab_context_menu(
        &mut self,
        path: Option<&Path>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.set_path_copy_targets(path.map_or_else(Vec::new, |p| vec![p.to_path_buf()]));
        let mut menu = NativeMenu::new();
        if path.is_some() {
            menu = menu
                .menu("Copy Path", Box::new(CopyAbsolutePath))
                .menu("Copy Relative Path", Box::new(CopyRelativePath))
                .separator()
                .menu("Local History…", Box::new(ShowLocalHistory))
                .separator();
        }
        menu.menu_with_check(
            "Show Tab Icons",
            self.config.show_tab_icons,
            Box::new(ToggleTabIcons),
        )
        .menu_with_check(
            "Show Close Button",
            self.config.show_tab_close_button,
            Box::new(ToggleTabCloseButton),
        )
        .menu_with_check(
            "Preview Tabs",
            self.config.preview_tabs,
            Box::new(TogglePreviewTabs),
        )
        .show(position, window, cx);
    }

    pub(crate) fn toggle_tab_icons(&mut self, cx: &mut Context<'_, Self>) {
        self.config.show_tab_icons = !self.config.show_tab_icons;
        self.persist_config_async(cx);
        cx.notify();
    }

    pub(crate) fn toggle_tab_close_button(&mut self, cx: &mut Context<'_, Self>) {
        self.config.show_tab_close_button = !self.config.show_tab_close_button;
        self.persist_config_async(cx);
        cx.notify();
    }

    pub(crate) fn toggle_tab_bar_new_button(&mut self, cx: &mut Context<'_, Self>) {
        self.config.show_tab_bar_new_button = !self.config.show_tab_bar_new_button;
        self.persist_config_async(cx);
        cx.notify();
    }

    pub(crate) fn toggle_preview_tabs(&mut self, cx: &mut Context<'_, Self>) {
        self.config.preview_tabs = !self.config.preview_tabs;
        if !self.config.preview_tabs {
            // Keep currently browsed files instead of leaving a dangling ephemeral preview.
            let mut pinned_any = false;
            for pane_id in self.layout.all_pane_ids() {
                if let Some(preview_id) = self.layout.pane(pane_id).and_then(|pane| pane.preview)
                    && self
                        .layout
                        .pane_mut(pane_id)
                        .is_some_and(|pane| pane.pin_preview(preview_id))
                {
                    pinned_any = true;
                }
            }
            if pinned_any {
                self.save_active_project_session(cx);
            }
        }
        self.persist_config_async(cx);
        self.set_info(if self.config.preview_tabs {
            "Preview tabs: On"
        } else {
            "Preview tabs: Off"
        });
        cx.notify();
    }

    pub(crate) fn adjust_ui_scale(
        &mut self,
        delta: f32,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let scale = self.config.adjust_ui_scale(delta);
        crate::ui_scale::apply(scale, window, cx);
        self.sync_terminal_grid_size(window, cx);
        self.persist_config_async(cx);
        self.set_info(format!("Interface zoom: {:.0}%", scale * 100.0));
        cx.notify();
    }

    pub(crate) fn reset_ui_scale(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let scale = self.config.reset_ui_scale();
        crate::ui_scale::apply(scale, window, cx);
        self.sync_terminal_grid_size(window, cx);
        self.persist_config_async(cx);
        self.set_info("Interface zoom reset to 100%");
        cx.notify();
    }

    // --- Editor line movement (`Option+Up` / `Option+Down`) ---

    // --- Indent guides ---

    /// Applies the indent guide setting to a newly created editor and, when
    /// the guides are on, detects the file's indentation width.
    pub(super) fn init_editor_indent_guides(
        &self,
        doc_id: DocumentId,
        state: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let enabled = self.config.indent_guides;
        state.update(cx, |editor, cx| {
            editor.set_indent_guides(enabled, window, cx);
        });
        if enabled {
            Self::detect_editor_indent_width(doc_id, state, cx);
        }
    }

    /// Turns indent guides on or off in every editor and persists the choice.
    pub(crate) fn toggle_indent_guides(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.indent_guides = !self.config.indent_guides;
        self.sync_all_editor_indent_guides(window, cx);
        self.persist_config_async(cx);
        self.set_info(if self.config.indent_guides {
            "Indent guides: On"
        } else {
            "Indent guides: Off"
        });
        cx.notify();
    }

    /// Applies the indent guide setting to every open editor.
    ///
    /// Re-detects each file's indentation width when the guides are on, so a
    /// file opened while they were off gets the right width.
    pub(super) fn sync_all_editor_indent_guides(
        &self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let enabled = self.config.indent_guides;
        for (&doc_id, slot) in &self.editors {
            let state = slot.state.clone();
            let changed = state.update(cx, |editor, cx| {
                let changed = editor.indent_guides_enabled() != enabled;
                if changed {
                    editor.set_indent_guides(enabled, window, cx);
                }
                changed
            });
            if enabled && changed {
                Self::detect_editor_indent_width(doc_id, &state, cx);
            }
        }
    }

    /// Detects the indentation width of the editor's text off the UI thread
    /// and hands it to the editor's guides.
    fn detect_editor_indent_width(
        doc_id: DocumentId,
        state: &Entity<EditorState>,
        cx: &Context<'_, Self>,
    ) {
        // O(1): ropes share their chunks.
        let rope = state.read(cx).text().clone();
        let detection = cx
            .background_executor()
            .spawn(async move { creso_core::detect_rope_indent_width(&rope) });
        cx.spawn(async move |this, cx| {
            let width = detection.await;
            this.update(cx, |workspace, cx| {
                if let Some(slot) = workspace.editors.get(&doc_id) {
                    slot.state
                        .update(cx, |editor, cx| editor.set_indent_guide_size(width, cx));
                }
            })
            .ok();
        })
        .detach();
    }
}
