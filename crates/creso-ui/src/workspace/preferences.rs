use super::CresoWorkspace;
use creso_ui_shared::localized_input::LocalizedPlaceholder as _;

use crate::actions::{
    ImageToolbarBottom, ImageToolbarTop, ShowLocalHistory, TogglePreviewTabs, ToggleTabCloseButton,
    ToggleTabIcons,
};
use crate::app_state;
use crate::icon_pack_registry::{BUILTIN, IconPackRegistry};
use crate::language_addons::LanguageAddons;
use crate::modals::ActiveModal;
use crate::settings_modal::{SettingsCategory, SettingsModalState, ShortcutLookup, SkillSettings};
use crate::theme::pack_directory;
use creso_core::{
    AppConfig, Document, DocumentId, ImageToolbarPosition, LanguageId, language_addons::AddonSpec,
};
use creso_kit::component::input::{EditorState, InputEvent, InputState};
use creso_kit::component::native_menu::NativeMenu;
use creso_kit::{AppContext, Context, Entity, Pixels, Point, Window};
use std::path::{Path, PathBuf};
use tracing::warn;

impl CresoWorkspace {
    pub(super) fn load_icon_packs(window: &Window, cx: &Context<'_, Self>) {
        cx.spawn_in(window, async |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async {
                    IconPackRegistry::load_user_packs(&pack_directory("icon-packs"), BUILTIN)
                })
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
                        ws.set_error(tr!("workspace.preferences.could_not_load_icon_packs", err));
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
        let previous_syntax = if doc.allows_syntax_highlighting() {
            self.editor_syntax_key(previous_language)
        } else {
            LanguageId::PlainText.syntax_key()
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
        crate::language_tools::path_changed(self, doc_id, cx);
        super::merge_conflicts::sync_listed(self, window, cx);
    }

    pub(super) fn editor_syntax_key(&self, language: LanguageId) -> &'static str {
        if !self.language_installed(language) {
            return LanguageId::PlainText.syntax_key();
        }
        language.syntax_key()
    }

    pub(super) fn editor_syntax_key_for_doc(&self, doc: &Document) -> &'static str {
        if !doc.allows_syntax_highlighting() {
            return LanguageId::PlainText.syntax_key();
        }
        self.editor_syntax_key(doc.language())
    }

    pub(crate) fn language_installed(&self, language: LanguageId) -> bool {
        AddonSpec::for_language(language)
            .is_none_or(|spec| self.installed_languages.contains_key(spec.id))
    }

    pub(super) fn sync_language_addons(&mut self, cx: &mut Context<'_, Self>) {
        let installed = cx.global::<LanguageAddons>().installed();
        if self.installed_languages != installed {
            let previous = std::mem::replace(&mut self.installed_languages, installed);
            self.modal
                .language_prompts
                .hide_removed(&previous, &self.installed_languages);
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

    /// Shows the Settings page `category`. An open Settings window stays open: it may hold edits
    /// that are not saved.
    pub(crate) fn open_settings_at(
        &mut self,
        category: SettingsCategory,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.modal.settings().is_none() {
            self.open_settings_modal(window, cx);
        }
        self.set_settings_category(category, window, cx);
    }

    pub(crate) fn open_settings_modal(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.cancel_theme_preview(window, cx);
        // Settings → Speech lists which Whisper models are on disk.
        drop(crate::speech_models::SpeechModels::ensure_probed(cx));
        let initial_exts = self.config.format_soft_wrap_extensions();
        let wrap_extensions_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("md, txt")
                .default_value(initial_exts)
        });
        let initial_color_exts = self.config.format_color_picker_extensions();
        let color_picker_extensions_input = cx.new(|cx| {
            InputState::new(window, cx)
                .localized_placeholder(
                    || tr!("workspace.preferences.all_files_e_g_json_css"),
                    window,
                    cx,
                )
                .default_value(initial_color_exts)
        });
        let (remote_port_input, remote_public_url_input, mut subs) =
            self.build_remote_settings_inputs(window, cx);
        let (search_input, search_sub) = crate::settings_modal::search_input(window, cx);
        let (todo_markers_input, todo_sub) =
            crate::todo_explorer::settings::markers_input(self, window, cx);
        let (speech_vocabulary_input, vocabulary_sub) = self.speech_vocabulary_input(window, cx);

        let wrap_sub = cx.subscribe_in(
            &wrap_extensions_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                    let raw = state.read(cx).value().to_string();
                    this.config.soft_wrap_extensions = AppConfig::parse_extension_list(&raw);
                    this.sync_all_editor_soft_wrap(window, cx);
                    this.persist_config_async(cx);
                    cx.notify();
                }
            },
        );
        let color_ext_sub = cx.subscribe_in(
            &color_picker_extensions_input,
            window,
            |this, state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                    let raw = state.read(cx).value().to_string();
                    let next = AppConfig::parse_extension_list(&raw);
                    if this.config.color_picker_extensions != next {
                        this.config.color_picker_extensions = next;
                        crate::language_tools::colors::refresh(this, cx);
                        this.persist_config_async(cx);
                        cx.notify();
                    }
                }
            },
        );
        let shortcut_search_sub = Self::intercept_settings_search(cx);
        subs.extend([
            wrap_sub,
            color_ext_sub,
            todo_sub,
            vocabulary_sub,
            search_sub,
            shortcut_search_sub,
        ]);

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        self.modal.active = Some(ActiveModal::Settings(Box::new(SettingsModalState {
            category: SettingsCategory::default(),
            focus_handle,
            search_input,
            wrap_extensions_input,
            color_picker_extensions_input,
            todo_markers_input,
            speech_vocabulary_input,
            remote_port_input,
            remote_public_url_input,
            account_code_form: None,
            api_key_form: None,
            ollama_form: None,
            custom_servers: crate::settings_modal::CustomServerSettings::default(),
            skills: SkillSettings::default(),
            mcp_servers: crate::settings_modal::McpServerSettings::default(),
            role_editor: None,
            recording_shortcut: None,
            shortcut_lookup: ShortcutLookup::default(),
            expanded_providers: std::collections::HashSet::new(),
            search_scope: None,
            show_icon_choices: false,
            show_modified: false,
            local_history_usage: crate::local_history::LocalHistoryUsage::default(),
            remote_firewall: crate::settings_modal::RemoteFirewallState::default(),
            remote_saved_folders: crate::settings_modal::SavedProjectFolders::default(),
            environments: None,
            profiles: None,
            extensions: None,
            pilot: None,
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
        let search = if let Some(state) = self.modal.settings_mut() {
            state.category = category;
            state.recording_shortcut = None;
            state.shortcut_lookup = ShortcutLookup::default();
            state.search_scope = None;
            state.show_modified = false;
            Some(state.search_input.clone())
        } else {
            None
        };
        if let Some(search) = search {
            search.update(cx, |input, cx| input.set_value("", window, cx));
        }
        crate::settings_modal::page_opened(self, category, window, cx);
        cx.notify();
    }

    pub(crate) fn toggle_snippets(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.snippets = !self.config.snippets;
        if !self.config.snippets {
            self.explorer.snippets.borrow_mut().invalidate();
        }
        self.persist_switch(
            self.config.snippets,
            tr!("workspace.preferences.snippets_in_completion_on"),
            tr!("workspace.preferences.snippets_in_completion_off"),
            cx,
        );
    }

    pub(crate) fn toggle_symbol_navigation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.symbol_navigation = !self.config.symbol_navigation;
        self.apply_symbol_navigation_setting(window, cx);
        self.persist_switch(
            self.config.symbol_navigation,
            tr!("workspace.preferences.symbol_search_go_to_definition_on"),
            tr!("workspace.preferences.symbol_search_go_to_definition_off"),
            cx,
        );
    }

    pub(crate) fn toggle_symbol_completions(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.config.symbol_navigation {
            self.set_info(tr!(
                "workspace.preferences.project_symbols_in_completions_need"
            ));
            cx.notify();
            return;
        }
        self.config.symbol_completions = !self.config.symbol_completions;
        self.persist_switch(
            self.config.symbol_completions,
            tr!("workspace.preferences.project_symbols_in_completions_on"),
            tr!("workspace.preferences.project_symbols_in_completions_off"),
            cx,
        );
    }

    pub(crate) fn toggle_confirm_delete(&mut self, cx: &mut Context<'_, Self>) {
        self.config.confirm_delete = !self.config.confirm_delete;
        if !self.config.confirm_delete {
            self.modal.pending_delete.clear();
        }
        self.persist_switch(
            self.config.confirm_delete,
            tr!("workspace.preferences.confirm_file_deletion_on"),
            tr!("workspace.preferences.confirm_file_deletion_off"),
            cx,
        );
    }

    pub(crate) fn toggle_auto_check_updates(&mut self, cx: &mut Context<'_, Self>) {
        self.config.auto_check_updates = !self.config.auto_check_updates;
        self.persist_config_async(cx);
        crate::updater::set_auto_check(self.config.auto_check_updates, cx);
        self.set_info(if self.config.auto_check_updates {
            tr!("workspace.preferences.automatic_update_checks_on")
        } else {
            tr!("workspace.preferences.automatic_update_checks_off")
        });
        cx.notify();
    }

    /// The Settings modal's "Open config.toml in editor" button: closes the modal, then opens
    /// the file as the active tab (leaving the fullscreen AI workspace).
    pub(crate) fn open_settings_file_from_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.dismiss_modal(window, cx);
        self.open_settings_file(window, cx);
    }

    /// Opens `config.toml` as the active tab, writing the current settings first when the file
    /// does not exist yet.
    pub(crate) fn open_settings_file(&self, window: &Window, cx: &Context<'_, Self>) {
        let snapshot = self.config.clone();
        let prepare = move || {
            let path = AppConfig::default_config_path();
            #[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
            if !path.exists() {
                snapshot.save_to(&path)?;
            }
            Ok::<PathBuf, creso_core::CoreError>(path)
        };
        let opened = tr!("workspace.preferences.opened_config_toml_save_to_apply");
        super::support_file::open("config.toml", opened, prepare, window, cx);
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

    pub(crate) fn set_tab_size(&mut self, size: usize, cx: &mut Context<'_, Self>) {
        self.config.tab_size = size.clamp(1, 16);
        self.sync_all_editor_indentation(cx);
        self.persist_config_with_info(
            tr!(
                "workspace.preferences.tab_size",
                tab_size = self.config.tab_size
            ),
            cx,
        );
    }

    pub(crate) fn set_image_toolbar_position(
        &mut self,
        position: ImageToolbarPosition,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.image_toolbar_position = position;
        self.persist_config_with_info(
            tr!(
                "workspace.preferences.preview_toolbar",
                position = creso_i18n::library_text(position.display_name())
            ),
            cx,
        );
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
                tr!("workspace.preferences.toolbar_top"),
                toolbar == ImageToolbarPosition::Top,
                Box::new(ImageToolbarTop),
            )
            .menu_with_check(
                tr!("workspace.preferences.toolbar_bottom"),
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
        self.set_path_menu_targets(
            path.map_or_else(Vec::new, |p| vec![p.to_path_buf()]),
            path.map(Path::to_path_buf),
        );
        let mut menu = NativeMenu::new();
        if path.is_some() {
            let (history_label, history_off) =
                crate::local_history::menu_entry(self.config.local_history.enabled);
            menu = super::path_clipboard::add_path_items(menu)
                .separator()
                .menu_with_disabled(history_label, history_off, Box::new(ShowLocalHistory));
            if let Some(path) = path {
                menu = super::custom_editor::menu::add_open_with(self, path, menu);
                menu = super::extensions::command_menus::add_tab_commands(self, menu, path);
            }
            menu = menu.separator();
        }
        menu.menu_with_check(
            tr!("workspace.preferences.show_tab_icons"),
            self.config.show_tab_icons,
            Box::new(ToggleTabIcons),
        )
        .menu_with_check(
            tr!("workspace.preferences.show_close_button"),
            self.config.show_tab_close_button,
            Box::new(ToggleTabCloseButton),
        )
        .menu_with_check(
            tr!("workspace.preferences.preview_tabs"),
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
        self.persist_switch(
            self.config.preview_tabs,
            tr!("workspace.preferences.preview_tabs_on"),
            tr!("workspace.preferences.preview_tabs_off"),
            cx,
        );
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
        self.persist_config_with_info(
            tr!(
                "workspace.preferences.interface_zoom",
                scale = format_args!("{:.0}", scale * 100.0)
            ),
            cx,
        );
    }

    pub(crate) fn reset_ui_scale(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let scale = self.config.reset_ui_scale();
        crate::ui_scale::apply(scale, window, cx);
        self.sync_terminal_grid_size(window, cx);
        self.persist_config_with_info(tr!("workspace.preferences.interface_zoom_reset_to_100"), cx);
    }

    /// Applies the `symbol_navigation` preference live: clears index/caches when turned off,
    /// or kicks off background indexing and refreshes open-editor symbols when turned on.
    pub(crate) fn apply_symbol_navigation_setting(
        &mut self,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        if !self.config.symbol_navigation {
            self.symbols.task = None;
            self.symbols.dirty = false;
            self.symbols.pending_paths.clear();
            self.symbols.pending_pick = None;
            if let Ok(mut guard) = self.symbols.index.write() {
                *guard = creso_projects::SymbolIndex::default();
            }
            for slot in self.editors.values_mut() {
                slot.cached_symbols = std::sync::Arc::from([]);
            }
            return;
        }
        self.queue_symbol_index(cx);
        let doc_ids: Vec<DocumentId> = self.editors.keys().copied().collect();
        for doc_id in doc_ids {
            if let Some(slot) = self.editors.get(&doc_id)
                && slot.state.read(cx).text().len() <= creso_core::MAX_SYMBOL_NAVIGATION_BYTES
            {
                let text = slot.state.read(cx).text().clone();
                self.schedule_editor_analysis(doc_id, text, std::time::Duration::ZERO, window, cx);
            }
        }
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
        self.persist_switch(
            self.config.indent_guides,
            tr!("workspace.preferences.indent_guides_on"),
            tr!("workspace.preferences.indent_guides_off"),
            cx,
        );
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
