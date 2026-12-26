use super::controls::button_group;
use super::{SettingsModalState, settings_query_matches};
use crate::actions::{
    KeyStyle, SHORTCUT_SPECS, ShortcutSpec, effective_keys, keystroke_to_binding_string,
    resolve_binding, same_binding,
};
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Context, Div, Focusable, InputPreference, KeystrokeEvent, ParentElement, Styled, Subscription,
    Window, div,
};

mod capture_row;
mod conflicts;
mod edit;
mod extension_rows;
mod lookup;
mod preset_row;
mod recording;
mod row;
mod search_capture;
mod style_row;
use conflicts::effective_shortcut_conflicts;
use creso_core::{KeymapPreset, ShortcutStyle};
pub(crate) use lookup::ShortcutLookup;
pub(super) use lookup::lookup_controls;
pub(crate) use recording::ShortcutRecording;
use recording::{KeySlot, RecordOutcome, RecordingIntercept, ShortcutId, intercept_recording};
use search_capture::{is_text_field_command, shortcut_matches};
use style_row::{StyleSection, style_section};

const SHORTCUT_CATEGORIES: &[creso_i18n::Key] = &[
    tr_key!("shortcuts.category.navigation"),
    tr_key!("shortcuts.category.files_tabs"),
    tr_key!("shortcuts.category.editor"),
    crate::actions::CURSOR_MOVEMENT,
    tr_key!("shortcuts.category.view_panels"),
    tr_key!("shortcuts.category.sidebar_explorer"),
];

/// Whether a built-in shortcut or an extension command has `binding` among its keys.
fn is_listed_key(overrides: &creso_core::KeyOverrides, binding: &str) -> bool {
    let style = KeyStyle::current();
    let listed = |keys: Vec<String>| keys.iter().any(|key| same_binding(key, binding, style));
    SHORTCUT_SPECS
        .iter()
        .any(|spec| listed(effective_keys(spec, overrides)))
        || crate::actions::extension_keys::current()
            .iter()
            .any(|shortcut| listed(shortcut.effective_keys(overrides)))
}

/// The key of the row `id` that records the next key press, if any.
fn recording_slot(settings: &SettingsModalState, id: &ShortcutId) -> Option<KeySlot> {
    settings
        .recording_shortcut
        .as_ref()
        .filter(|recording| recording.action_id == *id)
        .map(|recording| recording.slot)
}

/// The Shortcut style and Keymap preset rows above the list, in one column.
fn setting_rows(style_row: Option<Div>, preset_row: Option<Div>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .children(style_row)
        .children(preset_row)
}

impl CresoWorkspace {
    pub(crate) fn intercept_settings_search(cx: &mut Context<'_, Self>) -> Subscription {
        let workspace = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            let _ = workspace.update(cx, |this, cx| {
                if this.capture_settings_shortcut_recording(event, window, cx) {
                    return;
                }
                if let Some(ActiveModal::Settings(settings)) = &mut this.modal.active
                    && settings.shortcut_lookup.active()
                    && settings.focus_handle.is_rendered(window)
                    && settings.shortcut_lookup.intercept(&event.keystroke, cx)
                {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                this.capture_settings_shortcut_query(event, window, cx);
            });
        })
    }

    fn capture_settings_shortcut_recording(
        &mut self,
        event: &KeystrokeEvent,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(ActiveModal::Settings(settings)) = &self.modal.active else {
            return false;
        };
        let Some(recording) = settings.recording_shortcut.as_ref() else {
            return false;
        };
        let RecordingIntercept::Capture(outcome) = intercept_recording(
            Some(recording),
            settings.focus_handle.is_rendered(window),
            &event.keystroke,
            keystroke_to_binding_string,
        ) else {
            return false;
        };
        let action_id = recording.action_id.clone();

        cx.stop_propagation();
        match outcome {
            RecordOutcome::Wait => {}
            RecordOutcome::Cancel => edit::stop_recording(self, cx),
            RecordOutcome::Edit(edit) => edit::edit_keys(self, &action_id, edit, cx),
        }
        true
    }

    fn capture_settings_shortcut_query(
        &self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(ActiveModal::Settings(settings)) = &self.modal.active else {
            return;
        };
        let search = &settings.search_input;
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if settings.recording_shortcut.is_some()
            || !search.read(cx).focus_handle(cx).is_focused(window)
            || matches!(event.input_preference, InputPreference::CharacterInput)
            || !(modifiers.platform || modifiers.control || modifiers.alt || modifiers.function)
        {
            return;
        }

        let Some(binding) = keystroke_to_binding_string(keystroke) else {
            return;
        };
        // Keep the usual clipboard, undo, and caret commands available in the search field.
        if is_text_field_command(&binding, KeyStyle::current()) {
            return;
        }
        // Option can produce text on macOS. Capture it in that case only for a listed shortcut.
        if modifiers.alt
            && !modifiers.platform
            && !modifiers.control
            && keystroke.key_char.is_some()
            && !is_listed_key(&self.config.keybindings, &binding)
        {
            return;
        }

        cx.stop_propagation();
        // Search by the keystrokes that are really bound (`super-s`, not `cmd-s`, when Super
        // stands for Cmd).
        let binding = resolve_binding(&binding, KeyStyle::current());
        if search.read(cx).value().as_ref() != binding {
            search.update(cx, |input, cx| input.replace_all(binding, window, cx));
        }
    }

    pub(super) fn render_settings_shortcuts_tab(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let query = if settings_query_matches(query, &["keymap", "binding"]) {
            ""
        } else {
            query
        };
        let muted = cx.theme().muted_foreground;
        let lookup = &settings.shortcut_lookup;
        if matches!(lookup, ShortcutLookup::Listening) {
            return Some(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(tr!("settings.keybindings.press_a_key_combination_to_find")),
            );
        }
        let (list, any_match) = self.shortcut_list(settings, query, cx);
        if lookup.active() {
            return Some(lookup.results(list, any_match, cx));
        }

        let style_row = self.render_shortcut_style_row(query, cx);
        let preset_row = self.render_keymap_preset_row(query, cx);
        if !any_match {
            return (style_row.is_some() || preset_row.is_some())
                .then(|| setting_rows(style_row, preset_row));
        }

        let hint = if settings.recording_shortcut.is_some() {
            tr!("settings.keybindings.recording_press_keys_backspace_or")
        } else {
            tr!("settings.keybindings.click_a_key_to_record_it")
        };

        let mut root = setting_rows(style_row, preset_row);
        if !self.config.keybindings.is_empty() {
            root = root.child(div().flex().child(Self::render_step_button(
                "settings-shortcuts-reset-all",
                tr!("settings.keybindings.reset_all"),
                cx,
                |this, _, cx| edit::reset_all(this, cx),
            )));
        }
        Some(
            root.child(div().text_xs().text_color(muted).child(hint))
                .child(list),
        )
    }

    fn shortcut_list(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> (Div, bool) {
        let muted = cx.theme().muted_foreground;
        let lookup = &settings.shortcut_lookup;
        let style = KeyStyle::current();
        let conflicts = effective_shortcut_conflicts(&self.config.keybindings, style);
        let mut list = div().flex().flex_col().gap_3();
        let mut any_match = false;
        for &category in SHORTCUT_CATEGORIES {
            let label = if category == tr_key!("shortcuts.category.sidebar_explorer") {
                tr!("settings.keybindings.explorer")
            } else {
                category.text()
            };
            let matching: Vec<(usize, &ShortcutSpec)> = SHORTCUT_SPECS
                .iter()
                .enumerate()
                .filter(|(_, spec)| spec.category == category && spec.is_available(&self.config))
                .filter(|(_, spec)| {
                    if lookup.active() {
                        return lookup
                            .matches(&effective_keys(spec, &self.config.keybindings), style);
                    }
                    query.is_empty()
                        || shortcut_matches(
                            spec,
                            label,
                            &effective_keys(spec, &self.config.keybindings),
                            style,
                            query,
                        )
                })
                .collect();

            if matching.is_empty() {
                continue;
            }
            any_match = true;

            let mut section = div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(div().text_xs().text_color(muted).child(label));

            for (spec_idx, spec) in matching {
                let recording = recording_slot(settings, &ShortcutId::BuiltIn(spec.id));
                section = section.child(row::render_shortcut_row(
                    row::ShortcutRow::built_in(
                        self,
                        spec_idx,
                        spec,
                        recording,
                        conflicts.get(spec.id).map_or(&[], Vec::as_slice),
                    ),
                    cx,
                ));
            }
            list = list.child(section);
        }
        let extension_sections = extension_rows::extension_sections(self, query, settings, cx);
        any_match |= !extension_sections.is_empty();
        (list.children(extension_sections), any_match)
    }

    /// The choice between Ctrl shortcuts and the macOS layout on the Super key (with the Mac
    /// keyboard help under the macOS style), or `None` when the platform or the search hides it.
    pub(super) fn render_shortcut_style_row(
        &self,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Option<Div> {
        let current = self.config.shortcut_style;
        let section = style_section(query, !cfg!(any(target_os = "macos", windows)), current);
        if section == StyleSection::Hidden {
            return None;
        }
        let pill = |id, style: ShortcutStyle| {
            Self::render_pill_choice(
                id,
                creso_i18n::library_text(style.display_name()),
                current == style,
                cx,
                move |this, _, cx| this.set_shortcut_style(style, cx),
            )
        };
        let style_row = self.render_setting_row(
            tr!("settings.keybindings.shortcut_style"),
            tr!("settings.keybindings.use_the_usual_linux_shortcuts_on"),
            button_group()
                .child(pill("settings-shortcut-style-linux", ShortcutStyle::Linux))
                .child(pill("settings-shortcut-style-macos", ShortcutStyle::Macos)),
            cx,
        );
        if section != StyleSection::StyleWithMacHelp {
            return Some(style_row);
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(style_row)
                .children(capture_row::render_mac_keyboard_help(self, cx)),
        )
    }

    /// The Keymap preset choice, or `None` when the search hides it.
    fn render_keymap_preset_row(&self, query: &str, cx: &Context<'_, Self>) -> Option<Div> {
        if !preset_row::preset_row_visible(query) {
            return None;
        }
        let current = self.config.keymap_preset;
        let pill = |id, preset: KeymapPreset| {
            Self::render_pill_choice(
                id,
                creso_i18n::library_text(preset.display_name()),
                current == preset,
                cx,
                move |this, _, cx| this.set_keymap_preset(preset, cx),
            )
        };
        Some(
            self.render_setting_row(
                tr!("settings.keybindings.keymap_preset"),
                tr!("settings.keybindings.emacs_adds_c_f_c_b"),
                button_group()
                    .child(pill(
                        "settings-keymap-preset-default",
                        KeymapPreset::Default,
                    ))
                    .child(pill("settings-keymap-preset-emacs", KeymapPreset::Emacs)),
                cx,
            ),
        )
    }
}
