//! The sections of extension commands in Settings → Shortcuts, one per extension.

use creso_kit::component::ActiveTheme;
use creso_kit::{Context, Div, IntoElement, ParentElement, Styled, div};

use super::super::SettingsModalState;
use super::conflicts::KeyConflict;
use super::recording::ShortcutId;
use super::row::{ShortcutRow, render_shortcut_row};
use super::search_capture::entry_matches;
use crate::actions::{KeyStyle, SHORTCUT_SPECS, extension_keys};
use crate::workspace::CresoWorkspace;

/// Sections of the extension commands that match `query`, in inventory order. Empty while no
/// extension contributes commands.
pub(super) fn extension_sections(
    ws: &CresoWorkspace,
    query: &str,
    settings: &SettingsModalState,
    cx: &Context<'_, CresoWorkspace>,
) -> Vec<Div> {
    let shortcuts = extension_keys::current();
    let style = KeyStyle::current();
    let muted = cx.theme().muted_foreground;
    let mut sections: Vec<(String, Div)> = Vec::new();
    for (offset, shortcut) in shortcuts.iter().enumerate() {
        let keys = shortcut.effective_keys(&ws.config.keybindings);
        if settings.shortcut_lookup.active() {
            if !settings.shortcut_lookup.matches(&keys, style) {
                continue;
            }
        } else if !query.is_empty()
            && !entry_matches(
                &[
                    &shortcut.label,
                    &shortcut.extension,
                    "extension",
                    "shortcut",
                    "shortcuts",
                ],
                &keys,
                style,
                query,
            )
        {
            continue;
        }
        let id = ShortcutId::Extension(shortcut.id.clone());
        let conflicts: Vec<KeyConflict> = extension_keys::conflicts_of(&shortcut.id)
            .into_iter()
            .map(|conflict| KeyConflict {
                key: conflict.key,
                with: conflict.with.into(),
            })
            .collect();
        let row = render_shortcut_row(
            ShortcutRow {
                index: SHORTCUT_SPECS.len() + offset,
                recording: super::recording_slot(settings, &id),
                id,
                label: shortcut.label.clone().into(),
                keys,
                is_custom: ws.config.keybindings.contains_key(&shortcut.id),
                conflicts: &conflicts,
            },
            cx,
        );
        match sections.last_mut() {
            Some((name, section)) if *name == shortcut.extension => {
                section.extend([row.into_any_element()]);
            }
            _ => sections.push((
                shortcut.extension.clone(),
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(shortcut.extension.clone()),
                    )
                    .child(row),
            )),
        }
    }
    sections.into_iter().map(|(_, section)| section).collect()
}
