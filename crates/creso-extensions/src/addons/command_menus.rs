//! Where extension commands appear: context menus, `when` conditions, and default shortcuts.

use serde::{Deserialize, Serialize};

use super::{AddonCommand, AddonError};
use crate::views::{self, Condition, WindowContext};

/// Most conditions one command may declare.
const MAX_CONDITIONS: usize = 8;

/// A context menu that lists extension commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MenuLocation {
    /// The menu of an Explorer item.
    Explorer,
    /// The menu of a file tab.
    Tab,
    /// The menu of the text editor.
    Editor,
}

/// The parsed menus, conditions, and shortcut of one command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandPlacement {
    /// Menus that list the command.
    pub menus: Vec<MenuLocation>,
    when: Vec<Condition>,
    when_any: Vec<Condition>,
    /// The default shortcut as a binding with `secondary` for the main modifier.
    pub keybinding: Option<String>,
}

impl CommandPlacement {
    /// Placement of a command from a validated manifest. Entries that do not parse are left
    /// out (validation rejects them before a package is installed).
    pub fn of(command: &AddonCommand) -> Self {
        Self {
            menus: command.menus.clone(),
            when: command
                .when
                .iter()
                .filter_map(|text| Condition::parse(text).ok())
                .collect(),
            when_any: command
                .when_any
                .iter()
                .filter_map(|text| Condition::parse(text).ok())
                .collect(),
            keybinding: command
                .keybinding
                .as_deref()
                .and_then(|text| binding(text).ok()),
        }
    }

    /// Whether the command is listed in `menu`.
    pub fn in_menu(&self, menu: MenuLocation) -> bool {
        self.menus.contains(&menu)
    }

    /// Whether all `when` conditions hold in `context` and, when `when_any` is set, at least
    /// one of its conditions does.
    pub fn applies(&self, context: &WindowContext) -> bool {
        views::all_hold(&self.when, context)
            && (self.when_any.is_empty()
                || self
                    .when_any
                    .iter()
                    .any(|condition| condition.holds(context)))
    }

    /// Whether the command has conditions to evaluate.
    pub const fn is_conditional(&self) -> bool {
        !self.when.is_empty() || !self.when_any.is_empty()
    }
}

/// Whether a command declares menus, conditions, or a shortcut (only extensions may).
pub(super) const fn declares_placement(command: &AddonCommand) -> bool {
    !command.menus.is_empty()
        || !command.when.is_empty()
        || !command.when_any.is_empty()
        || !command.palette
        || command.focused_file
        || command.keybinding.is_some()
}

/// Checks the menus, conditions, and shortcut of every command.
///
/// # Errors
/// Names the field, for example `commands[2].keybinding`, and the broken rule.
pub(super) fn validate(commands: &[AddonCommand]) -> Result<(), AddonError> {
    for (index, command) in commands.iter().enumerate() {
        let invalid = |field: &str, reason: String| AddonError::Field {
            field: format!("commands[{index}].{field}"),
            reason,
        };
        let mut menus = command.menus.clone();
        menus.sort_unstable();
        menus.dedup();
        if menus.len() != command.menus.len() {
            return Err(invalid("menus", "a menu is listed twice".into()));
        }
        if command.when.len() > MAX_CONDITIONS {
            return Err(invalid(
                "when",
                format!("too many conditions (at most {MAX_CONDITIONS})"),
            ));
        }
        views::parse_all(&command.when).map_err(|error| invalid("when", error.to_string()))?;
        if command.when_any.len() > MAX_CONDITIONS {
            return Err(invalid(
                "when_any",
                format!("too many conditions (at most {MAX_CONDITIONS})"),
            ));
        }
        views::parse_all(&command.when_any)
            .map_err(|error| invalid("when_any", error.to_string()))?;
        if !command.palette && command.menus.is_empty() {
            return Err(invalid(
                "palette",
                "a command hidden from the palette needs menus".into(),
            ));
        }
        if let Some(text) = &command.keybinding {
            binding(text).map_err(|reason| invalid("keybinding", reason))?;
        }
    }
    Ok(())
}

/// Named keys a shortcut may use besides letters, digits, and punctuation.
const NAMED_KEYS: &[&str] = &[
    "enter",
    "escape",
    "tab",
    "space",
    "backspace",
    "delete",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
];

fn is_function_key(key: &str) -> bool {
    key.strip_prefix('f')
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=24).contains(&number) && !key.starts_with("f0"))
}

fn valid_key(key: &str) -> bool {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(only), None) => {
            only.is_ascii_lowercase() || only.is_ascii_digit() || ",./;'[]\\`=-".contains(only)
        }
        _ => is_function_key(key) || NAMED_KEYS.contains(&key),
    }
}

/// Splits `cmd-shift-m` into modifiers and key; `cmd--` is `cmd` with the minus key.
fn split_keystroke(keystroke: &str) -> (Vec<&str>, &str) {
    if let Some(modifiers) = keystroke.strip_suffix("--") {
        return (modifiers.split('-').collect(), "-");
    }
    if keystroke == "-" {
        return (Vec::new(), "-");
    }
    keystroke.rsplit_once('-').map_or_else(
        || (Vec::new(), keystroke),
        |(modifiers, key)| (modifiers.split('-').collect(), key),
    )
}

/// One keystroke as a binding, or why it is not valid.
fn keystroke_binding(keystroke: &str, first: bool) -> Result<String, String> {
    let (modifiers, key) = split_keystroke(keystroke);
    if !valid_key(key) {
        return Err(format!("unknown key `{key}`"));
    }
    let mut seen = Vec::with_capacity(modifiers.len());
    for modifier in &modifiers {
        if !matches!(*modifier, "cmd" | "ctrl" | "alt" | "shift") {
            return Err(format!(
                "unknown modifier `{modifier}` (modifiers are cmd, ctrl, alt, and shift)"
            ));
        }
        if seen.contains(modifier) {
            return Err(format!("the modifier `{modifier}` is repeated"));
        }
        seen.push(*modifier);
    }
    if seen.contains(&"cmd") && seen.contains(&"ctrl") {
        // `cmd` is Ctrl on Linux, so the pair would collapse into one modifier there.
        return Err("use cmd or ctrl, not both".into());
    }
    if first && !is_function_key(key) && !seen.iter().any(|m| matches!(*m, "cmd" | "ctrl" | "alt"))
    {
        return Err(format!(
            "`{keystroke}` needs cmd, ctrl, or alt (or an F key)"
        ));
    }
    let mut parts: Vec<&str> = seen
        .iter()
        .map(|modifier| match *modifier {
            "cmd" => "secondary",
            other => other,
        })
        .collect();
    parts.push(key);
    Ok(parts.join("-"))
}

/// The binding for a manifest shortcut: at most two lowercase keystrokes such as `cmd-shift-m`
/// or `cmd-k m`. `cmd` becomes `secondary`, the main modifier (⌘ on macOS, Ctrl on Linux).
///
/// # Errors
/// Says why the shortcut is not valid.
pub fn binding(text: &str) -> Result<String, String> {
    if text.len() > 64 || text.trim() != text || text.contains("  ") {
        return Err(format!("invalid spacing in `{text}`"));
    }
    let keystrokes: Vec<&str> = text.split(' ').collect();
    if keystrokes.is_empty() || keystrokes.len() > 2 {
        return Err("use one or two keystrokes".into());
    }
    let mut out = Vec::with_capacity(keystrokes.len());
    for (index, keystroke) in keystrokes.iter().enumerate() {
        out.push(keystroke_binding(keystroke, index == 0)?);
    }
    Ok(out.join(" "))
}

#[cfg(test)]
mod tests;
