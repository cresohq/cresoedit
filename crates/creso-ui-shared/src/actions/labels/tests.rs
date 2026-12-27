use std::collections::BTreeMap;

use creso_core::KeymapPreset;

use super::{Labels, render_template};
use crate::actions::style::KeyStyle;

fn render(template: &str, style: KeyStyle) -> String {
    render_template(template, style, KeymapPreset::Default, &BTreeMap::new())
}

#[test]
fn catalog_shortcuts_are_shown_in_the_style() {
    let template = "Hide Agent Dock ({toggle_agent_dock})";
    assert_eq!(render(template, KeyStyle::Mac), "Hide Agent Dock (⌘L)");
    assert_eq!(
        render(template, KeyStyle::LinuxCtrl),
        "Hide Agent Dock (Ctrl+L)"
    );
    assert_eq!(
        render(template, KeyStyle::LinuxSuper),
        "Hide Agent Dock (Super+L)"
    );

    let template = "{quick_open} Find File · {toggle_terminal} Terminal";
    assert_eq!(
        render(template, KeyStyle::Mac),
        "⌘T Find File · ⌘Y Terminal"
    );
    // Toggle Terminal has its own Linux default.
    assert_eq!(
        render(template, KeyStyle::LinuxCtrl),
        "Ctrl+T Find File · Ctrl+J Terminal"
    );
}

#[test]
fn fixed_keys_and_command_clicks_are_shown_in_the_style() {
    let template = "Ask first ({key:secondary-z} can undo)";
    assert_eq!(render(template, KeyStyle::Mac), "Ask first (⌘Z can undo)");
    assert_eq!(
        render(template, KeyStyle::LinuxCtrl),
        "Ask first (Ctrl+Z can undo)"
    );
    assert_eq!(
        render(template, KeyStyle::LinuxSuper),
        "Ask first (Super+Z can undo)"
    );
    let text = render("{click}Click / {go_to_definition}", KeyStyle::LinuxCtrl);
    if cfg!(target_os = "macos") {
        assert_eq!(text, "⌘Click / F12");
    } else {
        assert_eq!(text, "Ctrl+Click / F12");
    }
}

#[test]
fn overrides_replace_the_default_label() {
    let mut overrides = BTreeMap::new();
    overrides.insert(
        String::from("toggle_sidebar"),
        vec![String::from(" cmd-alt-b ")],
    );
    let template = "Press {toggle_sidebar} to show or hide the sidebar";
    assert_eq!(
        render_template(template, KeyStyle::Mac, KeymapPreset::Default, &overrides),
        "Press ⌘⌥B to show or hide the sidebar"
    );
    assert_eq!(
        render_template(
            template,
            KeyStyle::LinuxCtrl,
            KeymapPreset::Default,
            &overrides
        ),
        "Press Ctrl+Alt+B to show or hide the sidebar"
    );
}

#[test]
fn unbound_shortcuts_leave_no_empty_parentheses() {
    let mut overrides = BTreeMap::new();
    overrides.insert(String::from("toggle_agent_dock"), Vec::new());
    assert_eq!(
        render_template(
            "Hide Agent Dock ({toggle_agent_dock})",
            KeyStyle::Mac,
            KeymapPreset::Default,
            &overrides
        ),
        "Hide Agent Dock"
    );
    assert_eq!(
        render_template(
            "Dock: {toggle_agent_dock} or {toggle_agent_fullscreen}.",
            KeyStyle::Mac,
            KeymapPreset::Default,
            &overrides
        ),
        "Dock: Unbound or ⌘I."
    );
    // Unknown ids read as unbound instead of leaking the placeholder.
    assert_eq!(render("Run ({no_such_shortcut})", KeyStyle::Mac), "Run");
    assert_eq!(
        render("运行（{no_such_shortcut}）。", KeyStyle::Mac),
        "运行。"
    );
}

#[test]
fn text_without_placeholders_is_unchanged() {
    for text in ["", "Plain text", "Unclosed {brace stays", "a } b"] {
        assert_eq!(render(text, KeyStyle::LinuxCtrl), text);
    }
}

#[test]
fn the_preset_picks_the_default_label() {
    let template = "Press {toggle_sidebar} to show or hide the sidebar";
    let overrides = BTreeMap::new();
    assert_eq!(
        render_template(
            template,
            KeyStyle::LinuxCtrl,
            KeymapPreset::Default,
            &overrides
        ),
        "Press Ctrl+B to show or hide the sidebar"
    );
    assert_eq!(
        render_template(
            template,
            KeyStyle::LinuxCtrl,
            KeymapPreset::Emacs,
            &overrides
        ),
        "Press Ctrl+X D to show or hide the sidebar"
    );
}

/// Regression for #358: with the same template, overrides, and style, a change of the preset
/// alone must not return the text cached for the other preset.
#[test]
fn cached_labels_follow_a_change_of_preset_in_both_directions() {
    let template = "{toggle_sidebar} Sidebar";
    let mut labels = Labels::default();
    let style = KeyStyle::LinuxCtrl;
    let default_text = labels.text(template, style, KeymapPreset::Default);
    assert_eq!(default_text.as_ref(), "Ctrl+B Sidebar");
    let emacs_text = labels.text(template, style, KeymapPreset::Emacs);
    assert_eq!(emacs_text.as_ref(), "Ctrl+X D Sidebar");
    assert_eq!(
        labels.text(template, style, KeymapPreset::Default),
        default_text
    );
    // Unchanged style and preset keep using the cache.
    assert_eq!(
        labels.text(template, style, KeymapPreset::Default),
        default_text
    );
}
