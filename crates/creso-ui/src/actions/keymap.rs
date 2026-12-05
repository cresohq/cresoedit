//! Registers the customizable shortcuts with GPUI and rebinds them live after edits.

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui_kit::{Action, App, KeyBinding, KeyBindingContextPredicate, NoAction};
use tracing::warn;

use super::bindings::fixed_key_bindings;
use super::{BoundShortcutKey, QuickOpen, SHORTCUT_SPECS, effective_shortcut};

/// Registers fixed internal keybindings plus all customizable shortcuts (with user overrides).
pub(crate) fn bind_initial_keys(
    overrides: &BTreeMap<String, String>,
    cx: &mut App,
) -> Vec<BoundShortcutKey> {
    cx.bind_keys(fixed_key_bindings());
    apply_customizable_keybindings(overrides, &overridden_default_keys(overrides), cx)
}

/// Default keys replaced by a user override. Some defaults (Add Cursor Above/Below) are also
/// bound by the editor component itself, so they must be disabled at startup the same way a live
/// rebinding disables them.
fn overridden_default_keys(overrides: &BTreeMap<String, String>) -> Vec<BoundShortcutKey> {
    SHORTCUT_SPECS
        .iter()
        .filter(|spec| {
            !spec.default_key.is_empty() && effective_shortcut(spec, overrides) != spec.default_key
        })
        .flat_map(|spec| {
            spec.contexts
                .iter()
                .map(|&ctx| (spec.default_key.to_owned(), ctx))
        })
        .collect()
}

/// Applies updated customizable shortcut bindings live, unbinding previously bound keys via
/// [`NoAction`] so changed shortcuts take effect immediately without restarting.
pub(crate) fn apply_customizable_keybindings(
    overrides: &BTreeMap<String, String>,
    previously_bound: &[BoundShortcutKey],
    cx: &mut App,
) -> Vec<BoundShortcutKey> {
    let mut bindings = Vec::new();

    for (old_key, ctx) in previously_bound {
        if let Some(binding) = load_binding(old_key, Box::new(NoAction), *ctx, cx) {
            bindings.push(binding);
        }
    }

    let mut newly_bound = Vec::new();
    for spec in SHORTCUT_SPECS {
        let key = effective_shortcut(spec, overrides);
        if key.is_empty() {
            continue;
        }
        for &ctx in spec.contexts {
            if let Some(binding) = load_binding(&key, (spec.build_action)(), ctx, cx) {
                bindings.push(binding);
                newly_bound.push((key.clone(), ctx));
            }
        }
    }

    // Keep convenient secondary alias `cmd-p` for Quick Open when user hasn't customized it.
    if !overrides.contains_key("quick_open")
        && let Some(binding) = load_binding("cmd-p", Box::new(QuickOpen), None, cx)
    {
        bindings.push(binding);
        newly_bound.push((String::from("cmd-p"), None));
    }

    cx.bind_keys(bindings);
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
mod tests {
    use std::collections::BTreeMap;

    use super::overridden_default_keys;
    use crate::actions::EDITOR_CONTEXT;

    #[test]
    fn startup_disables_only_overridden_defaults() {
        assert_eq!(overridden_default_keys(&BTreeMap::new()), Vec::new());

        let mut overrides = BTreeMap::new();
        overrides.insert(
            String::from("add_cursor_above"),
            String::from("ctrl-shift-up"),
        );
        overrides.insert(String::from("add_cursor_below"), String::new());
        overrides.insert(String::from("save_file"), String::from(" cmd-s "));
        assert_eq!(
            overridden_default_keys(&overrides),
            vec![
                (String::from("cmd-alt-up"), Some(EDITOR_CONTEXT)),
                (String::from("cmd-alt-down"), Some(EDITOR_CONTEXT)),
            ]
        );
    }
}
