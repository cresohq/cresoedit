//! Registers the fixed and customizable shortcuts with GPUI and rebinds them live after edits.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use creso_core::ShortcutStyle;
use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate, NoAction};
use tracing::warn;

use super::bindings::{plain_key_bindings, styled_key_bindings};
use super::style::{KeyStyle, resolve_binding, set_current};
use super::{
    BoundShortcutKey, QuickOpen, SHORTCUT_SPECS, ShortcutSpec, TERMINAL_CONTEXT, default_key,
    effective_shortcut_in, labels,
};

/// Quick Open's second default key, kept while the user has not customized Quick Open.
const QUICK_OPEN_ALIAS: &str = "secondary-p";

/// Shortcuts that stay active in the terminal under [`KeyStyle::LinuxCtrl`] although they are a
/// plain Ctrl+letter (see [`shell_keys`]).
const KEPT_IN_TERMINAL: &[&str] = &["toggle_terminal"];

/// How many bindings at the start of the keymap depend on neither the style nor the user's
/// overrides: those of the UI components (text input, lists, menus), then
/// [`plain_key_bindings`]. A change of style puts them back on the keys it disables.
static BASE_BINDING_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Puts the configured style in effect, then registers the fixed keybindings plus all
/// customizable shortcuts (with user overrides).
pub(crate) fn bind_initial_keys(
    overrides: &BTreeMap<String, String>,
    configured: ShortcutStyle,
    cx: &mut App,
) -> Vec<BoundShortcutKey> {
    let style = KeyStyle::from_config(configured);
    set_current(style);
    cx.bind_keys(plain_key_bindings());
    BASE_BINDING_COUNT.store(
        cx.key_bindings().borrow().bindings().len(),
        Ordering::Relaxed,
    );
    cx.bind_keys(styled_bindings(style, cx));
    apply_customizable_keybindings(overrides, &overridden_default_keys(overrides, style), cx)
}

/// Puts the shortcut style (Linux) and the user's overrides in effect while the app runs.
/// `previously_bound` holds the customizable shortcuts as they are bound now; the result holds
/// them as they are bound afterwards.
pub(crate) fn rebind_keys(
    overrides: &BTreeMap<String, String>,
    configured: ShortcutStyle,
    previously_bound: &[BoundShortcutKey],
    cx: &mut App,
) -> Vec<BoundShortcutKey> {
    match apply_shortcut_style(configured, overrides, previously_bound, cx) {
        Some(as_at_start) => apply_customizable_keybindings(overrides, &as_at_start, cx),
        None => apply_customizable_keybindings(overrides, previously_bound, cx),
    }
}

/// Puts the configured style in effect while the app runs. When it differs from the current
/// one, the keys of the previous style stop working (the fixed ones and `previously_bound`, the
/// customizable ones), the fixed bindings of the new style are bound, and every window is
/// redrawn with the new labels.
///
/// Returns the keys the following [`apply_customizable_keybindings`] has to disable, the same as
/// at a start in the new style. `None` when the style did not change (always on macOS).
fn apply_shortcut_style(
    configured: ShortcutStyle,
    overrides: &BTreeMap<String, String>,
    previously_bound: &[BoundShortcutKey],
    cx: &mut App,
) -> Option<Vec<BoundShortcutKey>> {
    let previous = KeyStyle::current();
    if !set_current(KeyStyle::from_config(configured)) {
        return None;
    }
    let style = KeyStyle::current();
    let mut bindings = Vec::new();
    for binding in styled_key_bindings(previous) {
        let key = resolve_binding(binding.key, previous);
        bindings.extend(load_binding(&key, Box::new(NoAction), binding.context, cx));
    }
    for (key, context) in previously_bound {
        bindings.extend(load_binding(key, Box::new(NoAction), *context, cx));
    }
    let restored = {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        let base = BASE_BINDING_COUNT.load(Ordering::Relaxed);
        let disabled: Vec<&KeyBinding> = keymap
            .bindings()
            .skip(base)
            .filter(|binding| binding.action().as_any().is::<NoAction>())
            .chain(&bindings)
            .collect();
        bindings_behind(keymap.bindings().take(base), &disabled)
    };
    bindings.extend(restored);
    bindings.extend(styled_bindings(style, cx));
    cx.bind_keys(bindings);
    cx.refresh_windows();
    Some(overridden_default_keys(overrides, style))
}

/// The bindings of `base` on a key that one of `disabled` takes, in their order.
///
/// A [`NoAction`] silences every binding that ranks below it, not only the one it is meant
/// for: the text input's own `Ctrl+Z` goes with the app's. A start in the new style has no such
/// entries, so after a change of style the base bindings are bound again on top of them. The
/// bindings of the new style and the user's follow, as at a start.
fn bindings_behind<'a>(
    base: impl Iterator<Item = &'a KeyBinding>,
    disabled: &[&KeyBinding],
) -> Vec<KeyBinding> {
    base.filter(|binding| {
        disabled
            .iter()
            .any(|off| off.keystrokes() == binding.keystrokes())
    })
    .cloned()
    .collect()
}

/// The style's fixed bindings, plus the terminal pass-through for the plain Ctrl keys among them.
fn styled_bindings(style: KeyStyle, cx: &App) -> Vec<KeyBinding> {
    let mut passthrough = Vec::new();
    let mut bindings = Vec::new();
    for binding in styled_key_bindings(style) {
        let key = resolve_binding(binding.key, style);
        if binding.context.is_none() && is_shell_key(&key, style) {
            passthrough.extend(load_binding(
                &key,
                Box::new(NoAction),
                Some(TERMINAL_CONTEXT),
                cx,
            ));
        }
        bindings.extend(load_binding(&key, binding.action, binding.context, cx));
    }
    passthrough.extend(bindings);
    passthrough
}

/// Whether a resolved binding is a plain Ctrl+letter (or Ctrl+`\`) under
/// [`KeyStyle::LinuxCtrl`]. A shell needs these keys (`Ctrl+W`, `Ctrl+P`, `Ctrl+L`, …), so global
/// shortcuts on them do not fire while the terminal has the focus. With Cmd or Super as the main
/// modifier nothing collides.
fn is_shell_key(resolved: &str, style: KeyStyle) -> bool {
    style == KeyStyle::LinuxCtrl
        && resolved
            .split(' ')
            .next()
            .and_then(|first| first.strip_prefix("ctrl-"))
            .is_some_and(|key| {
                let mut chars = key.chars();
                matches!(
                    (chars.next(), chars.next()),
                    (Some(key), None) if key.is_ascii_alphabetic() || key == '\\'
                )
            })
}

/// Global customizable shortcuts that the terminal passes to the shell instead (see
/// [`is_shell_key`]), as resolved keys.
fn shell_keys(overrides: &BTreeMap<String, String>, style: KeyStyle) -> Vec<String> {
    let alias = (!overrides.contains_key("quick_open")).then_some(("", QUICK_OPEN_ALIAS, true));
    let mut keys: Vec<String> = SHORTCUT_SPECS
        .iter()
        .map(|spec| {
            (
                spec.id,
                effective_shortcut_in(spec, overrides, style),
                spec.contexts.contains(&None),
            )
        })
        .chain(alias.map(|(id, key, global)| (id, key.to_owned(), global)))
        .filter(|(id, _, global)| *global && !KEPT_IN_TERMINAL.contains(id))
        .map(|(_, key, _)| resolve_binding(&key, style))
        .filter(|key| is_shell_key(key, style))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// The contexts `spec` is bound in. A shortcut that stays active in the terminal is bound there
/// too, so it wins over a pass-through that an earlier owner of its key left behind.
fn binding_contexts(spec: &ShortcutSpec, style: KeyStyle) -> Vec<Option<&'static str>> {
    let mut contexts = spec.contexts.to_vec();
    if style == KeyStyle::LinuxCtrl
        && KEPT_IN_TERMINAL.contains(&spec.id)
        && contexts.contains(&None)
    {
        contexts.push(Some(TERMINAL_CONTEXT));
    }
    contexts
}

/// Default keys replaced by a user override, resolved for `style`. Some defaults (Add Cursor
/// Above/Below) are also bound by the editor component itself, so they must be disabled at
/// startup the same way a live rebinding disables them.
fn overridden_default_keys(
    overrides: &BTreeMap<String, String>,
    style: KeyStyle,
) -> Vec<BoundShortcutKey> {
    SHORTCUT_SPECS
        .iter()
        .filter(|spec| {
            let default = default_key(spec, style);
            !default.is_empty() && effective_shortcut_in(spec, overrides, style) != default
        })
        .flat_map(|spec| {
            let key = resolve_binding(default_key(spec, style), style);
            binding_contexts(spec, style)
                .into_iter()
                .map(move |ctx| (key.clone(), ctx))
        })
        .collect()
}

/// Applies updated customizable shortcut bindings live, unbinding previously bound keys via
/// [`NoAction`] so changed shortcuts take effect immediately without restarting. Also refreshes
/// the shortcut labels shown in the UI.
fn apply_customizable_keybindings(
    overrides: &BTreeMap<String, String>,
    previously_bound: &[BoundShortcutKey],
    cx: &mut App,
) -> Vec<BoundShortcutKey> {
    let style = KeyStyle::current();
    let mut bindings = Vec::new();

    for (old_key, ctx) in previously_bound {
        if let Some(binding) = load_binding(old_key, Box::new(NoAction), *ctx, cx) {
            bindings.push(binding);
        }
    }
    for key in shell_keys(overrides, style) {
        bindings.extend(load_binding(
            &key,
            Box::new(NoAction),
            Some(TERMINAL_CONTEXT),
            cx,
        ));
    }

    let mut newly_bound = Vec::new();
    for spec in SHORTCUT_SPECS {
        let key = resolve_binding(&effective_shortcut_in(spec, overrides, style), style);
        if key.is_empty() {
            continue;
        }
        for ctx in binding_contexts(spec, style) {
            if let Some(binding) = load_binding(&key, (spec.build_action)(), ctx, cx) {
                bindings.push(binding);
                newly_bound.push((key.clone(), ctx));
            }
        }
    }

    // Keep the convenient second key for Quick Open when the user hasn't customized it.
    if !overrides.contains_key("quick_open") {
        let key = resolve_binding(QUICK_OPEN_ALIAS, style);
        if let Some(binding) = load_binding(&key, Box::new(QuickOpen), None, cx) {
            bindings.push(binding);
            newly_bound.push((key, None));
        }
    }

    cx.bind_keys(bindings);
    // Views read the labels without depending on them, so a change redraws every window.
    if labels::set_overrides(overrides) {
        cx.refresh_windows();
    }
    newly_bound
}

fn load_binding(
    keystroke: &str,
    action: Box<dyn Action>,
    context: Option<&str>,
    cx: &App,
) -> Option<KeyBinding> {
    let predicate = match context {
        Some(raw) => match KeyBindingContextPredicate::parse(raw) {
            Ok(parsed) => Some(Rc::new(parsed)),
            Err(err) => {
                warn!(context = raw, ?err, "Invalid keybinding context predicate");
                return None;
            }
        },
        None => None,
    };
    match KeyBinding::load(keystroke, action, predicate, false, None, cx) {
        Ok(binding) => Some(binding),
        Err(err) => {
            warn!(keystroke, ?err, "Ignoring invalid shortcut keystroke");
            None
        }
    }
}

#[cfg(test)]
mod tests;
