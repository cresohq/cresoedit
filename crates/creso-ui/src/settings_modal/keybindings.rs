use std::collections::BTreeMap;

use super::{SettingsModalState, settings_query_matches};
use crate::actions::{
    SHORTCUT_SPECS, ShortcutSpec, effective_shortcut, format_shortcut_display,
    keystroke_to_binding_string,
};
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    Context, Div, Focusable, InputPreference, InteractiveElement, IntoElement, KeyDownEvent,
    Keystroke, KeystrokeEvent, OperatingSystem, ParentElement, StatefulInteractiveElement, Styled,
    Subscription, Window, div, prelude::FluentBuilder as _, px,
};

mod conflicts;
use conflicts::{ShortcutAssignment, shortcut_conflicts};

const SHORTCUT_CATEGORIES: &[&str] = &[
    "Navigation",
    "Files & Tabs",
    "Editor",
    "View & Panels",
    "Sidebar Explorer",
];

impl CresoWorkspace {
    pub(crate) fn intercept_settings_search(cx: &mut Context<'_, Self>) -> Subscription {
        let workspace = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            let _ = workspace.update(cx, |this, cx| {
                this.capture_settings_shortcut_query(event, window, cx);
            });
        })
    }

    fn capture_settings_shortcut_query(
        &self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(ActiveModal::Settings(settings)) = &self.active_modal else {
            return;
        };
        let search = &settings.search_input;
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if settings.recording_action.is_some()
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
        if matches!(
            binding.as_str(),
            "cmd-a"
                | "cmd-c"
                | "cmd-v"
                | "cmd-x"
                | "cmd-z"
                | "cmd-shift-z"
                | "cmd-left"
                | "cmd-right"
                | "cmd-shift-left"
                | "cmd-shift-right"
                | "ctrl-a"
                | "ctrl-c"
                | "ctrl-v"
                | "ctrl-x"
                | "ctrl-z"
                | "ctrl-y"
                | "alt-left"
                | "alt-right"
                | "alt-shift-left"
                | "alt-shift-right"
        ) {
            return;
        }
        // Option can produce text on macOS. Capture it in that case only for a listed shortcut.
        if modifiers.alt
            && !modifiers.platform
            && !modifiers.control
            && keystroke.key_char.is_some()
            && !SHORTCUT_SPECS
                .iter()
                .any(|spec| effective_shortcut(spec, &self.config.keybindings) == binding)
        {
            return;
        }

        cx.stop_propagation();
        if search.read(cx).value().as_ref() != binding {
            search.update(cx, |input, cx| input.replace_all(binding, window, cx));
        }
    }

    pub(super) fn handle_settings_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let recording = match &self.active_modal {
            Some(ActiveModal::Settings(state)) => state.recording_action,
            _ => None,
        };
        let Some(action_id) = recording else {
            return;
        };

        cx.stop_propagation();

        let no_mods = !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !event.keystroke.modifiers.shift
            && !event.keystroke.modifiers.platform;
        let key_lower = event.keystroke.key.to_ascii_lowercase();

        if no_mods && key_lower == "escape" {
            if let Some(ActiveModal::Settings(state)) = &mut self.active_modal {
                state.recording_action = None;
            }
            cx.notify();
            return;
        }

        if no_mods && (key_lower == "backspace" || key_lower == "delete") {
            self.set_shortcut_override(action_id, "", window, cx);
            if let Some(ActiveModal::Settings(state)) = &mut self.active_modal {
                state.recording_action = None;
            }
            cx.notify();
            return;
        }

        if let Some(binding) = keystroke_to_binding_string(&event.keystroke) {
            self.set_shortcut_override(action_id, &binding, window, cx);
            if let Some(ActiveModal::Settings(state)) = &mut self.active_modal {
                state.recording_action = None;
            }
            cx.notify();
        }
    }

    pub(super) fn shortcut_matches_exist(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        if "shortcuts".contains(query) || "keymap".contains(query) || "binding".contains(query) {
            return true;
        }
        SHORTCUT_SPECS.iter().any(|spec| {
            let current = effective_shortcut(spec, &self.config.keybindings);
            let display = format_shortcut_display(&current).to_ascii_lowercase();
            settings_query_matches(
                query,
                &[
                    spec.label,
                    spec.category,
                    current.as_str(),
                    display.as_str(),
                    "shortcut",
                ],
            )
        })
    }

    pub(super) fn render_settings_shortcuts_tab(
        &self,
        settings: &SettingsModalState,
        query: &str,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let has_overrides = !self.config.keybindings.is_empty();
        let conflicts =
            effective_shortcut_conflicts(&self.config.keybindings, cx.platform_info().os);

        let mut top_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_shrink_0();

        if has_overrides {
            top_bar = top_bar.child(Self::render_step_button(
                "settings-shortcuts-reset-all",
                "Reset all",
                cx,
                |this, _, cx| this.reset_all_shortcuts(cx),
            ));
        }

        let mut list = div().flex().flex_col().gap_3();

        let mut any_match = false;
        for &category in SHORTCUT_CATEGORIES {
            let matching: Vec<(usize, &ShortcutSpec)> = SHORTCUT_SPECS
                .iter()
                .enumerate()
                .filter(|(_, spec)| spec.category == category)
                .filter(|(_, spec)| {
                    if query.is_empty() {
                        return true;
                    }
                    let current = effective_shortcut(spec, &self.config.keybindings);
                    let display = format_shortcut_display(&current).to_ascii_lowercase();
                    settings_query_matches(
                        query,
                        &[
                            spec.label,
                            spec.category,
                            current.as_str(),
                            display.as_str(),
                            "shortcut",
                            "shortcuts",
                        ],
                    )
                })
                .collect();

            if matching.is_empty() {
                continue;
            }
            any_match = true;

            let mut section = div().flex().flex_col().gap_1p5().child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(category.to_ascii_uppercase()),
            );

            for (spec_idx, spec) in matching {
                section = section.child(self.render_shortcut_row(
                    spec_idx,
                    spec,
                    settings.recording_action == Some(spec.id),
                    conflicts.get(spec.id).map_or(&[], Vec::as_slice),
                    cx,
                ));
            }
            list = list.child(section);
        }

        if !any_match {
            list = list.child(
                div()
                    .px_2()
                    .py_3()
                    .text_xs()
                    .text_color(muted)
                    .child("No shortcuts match your search."),
            );
        }

        let hint = if settings.recording_action.is_some() {
            "Recording: press keys · Backspace to unbind · Esc to cancel"
        } else {
            "Click a shortcut badge to record a new key combination."
        };

        let mut root = div().flex().flex_col().gap_2();
        if has_overrides {
            root = root.child(top_bar);
        }
        root.child(div().text_xs().text_color(muted).child(hint))
            .child(list)
    }

    fn render_shortcut_row(
        &self,
        index: usize,
        spec: &ShortcutSpec,
        is_recording: bool,
        conflicts: &[&str],
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let row_bg = theme.sidebar;
        let primary_text = theme.foreground;
        let muted_text = theme.muted_foreground;
        let badge_bg = if is_recording {
            theme.primary
        } else {
            theme.secondary
        };
        let badge_text = if is_recording {
            theme.primary_foreground
        } else {
            theme.secondary_foreground
        };
        let badge_hover = if is_recording {
            theme.primary
        } else {
            theme.secondary_hover
        };

        let is_custom = self.config.keybindings.contains_key(spec.id);
        let current = effective_shortcut(spec, &self.config.keybindings);
        let badge_label = if is_recording {
            String::from("Press keys…")
        } else {
            format_shortcut_display(&current)
        };
        let action_id = spec.id;

        div()
            .id(("shortcut-row", index))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(row_bg)
            .child(Self::render_shortcut_label(
                spec.label, is_custom, conflicts, cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .when(is_custom, |row| {
                        row.child(
                            div()
                                .id(("shortcut-reset", index))
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_xs()
                                .text_color(muted_text)
                                .hover(move |s| s.text_color(primary_text))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.reset_shortcut_override(action_id, cx);
                                }))
                                .child("↺"),
                        )
                    })
                    .child(
                        div()
                            .id(("shortcut-bind", index))
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(badge_bg)
                            .text_color(badge_text)
                            .border_1()
                            .border_color(if is_recording {
                                theme.primary
                            } else {
                                theme.border
                            })
                            .hover(move |s| s.bg(badge_hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.begin_recording_shortcut(action_id, window, cx);
                            }))
                            .child(badge_label),
                    ),
            )
    }

    fn render_shortcut_label(
        label: &'static str,
        is_custom: bool,
        conflicts: &[&str],
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .min_w(px(0.0))
            .child(div().text_xs().text_color(theme.foreground).child(label))
            .when(is_custom, |row| {
                row.child(div().text_xs().text_color(theme.primary).child("Custom"))
            })
            .when(!conflicts.is_empty(), |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(theme.warning)
                        .child(format!("Conflicts with {}", conflicts.join(", "))),
                )
            })
    }
}

fn effective_shortcut_conflicts(
    overrides: &BTreeMap<String, String>,
    os: OperatingSystem,
) -> BTreeMap<&'static str, Vec<&'static str>> {
    let assignments: Vec<_> = SHORTCUT_SPECS
        .iter()
        .filter_map(|spec| {
            let keys = effective_shortcut(spec, overrides)
                .split_whitespace()
                .map(|key| Keystroke::parse_with_os(key, os).map(|key| key.unparse(os)))
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            Some(ShortcutAssignment {
                id: spec.id,
                label: spec.label,
                contexts: spec.contexts,
                keys,
            })
        })
        .collect();
    shortcut_conflicts(&assignments)
}

#[cfg(test)]
mod tests {
    use super::{OperatingSystem, effective_shortcut_conflicts};
    use std::collections::BTreeMap;

    #[test]
    fn configured_overrides_are_compared_to_active_defaults_after_parsing() {
        let mut overrides = BTreeMap::new();
        assert!(effective_shortcut_conflicts(&overrides, OperatingSystem::Mac).is_empty());

        overrides.insert(
            String::from("format_document"),
            String::from("  shift-secondary-s  "),
        );
        let conflicts = effective_shortcut_conflicts(&overrides, OperatingSystem::Mac);
        assert_eq!(
            conflicts.get("format_document").map(Vec::as_slice),
            Some(["Save File As"].as_slice())
        );
        assert_eq!(
            conflicts.get("save_file_as").map(Vec::as_slice),
            Some(["Format Document"].as_slice())
        );

        overrides.insert(String::from("save_file_as"), String::new());
        assert!(effective_shortcut_conflicts(&overrides, OperatingSystem::Mac).is_empty());
    }
}
