//! One row of Settings → Shortcuts: the action, a badge per key (click to record it again, ×
//! to remove it), "+" for a further key, and ↺ back to the defaults.

use creso_kit::component::ActiveTheme;
use creso_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px,
};

use super::conflicts::KeyConflict;
use super::edit;
use super::recording::{KeySlot, ShortcutId};
use crate::actions::{KeyEdit, ShortcutSpec, effective_keys, format_shortcut_display};
use crate::workspace::CresoWorkspace;

/// "⌘P conflicts with Quick Open / Switch Tab", one part per conflicting key.
pub(super) fn conflict_text(conflicts: &[KeyConflict]) -> String {
    conflicts
        .iter()
        .map(|conflict| {
            tr!(
                "settings.keybindings.conflicts_with",
                shortcut_display = format_shortcut_display(&conflict.key),
                with = conflict.with
            )
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// What a row shows: built-in shortcuts and extension commands alike.
pub(super) struct ShortcutRow<'a> {
    /// Element id of the row.
    pub(super) index: usize,
    pub(super) id: ShortcutId,
    pub(super) label: SharedString,
    pub(super) keys: Vec<String>,
    /// Whether the user changed the keys.
    pub(super) is_custom: bool,
    pub(super) recording: Option<KeySlot>,
    pub(super) conflicts: &'a [KeyConflict],
}

impl ShortcutRow<'_> {
    /// The row of a built-in shortcut.
    pub(super) fn built_in<'a>(
        ws: &CresoWorkspace,
        index: usize,
        spec: &ShortcutSpec,
        recording: Option<KeySlot>,
        conflicts: &'a [KeyConflict],
    ) -> ShortcutRow<'a> {
        ShortcutRow {
            index,
            id: ShortcutId::BuiltIn(spec.id),
            label: spec.label.text().into(),
            keys: effective_keys(spec, &ws.config.keybindings),
            is_custom: ws.config.keybindings.contains_key(spec.id),
            recording,
            conflicts,
        }
    }
}

pub(super) fn render_shortcut_row(
    row: ShortcutRow<'_>,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let theme = cx.theme();
    let muted_text = theme.muted_foreground;
    let primary_text = theme.foreground;
    let ShortcutRow {
        index,
        id,
        label,
        keys,
        is_custom,
        recording,
        conflicts,
    } = row;

    let reset_id = id.clone();
    let mut controls = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .justify_end()
        .items_center()
        .gap_1p5()
        .when(is_custom, |row| {
            row.child(
                div()
                    .id("shortcut-reset")
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(muted_text)
                    .hover(move |s| s.text_color(primary_text))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        edit::reset_keys(this, &reset_id, cx);
                    }))
                    .child("↺"),
            )
        })
        .when(keys.is_empty() && recording != Some(KeySlot::New), |row| {
            row.child(
                div()
                    .text_xs()
                    .text_color(muted_text)
                    .child(tr!("settings.keybindings.unassigned")),
            )
        });
    for (slot, key) in keys.iter().enumerate() {
        let conflicting = conflicts.iter().any(|conflict| conflict.key == *key);
        controls = controls.child(render_key_badge(
            &id,
            slot,
            key,
            recording == Some(KeySlot::Key(slot)),
            conflicting,
            cx,
        ));
    }
    controls = controls.child(render_add_key_badge(
        &id,
        recording == Some(KeySlot::New),
        cx,
    ));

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
        .bg(theme.sidebar)
        .child(render_shortcut_label(label, is_custom, conflicts, cx))
        .child(controls)
}

/// A key: its label records it again, × removes it.
fn render_key_badge(
    action_id: &ShortcutId,
    slot: usize,
    key: &str,
    is_recording: bool,
    conflicting: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> Div {
    let theme = cx.theme();
    let (bg, text, hover) = if is_recording {
        (theme.primary, theme.primary_foreground, theme.primary)
    } else {
        (
            theme.secondary,
            theme.secondary_foreground,
            theme.secondary_hover,
        )
    };
    let border = if is_recording {
        theme.primary
    } else if conflicting {
        theme.warning
    } else {
        theme.border
    };
    let muted = theme.muted_foreground;
    let label = if is_recording {
        String::from(tr!("settings.keybindings.press_keys"))
    } else {
        format_shortcut_display(key)
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .rounded_sm()
        .overflow_hidden()
        .text_xs()
        .bg(bg)
        .text_color(text)
        .border_1()
        .border_color(border)
        .child(
            div()
                .id(("shortcut-key", slot))
                .px_2()
                .py_0p5()
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(cx.listener({
                    let action_id = action_id.clone();
                    move |this, _, window, cx| {
                        edit::begin_recording(
                            this,
                            action_id.clone(),
                            KeySlot::Key(slot),
                            window,
                            cx,
                        );
                    }
                }))
                .child(label),
        )
        .when(!is_recording, |badge| {
            badge.child(
                div()
                    .id(("shortcut-key-remove", slot))
                    .pl_0p5()
                    .pr_1p5()
                    .py_0p5()
                    .cursor_pointer()
                    .text_color(muted)
                    .hover(move |s| s.text_color(text))
                    .on_click(cx.listener({
                        let action_id = action_id.clone();
                        move |this, _, _, cx| {
                            edit::edit_keys(this, &action_id, KeyEdit::Remove(slot), cx);
                        }
                    }))
                    .child("×"),
            )
        })
}

/// "+": records a further key.
fn render_add_key_badge(
    action_id: &ShortcutId,
    is_recording: bool,
    cx: &Context<'_, CresoWorkspace>,
) -> impl IntoElement {
    let theme = cx.theme();
    let (bg, text, border) = if is_recording {
        (theme.primary, theme.primary_foreground, theme.primary)
    } else {
        (theme.sidebar, theme.muted_foreground, theme.border)
    };
    let hover_text = theme.foreground;
    div()
        .id("shortcut-add")
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .cursor_pointer()
        .text_xs()
        .bg(bg)
        .text_color(text)
        .border_1()
        .border_color(border)
        .when(!is_recording, |badge| {
            badge.hover(move |s| s.text_color(hover_text))
        })
        .on_click(cx.listener({
            let action_id = action_id.clone();
            move |this, _, window, cx| {
                edit::begin_recording(this, action_id.clone(), KeySlot::New, window, cx);
            }
        }))
        .child(if is_recording {
            tr!("settings.keybindings.press_keys")
        } else {
            "+"
        })
}

fn render_shortcut_label(
    label: SharedString,
    is_custom: bool,
    conflicts: &[KeyConflict],
    cx: &Context<'_, CresoWorkspace>,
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
            row.child(
                div()
                    .text_xs()
                    .text_color(theme.primary)
                    .child(tr!("settings.keybindings.custom")),
            )
        })
        .when(!conflicts.is_empty(), |row| {
            row.child(
                div()
                    .text_xs()
                    .text_color(theme.warning)
                    .child(conflict_text(conflicts)),
            )
        })
}
