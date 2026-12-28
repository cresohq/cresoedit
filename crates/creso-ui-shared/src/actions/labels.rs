//! Shortcut labels inside UI text (`"Hide Agent Dock (⌘L)"`), built from the shortcut catalog.
//!
//! Views call [`shortcut_text`] with a template while rendering. The finished string is cached
//! until the bindings, the style, or the keymap preset change, so a render only pays a map
//! lookup, and the text follows the user's own shortcuts.
//!
//! Template placeholders:
//! - `{quick_open}`: the label of the first key of the shortcut with that catalog id. When it is
//!   unbound, an enclosing ` (…)` or `（…）` is dropped; elsewhere it reads `Unbound`.
//! - `{key:secondary-z}`: the label of a fixed binding.
//! - `{click}`: the modifier of a command click (`⌘`, `Ctrl+`), written directly before `Click`.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use creso_core::{KeyOverrides, KeymapPreset};
use creso_kit::SharedString;

use super::key_list::effective_keys_with;
use super::style::{self, KeyStyle};
use super::{SHORTCUT_SPECS, preset};

#[derive(Default)]
struct Labels {
    overrides: KeyOverrides,
    /// The style and preset the cached `texts` were rendered for.
    rendered_for: Option<(KeyStyle, KeymapPreset)>,
    texts: HashMap<&'static str, SharedString>,
}

impl Labels {
    /// `template` rendered for `style` and `keymap_preset`, from the cache when the texts were
    /// rendered for both. A change of either drops every cached text.
    fn text(
        &mut self,
        template: &'static str,
        style: KeyStyle,
        keymap_preset: KeymapPreset,
    ) -> SharedString {
        let key = (style, keymap_preset);
        if self.rendered_for != Some(key) {
            self.rendered_for = Some(key);
            self.texts.clear();
        }
        if let Some(text) = self.texts.get(template) {
            return text.clone();
        }
        let text = SharedString::from(render_template(
            template,
            style,
            keymap_preset,
            &self.overrides,
        ));
        self.texts.insert(template, text.clone());
        text
    }
}

/// Process-wide instead of a GPUI global, so reading it while rendering records no dependency.
/// Whoever changes the bindings refreshes the windows.
static LABELS: Mutex<Option<Labels>> = Mutex::new(None);

/// Stores the user's overrides, called whenever bindings are applied. Returns whether they
/// differ from the stored ones; only then the cached texts are dropped.
pub(super) fn set_overrides(overrides: &KeyOverrides) -> bool {
    let mut labels = LABELS.lock().unwrap_or_else(PoisonError::into_inner);
    let labels = labels.get_or_insert_default();
    if labels.overrides == *overrides {
        return false;
    }
    labels.overrides.clone_from(overrides);
    labels.texts.clear();
    true
}

/// `template` with its placeholders replaced by the current shortcut labels.
pub fn shortcut_text(template: &'static str) -> SharedString {
    let style = KeyStyle::current();
    let keymap_preset = preset::current();
    let mut labels = LABELS.lock().unwrap_or_else(PoisonError::into_inner);
    labels
        .get_or_insert_default()
        .text(template, style, keymap_preset)
}

/// The label of the first key of the shortcut `id` under `style` and `keymap_preset`, or `None`
/// when it is unbound or unknown.
fn spec_label(
    id: &str,
    style: KeyStyle,
    keymap_preset: KeymapPreset,
    overrides: &KeyOverrides,
) -> Option<String> {
    let spec = SHORTCUT_SPECS.iter().find(|spec| spec.id == id)?;
    let binding = effective_keys_with(spec, overrides, style, keymap_preset)
        .into_iter()
        .next()?;
    Some(style::format_binding(&binding, style))
}

/// When a placeholder stands alone in brackets (` (…)`, or the full-width `（…）` of Chinese):
/// the length of the text before them and the rest after them.
fn without_brackets<'a>(before: &str, after: &'a str) -> Option<(usize, &'a str)> {
    [(" (", ")"), ("（", "）")]
        .iter()
        .find_map(|(open, close)| {
            Some((before.strip_suffix(open)?.len(), after.strip_prefix(close)?))
        })
}

/// Expands the placeholders of `template` (see the module docs).
pub(super) fn render_template(
    template: &str,
    style: KeyStyle,
    keymap_preset: KeymapPreset,
    overrides: &KeyOverrides,
) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let (before, after_open) = rest.split_at(open);
        let Some(close) = after_open.find('}') else {
            break;
        };
        out.push_str(before);
        let name = after_open.get(1..close).unwrap_or_default();
        rest = after_open.get(close + 1..).unwrap_or_default();
        if name == "click" {
            out.push_str(style::click_modifier_label());
        } else if let Some(binding) = name.strip_prefix("key:") {
            out.push_str(&style::format_binding(binding, style));
        } else if let Some(label) = spec_label(name, style, keymap_preset, overrides) {
            out.push_str(&label);
        } else if let Some((label, tail)) = without_brackets(&out, rest) {
            // "Toggle Sidebar ({toggle_sidebar})" without a shortcut is just "Toggle Sidebar".
            out.truncate(label);
            rest = tail;
        } else {
            out.push_str(tr!("shortcuts.labels.unbound"));
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests;
