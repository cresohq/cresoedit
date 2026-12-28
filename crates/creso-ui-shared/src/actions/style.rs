//! Key style: which modifier plays the role of Cmd, and how shortcuts are written and shown.
//!
//! Shortcuts are written once, with `secondary-` (or `cmd-` in saved overrides) for the main
//! modifier. [`resolve_binding`] turns them into the keystrokes of the style in effect:
//!
//! | Style | `secondary-s` / `cmd-s` | Label |
//! |---|---|---|
//! | [`KeyStyle::Mac`] | `cmd-s` | `⌘S` |
//! | [`KeyStyle::LinuxCtrl`] | `ctrl-s` | `Ctrl+S` |
//! | [`KeyStyle::LinuxSuper`] | `super-s` | `Super+S` |
//!
//! macOS always uses [`KeyStyle::Mac`]. On Linux the user picks between the other two
//! (`shortcut_style` in `config.toml`). Windows always uses [`KeyStyle::LinuxCtrl`]: it keeps
//! nearly every Windows key combination for itself.

use std::sync::atomic::{AtomicBool, Ordering};

use creso_core::ShortcutStyle;
use creso_kit::{Keystroke, Modifiers};

/// The modifier scheme in effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyStyle {
    /// macOS: Cmd, shown as glyphs.
    Mac,
    /// Linux with the usual Ctrl shortcuts, and Windows.
    LinuxCtrl,
    /// Linux with the macOS layout: the Super key in the role of Cmd.
    LinuxSuper,
}

impl KeyStyle {
    /// The style a config value stands for on this platform. macOS and Windows ignore the setting.
    pub const fn from_config(style: ShortcutStyle) -> Self {
        if cfg!(target_os = "macos") {
            return Self::Mac;
        }
        if cfg!(windows) {
            return Self::LinuxCtrl;
        }
        match style {
            ShortcutStyle::Linux => Self::LinuxCtrl,
            ShortcutStyle::Macos => Self::LinuxSuper,
        }
    }

    /// The active shortcut style. Always [`Self::Mac`] on macOS.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if SUPER_AS_CMD.load(Ordering::Relaxed) {
            Self::LinuxSuper
        } else {
            Self::LinuxCtrl
        }
    }

    /// GPUI name of the modifier that stands for `secondary` / `cmd`.
    const fn command_modifier(self) -> &'static str {
        match self {
            Self::Mac => "cmd",
            Self::LinuxCtrl => "ctrl",
            Self::LinuxSuper => "super",
        }
    }
}

/// Whether Linux uses Super in the role of Cmd. Process-wide instead of a GPUI global, so views
/// that show shortcut labels do not depend on it while rendering.
static SUPER_AS_CMD: AtomicBool = AtomicBool::new(false);

/// Makes `style` the style in effect. Returns whether it changed. Does nothing on macOS.
pub(super) fn set_current(style: KeyStyle) -> bool {
    if cfg!(target_os = "macos") {
        return false;
    }
    let super_as_cmd = style == KeyStyle::LinuxSuper;
    SUPER_AS_CMD.swap(super_as_cmd, Ordering::Relaxed) != super_as_cmd
}

/// Splits one keystroke (no spaces) into its modifier names and its key. The key may be `-`.
fn split_keystroke(keystroke: &str) -> (Vec<&str>, &str) {
    if keystroke == "-" {
        return (Vec::new(), "-");
    }
    let (modifiers, key) = keystroke.strip_suffix("--").map_or_else(
        || keystroke.rsplit_once('-').unwrap_or(("", keystroke)),
        |modifiers| (modifiers, "-"),
    );
    (
        modifiers
            .split('-')
            .filter(|part| !part.is_empty())
            .collect(),
        key,
    )
}

/// Rewrites a shortcut into the keystrokes GPUI listens for under `style`.
///
/// `secondary` and `cmd` become the style's main modifier. `super` and
/// `win` always stay the Super key. An empty binding stays empty.
pub fn resolve_binding(binding: &str, style: KeyStyle) -> String {
    binding
        .split_whitespace()
        .map(|keystroke| {
            let (modifiers, key) = split_keystroke(keystroke);
            let mut resolved: Vec<String> = Vec::with_capacity(modifiers.len() + 1);
            for modifier in modifiers {
                let name = match modifier.to_ascii_lowercase().as_str() {
                    "secondary" | "cmd" => style.command_modifier().to_owned(),
                    "super" | "win" => String::from("super"),
                    "control" => String::from("ctrl"),
                    "option" => String::from("alt"),
                    other => other.to_owned(),
                };
                if !resolved.contains(&name) {
                    resolved.push(name);
                }
            }
            resolved.push(key.to_owned());
            resolved.join("-")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether two bindings mean the same keystrokes under `style` (`cmd-s` and `secondary-s`).
pub fn same_binding(left: &str, right: &str, style: KeyStyle) -> bool {
    let canonical = |binding: &str| {
        resolve_binding(binding, style)
            .split(' ')
            .map(|keystroke| {
                let (mut modifiers, key) = split_keystroke(keystroke);
                modifiers.sort_unstable();
                format!("{}-{key}", modifiers.join("-"))
            })
            .collect::<Vec<_>>()
    };
    canonical(left) == canonical(right)
}

/// Converts a captured live GPUI [`Keystroke`] into a binding string for `config.toml` (e.g.
/// `"cmd-shift-p"`). Returns `None` for bare modifier presses.
///
/// The platform key is written as `cmd` where it is the main modifier, so the override also works
/// on a Mac, and as `super` under [`KeyStyle::LinuxCtrl`], where `cmd` would mean Ctrl.
pub(super) fn captured_binding(keystroke: &Keystroke, style: KeyStyle) -> Option<String> {
    let key = keystroke.key.trim().to_ascii_lowercase();
    if key.is_empty()
        || matches!(
            key.as_str(),
            "shift"
                | "control"
                | "ctrl"
                | "alt"
                | "option"
                | "platform"
                | "command"
                | "cmd"
                | "meta"
                | "super"
                | "win"
                | "fn"
                | "capslock"
        )
    {
        return None;
    }

    let mut parts: Vec<&str> = Vec::with_capacity(6);
    if keystroke.modifiers.control {
        parts.push("ctrl");
    }
    if keystroke.modifiers.platform {
        parts.push(if style == KeyStyle::LinuxCtrl {
            "super"
        } else {
            "cmd"
        });
    }
    if keystroke.modifiers.alt {
        parts.push("alt");
    }
    if keystroke.modifiers.shift {
        parts.push("shift");
    }
    if keystroke.modifiers.function {
        parts.push("fn");
    }
    parts.push(&key);
    Some(parts.join("-"))
}

/// Formats a binding for display: `"⌘⇧P"` on macOS, `"Ctrl+Shift+P"` or `"Super+Shift+P"` on
/// Linux. A chord shows each keystroke, separated by a space. An empty binding is `"Unbound"`.
pub fn format_binding(binding: &str, style: KeyStyle) -> String {
    let trimmed = binding.trim();
    if trimmed.is_empty() {
        return String::from(tr!("shortcuts.labels.unbound"));
    }
    if style == KeyStyle::Mac {
        return trimmed
            .split_whitespace()
            .map(mac_keystroke_label)
            .collect::<Vec<_>>()
            .join(" ");
    }
    resolve_binding(trimmed, style)
        .split(' ')
        .map(linux_keystroke_label)
        .collect::<Vec<_>>()
        .join(" ")
}

/// One keystroke as a macOS glyph badge (`⌥⌘[`), modifiers in the order they were written.
fn mac_keystroke_label(keystroke: &str) -> String {
    let (modifiers, key) = split_keystroke(keystroke);
    let mut out = String::new();
    for part in modifiers {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => out.push('⌃'),
            "alt" | "option" => out.push('⌥'),
            "shift" => out.push('⇧'),
            "cmd" | "super" | "win" | "secondary" => out.push('⌘'),
            "fn" => out.push_str("fn "),
            other => {
                out.push_str(other);
                out.push('-');
            }
        }
    }
    let key_label = match key.to_ascii_lowercase().as_str() {
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "enter" | "return" => "↩".to_owned(),
        "backspace" => "⌫".to_owned(),
        "delete" => "⌦".to_owned(),
        "tab" => "⇥".to_owned(),
        "escape" => "Esc".to_owned(),
        "space" => "Space".to_owned(),
        other => other.to_ascii_uppercase(),
    };
    out.push_str(&key_label);
    out
}

/// One resolved keystroke as Linux text (`Ctrl+Alt+R`), modifiers in a fixed order.
fn linux_keystroke_label(keystroke: &str) -> String {
    let (modifiers, key) = split_keystroke(keystroke);
    let has = |name: &str| modifiers.iter().any(|part| part.eq_ignore_ascii_case(name));
    let mut parts: Vec<String> = Vec::with_capacity(5);
    for (name, label) in [
        ("ctrl", "Ctrl"),
        ("super", "Super"),
        ("alt", "Alt"),
        ("shift", "Shift"),
        ("fn", "Fn"),
    ] {
        if has(name) {
            parts.push(label.to_owned());
        }
    }
    parts.push(match key.to_ascii_lowercase().as_str() {
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "enter" | "return" => "Enter".to_owned(),
        "backspace" => "Backspace".to_owned(),
        "delete" => "Delete".to_owned(),
        "tab" => "Tab".to_owned(),
        "escape" => "Esc".to_owned(),
        "space" => "Space".to_owned(),
        "pageup" => "PgUp".to_owned(),
        "pagedown" => "PgDn".to_owned(),
        "home" => "Home".to_owned(),
        "end" => "End".to_owned(),
        other => other.to_ascii_uppercase(),
    });
    parts.join("+")
}

/// Label of the modifier held for a "command click" (`⌘Click`, `Ctrl+Click`): Cmd on macOS and
/// Ctrl on Linux in both styles, because Linux desktops use Super+click to move windows.
pub(super) const fn click_modifier_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    }
}

/// Whether the platform's command-click modifier is held.
pub const fn is_command_click(modifiers: Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.control
    }
}

#[cfg(test)]
mod tests;
