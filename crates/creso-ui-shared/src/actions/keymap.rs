//! Registers the fixed and customizable shortcuts with GPUI and rebinds them live after edits.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use creso_core::{KeyOverrides, KeymapPreset, ShortcutStyle};
use creso_kit::{Action, App, KeyBinding, KeyBindingContextPredicate, NoAction};
use tracing::warn;

use super::bindings::{plain_key_bindings, search_toggle_bindings, styled_key_bindings};
use super::style::{KeyStyle, resolve_binding, same_binding, set_current};
use super::{
    BoundShortcutKey, SHORTCUT_SPECS, ShortcutSpec, TERMINAL_CONTEXT, default_keys,
    effective_keys_in, labels, prebound_keys, preset,
};

/// Shortcuts that stay active in the terminal under [`KeyStyle::LinuxCtrl`] although they are a
/// plain Ctrl+letter (see [`shell_keys`]).
const KEPT_IN_TERMINAL: &[&str] = &["toggle_terminal"];

/// How many bindings at the start of the keymap depend on neither the style nor the user's
/// overrides: those of the UI components (text input, lists, menus), then
/// [`plain_key_bindings`]. A change of style puts them back on the keys it disables.
pub(super) static BASE_BINDING_COUNT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Resolved keys of the input component that a cursor movement action disabled because the
    /// user removed them (see [`prebound_changes`]). A key that comes back gets the component's
    /// bindings on it again.
    static DISABLED_PREBOUND: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

/// Puts the configured style and keymap preset in effect, then registers the fixed keybindings
/// plus all customizable shortcuts (with user overrides).
pub fn bind_initial_keys(
    overrides: &KeyOverrides,
    configured: ShortcutStyle,
    keymap_preset: KeymapPreset,
    cx: &mut App,
) -> Vec<BoundShortcutKey> {
    let style = KeyStyle::from_config(configured);
    set_current(style);
    preset::set_current(keymap_preset);
    cx.bind_keys(plain_key_bindings());
    BASE_BINDING_COUNT.store(
        cx.key_bindings().borrow().bindings().len(),
        Ordering::Relaxed,
    );
    cx.bind_keys(styled_bindings(style, keymap_preset, cx));
    apply_customizable_keybindings(overrides, &overridden_default_keys(overrides, style), cx)
}

/// Applies the shortcut style, preset, and user overrides while the app runs.
///
/// Pass the current customizable bindings in `previously_bound`. The result holds their replacements.
pub fn rebind_keys(
    overrides: &KeyOverrides,
    configured: ShortcutStyle,
    keymap_preset: KeymapPreset,
    previously_bound: &[BoundShortcutKey],
    cx: &mut App,
) -> Vec<BoundShortcutKey> {
    match apply_shortcut_style(configured, keymap_preset, overrides, previously_bound, cx) {
        Some(as_at_start) => apply_customizable_keybindings(overrides, &as_at_start, cx),
        None => apply_customizable_keybindings(overrides, previously_bound, cx),
    }
}

/// Puts the configured style and keymap preset in effect while the app runs. When either
/// differs from the current one, the keys of the previous ones stop working (the fixed ones and
/// `previously_bound`, the customizable ones), the fixed bindings of the new ones are bound, and
/// every window is redrawn with the new labels.
///
/// Returns the keys the following [`apply_customizable_keybindings`] has to disable, the same as
/// at a start with the new style and preset. `None` when neither changed.
fn apply_shortcut_style(
    configured: ShortcutStyle,
    keymap_preset: KeymapPreset,
    overrides: &KeyOverrides,
    previously_bound: &[BoundShortcutKey],
    cx: &mut App,
) -> Option<Vec<BoundShortcutKey>> {
    let previous = KeyStyle::current();
    let previous_preset = preset::current();
    let style_changed = set_current(KeyStyle::from_config(configured));
    let preset_changed = preset::set_current(keymap_preset);
    if !style_changed && !preset_changed {
        return None;
    }
    let style = KeyStyle::current();
    let mut bindings = Vec::new();
    for binding in styled_key_bindings(previous, previous_preset)
        .into_iter()
        .chain(search_toggle_bindings(previous))
    {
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
    bindings.extend(styled_bindings(style, keymap_preset, cx));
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

/// The style's and preset's fixed bindings, plus the terminal pass-through for the plain Ctrl
/// keys among them.
fn styled_bindings(style: KeyStyle, keymap_preset: KeymapPreset, cx: &App) -> Vec<KeyBinding> {
    let mut passthrough = Vec::new();
    let mut bindings = Vec::new();
    for binding in styled_key_bindings(style, keymap_preset) {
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
    // After the bindings, so they win in the terminal (see [`customizable_bindings`]).
    bindings.extend(passthrough);
    bindings
}

/// Whether a resolved binding is a plain Ctrl+letter (or Ctrl+`\`) under
/// [`KeyStyle::LinuxCtrl`]. A shell needs these keys (`Ctrl+W`, `Ctrl+P`, `Ctrl+L`, …), so global
/// shortcuts on them do not fire while the terminal has the focus. With Cmd or Super as the main
/// modifier nothing collides.
pub(super) fn is_shell_key(resolved: &str, style: KeyStyle) -> bool {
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
fn shell_keys(overrides: &KeyOverrides, style: KeyStyle) -> Vec<String> {
    // A key that a shortcut binds in the terminal itself stays with that shortcut.
    let terminal_keys: Vec<String> = SHORTCUT_SPECS
        .iter()
        .filter(|spec| binding_contexts(spec, style).contains(&Some(TERMINAL_CONTEXT)))
        .flat_map(|spec| effective_keys_in(spec, overrides, style))
        .map(|key| resolve_binding(&key, style))
        .collect();
    let mut keys: Vec<String> = SHORTCUT_SPECS
        .iter()
        .filter(|spec| spec.contexts.contains(&None) && !KEPT_IN_TERMINAL.contains(&spec.id))
        .flat_map(|spec| effective_keys_in(spec, overrides, style))
        .map(|key| resolve_binding(&key, style))
        .filter(|key| is_shell_key(key, style) && !terminal_keys.contains(key))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// Whether a resolved global key of the Emacs preset belongs to the shell in a terminal: the
/// `C-x` chords and `M-x`, which shells and terminal programs (Emacs, nano) use themselves.
fn is_emacs_shell_key(resolved: &str) -> bool {
    resolved == "alt-x" || resolved.split(' ').next() == Some("ctrl-x")
}

/// Global customizable shortcuts that the terminal passes to the shell under the Emacs preset
/// (see [`is_emacs_shell_key`]), as resolved keys. They are bound after the shortcuts, so they
/// win in the terminal, also while a chord is pending.
fn emacs_shell_keys(overrides: &KeyOverrides, style: KeyStyle) -> Vec<String> {
    let mut keys: Vec<String> = SHORTCUT_SPECS
        .iter()
        .filter(|spec| spec.contexts.contains(&None) && !KEPT_IN_TERMINAL.contains(&spec.id))
        .flat_map(|spec| effective_keys_in(spec, overrides, style))
        .map(|key| resolve_binding(&key, style))
        .filter(|key| is_emacs_shell_key(key))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// The keys `spec` binds itself under `style`, resolved: its keys in effect without the ones the
/// input component already binds for it (see [`prebound_keys`]).
fn keys_to_bind(spec: &ShortcutSpec, overrides: &KeyOverrides, style: KeyStyle) -> Vec<String> {
    let prebound = prebound_keys(spec, style);
    effective_keys_in(spec, overrides, style)
        .into_iter()
        .filter(|key| !prebound.iter().any(|kept| same_binding(key, kept, style)))
        .map(|key| resolve_binding(&key, style))
        .filter(|key| !key.is_empty())
        .collect()
}

/// The input component's keys of the cursor movement actions that the user removed (`off`) and
/// the ones in effect again (`on`), resolved. Both only list keys the component binds for them
/// (see [`prebound_keys`]).
fn prebound_changes(overrides: &KeyOverrides, style: KeyStyle) -> (Vec<String>, Vec<String>) {
    let mut off = Vec::new();
    let mut on = Vec::new();
    for spec in SHORTCUT_SPECS {
        let effective = effective_keys_in(spec, overrides, style);
        for kept in prebound_keys(spec, style) {
            let resolved = resolve_binding(kept, style);
            if effective.iter().any(|key| same_binding(key, kept, style)) {
                on.push(resolved);
            } else {
                off.push(resolved);
            }
        }
    }
    (off, on)
}

/// Bindings that put [`prebound_changes`] in effect: a [`NoAction`] on every removed component
/// key, and the bindings a start puts on a key that was removed before and is back: the
/// component's own, then the style's (the macOS keys of [`KeyStyle::LinuxSuper`], such as
/// `Alt+Left`, are bound by the style, not the component).
fn prebound_bindings(overrides: &KeyOverrides, style: KeyStyle, cx: &App) -> Vec<KeyBinding> {
    let (off, on) = prebound_changes(overrides, style);
    let mut bindings = Vec::new();
    let back: Vec<String> = DISABLED_PREBOUND.with_borrow_mut(|disabled| {
        let back = on.into_iter().filter(|key| disabled.remove(key)).collect();
        disabled.extend(off.iter().cloned());
        back
    });
    for key in &off {
        bindings.extend(load_binding(
            key,
            Box::new(NoAction),
            Some(super::EDITOR_CONTEXT),
            cx,
        ));
    }
    if !back.is_empty() {
        // Keystrokes of the returning keys, parsed once.
        let probes: Vec<KeyBinding> = back
            .iter()
            .filter_map(|key| load_binding(key, Box::new(NoAction), None, cx))
            .collect();
        let probes: Vec<&KeyBinding> = probes.iter().collect();
        {
            let keymap = cx.key_bindings();
            let keymap = keymap.borrow();
            let base = BASE_BINDING_COUNT.load(Ordering::Relaxed);
            bindings.extend(bindings_behind(keymap.bindings().take(base), &probes));
        }
        let styled = styled_bindings(style, preset::current(), cx);
        bindings.extend(bindings_behind(styled.iter(), &probes));
    }
    bindings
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

/// Default keys the user removed from their action, resolved for `style`. Some defaults (Add
/// Cursor Above/Below) are also bound by the editor component itself, so they must be disabled
/// at startup the same way a live rebinding disables them.
fn overridden_default_keys(overrides: &KeyOverrides, style: KeyStyle) -> Vec<BoundShortcutKey> {
    let mut disabled = Vec::new();
    for spec in SHORTCUT_SPECS {
        let effective = effective_keys_in(spec, overrides, style);
        for default in default_keys(spec, style) {
            if effective
                .iter()
                .any(|key| same_binding(key, default, style))
            {
                continue;
            }
            let key = resolve_binding(default, style);
            disabled.extend(
                binding_contexts(spec, style)
                    .into_iter()
                    .map(|ctx| (key.clone(), ctx)),
            );
        }
    }
    disabled
}

/// Applies updated customizable shortcut bindings live, unbinding previously bound keys via
/// [`NoAction`] so changed shortcuts take effect immediately without restarting. Also refreshes
/// the shortcut labels shown in the UI.
fn apply_customizable_keybindings(
    overrides: &KeyOverrides,
    previously_bound: &[BoundShortcutKey],
    cx: &mut App,
) -> Vec<BoundShortcutKey> {
    let (bindings, newly_bound) =
        customizable_bindings(overrides, previously_bound, KeyStyle::current(), cx);
    cx.bind_keys(bindings);
    // Views read the labels without depending on them, so a change redraws every window.
    if labels::set_overrides(overrides) {
        cx.refresh_windows();
    }
    newly_bound
}

/// The bindings [`apply_customizable_keybindings`] adds under `style`, in keymap order, and the
/// customizable keys they bind.
///
/// Order matters: of two bindings that match the same key in equally deep contexts, the later
/// one wins, and a global binding matches as deep as the terminal's own context. So the terminal
/// pass-through comes after the shortcuts, or `Ctrl+F` (Find in File) and `Ctrl+P` (Quick Open)
/// would still fire in a focused terminal instead of reaching the shell.
fn customizable_bindings(
    overrides: &KeyOverrides,
    previously_bound: &[BoundShortcutKey],
    style: KeyStyle,
    cx: &App,
) -> (Vec<KeyBinding>, Vec<BoundShortcutKey>) {
    let mut bindings = Vec::new();

    for (old_key, ctx) in previously_bound {
        if let Some(binding) = load_binding(old_key, Box::new(NoAction), *ctx, cx) {
            bindings.push(binding);
        }
    }
    bindings.extend(prebound_bindings(overrides, style, cx));

    // In list order: the macOS menu bar shows the earliest binding, so the first key.
    let mut newly_bound = Vec::new();
    for spec in SHORTCUT_SPECS {
        for key in keys_to_bind(spec, overrides, style) {
            for ctx in binding_contexts(spec, style) {
                if let Some(binding) = load_binding(&key, (spec.build_action)(), ctx, cx) {
                    bindings.push(binding);
                    newly_bound.push((key.clone(), ctx));
                }
            }
        }
    }
    // After the built-in shortcuts, which they never take a key from.
    let (extension_bindings, extension_keys) =
        super::extension_keys::bindings(overrides, style, preset::current(), cx);
    bindings.extend(extension_bindings);
    newly_bound.extend(extension_keys);
    for key in shell_keys(overrides, style) {
        bindings.extend(load_binding(
            &key,
            Box::new(NoAction),
            Some(TERMINAL_CONTEXT),
            cx,
        ));
    }
    if preset::current() == KeymapPreset::Emacs {
        for key in emacs_shell_keys(overrides, style) {
            bindings.extend(load_binding(
                &key,
                Box::new(NoAction),
                Some(TERMINAL_CONTEXT),
                cx,
            ));
        }
    }
    // Last, so they win over a customizable shortcut on the same key inside the search fields.
    for binding in search_toggle_bindings(style) {
        let key = resolve_binding(binding.key, style);
        bindings.extend(load_binding(&key, binding.action, binding.context, cx));
    }
    (bindings, newly_bound)
}

pub(super) fn load_binding(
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
