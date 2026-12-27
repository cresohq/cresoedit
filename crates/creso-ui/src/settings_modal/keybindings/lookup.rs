//! Explicit shortcut lookup. Recording for a search never edits the keymap.

use std::collections::BTreeSet;

use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    App, Context, Div, Keymap, Keystroke, ParentElement, SharedString, Styled, div,
    prelude::FluentBuilder as _,
};

use super::SettingsModalState;
use crate::actions::{
    KeyStyle, RunExtensionCommand, SHORTCUT_SPECS, format_shortcut_display,
    keystroke_to_binding_string, same_binding,
};
use crate::modals::ActiveModal;
use crate::workspace::CresoWorkspace;

#[derive(Default)]
pub(crate) enum ShortcutLookup {
    #[default]
    Idle,
    Listening,
    Found {
        binding: String,
        fixed: Vec<SharedString>,
    },
}

impl ShortcutLookup {
    pub(crate) const fn active(&self) -> bool {
        !matches!(self, Self::Idle)
    }

    /// Only listen for a single key. Esc also leaves the results without closing Settings.
    pub(super) fn intercept(&mut self, key: &Keystroke, cx: &App) -> bool {
        self.capture(key, || fixed_actions(&cx.key_bindings().borrow(), key))
    }

    fn capture(&mut self, key: &Keystroke, fixed: impl FnOnce() -> Vec<SharedString>) -> bool {
        if !self.active() {
            return false;
        }
        if key.is_modifier_key() {
            return matches!(self, Self::Listening);
        }
        let binding = keystroke_to_binding_string(key);
        if binding.as_deref() == Some("escape") {
            *self = Self::Idle;
            return true;
        }
        if !matches!(self, Self::Listening) {
            return false;
        }
        if let Some(binding) = binding {
            *self = Self::Found {
                binding,
                fixed: fixed(),
            };
        }
        true
    }

    /// A plain key such as P must not match ⌘P, nor an action's name. Include the first
    /// stroke of a chord so its prefix is never reported as available.
    pub(super) fn matches(&self, keys: &[String], style: KeyStyle) -> bool {
        let Self::Found { binding, .. } = self else {
            return false;
        };
        keys.iter().any(|key| {
            key.split_whitespace()
                .next()
                .is_some_and(|first| same_binding(first, binding, style))
        })
    }

    pub(super) fn results(&self, list: Div, editable: bool, cx: &App) -> Div {
        let Self::Found { fixed, .. } = self else {
            return list;
        };
        let muted = cx.theme().muted_foreground;
        if fixed.is_empty() && !editable {
            return div()
                .text_sm()
                .text_color(muted)
                .child(tr!("settings.lookup.this_shortcut_is_available_in"));
        }
        list.when(!fixed.is_empty(), |list| {
            list.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(tr!("settings.lookup.built_in_actions_read_only")),
                    )
                    .children(fixed.iter().map(|label| {
                        div()
                            .px_2p5()
                            .py_1p5()
                            .rounded_md()
                            .bg(cx.theme().sidebar)
                            .text_xs()
                            .child(label.clone())
                    })),
            )
        })
    }
}

/// Include bindings like Copy and Undo that aren't part of the customizable catalog. Read
/// the live map once per capture so platform-specific and disabled keys follow the app.
fn fixed_actions(map: &Keymap, key: &Keystroke) -> Vec<SharedString> {
    let mut names = BTreeSet::new();
    for binding in map.bindings() {
        if binding
            .match_keystrokes(std::slice::from_ref(key))
            .is_none()
        {
            continue;
        }
        let action = binding.action();
        if action.as_any().is::<RunExtensionCommand>()
            || SHORTCUT_SPECS
                .iter()
                .any(|spec| (spec.build_action)().partial_eq(action))
            || !map
                .bindings_for_action(action)
                .any(|live| std::ptr::eq(live, binding))
        {
            continue;
        }
        names.insert(action.name());
    }
    names.into_iter().map(action_label).collect()
}

fn action_label(name: &str) -> SharedString {
    let name = name.rsplit("::").next().unwrap_or(name);
    let mut label = String::new();
    let mut previous_lowercase = false;
    for ch in name.chars() {
        if previous_lowercase && ch.is_ascii_uppercase() {
            label.push(' ');
        }
        label.push(ch);
        previous_lowercase = ch.is_ascii_lowercase();
    }
    label.into()
}

/// Replaces the text input during lookup, preserving its value until the user returns.
pub(in crate::settings_modal) fn lookup_controls(
    settings: &SettingsModalState,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let lookup = &settings.shortcut_lookup;
    let listening = matches!(lookup, ShortcutLookup::Listening);
    let mut controls = div().flex().items_center().gap_2().flex_shrink_0();
    if let ShortcutLookup::Found { binding, .. } = lookup {
        controls = controls.child(div().text_sm().child(format_shortcut_display(binding)));
    }
    controls
        .child(CresoWorkspace::render_pill_choice(
            "shortcut-lookup-record",
            if listening {
                tr!("settings.lookup.cancel_esc")
            } else {
                tr!("settings.lookup.record_keys")
            },
            listening,
            cx,
            move |ws, window, cx| {
                if let Some(ActiveModal::Settings(state)) = &mut ws.modal.active {
                    state.recording_shortcut = None;
                    state.shortcut_lookup = if listening {
                        ShortcutLookup::Idle
                    } else {
                        ShortcutLookup::Listening
                    };
                    state.focus_handle.focus(window, cx);
                    cx.notify();
                }
            },
        ))
        .when(matches!(lookup, ShortcutLookup::Found { .. }), |controls| {
            controls.child(CresoWorkspace::render_step_button(
                "shortcut-lookup-clear",
                tr!("settings.lookup.clear"),
                cx,
                |ws, _, cx| {
                    if let Some(ActiveModal::Settings(state)) = &mut ws.modal.active {
                        state.recording_shortcut = None;
                        state.shortcut_lookup = ShortcutLookup::Idle;
                        cx.notify();
                    }
                },
            ))
        })
}

#[cfg(test)]
mod tests;
