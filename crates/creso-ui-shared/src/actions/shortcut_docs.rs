//! Keeps the shortcut tables of the user documentation (`docs/user/keyboard-shortcuts.md`) in
//! step with [`SHORTCUT_SPECS`] and the default keys of every style and keymap preset.
//!
//! The tables between the markers are generated. After changing a shortcut, run
//! `CRESO_UPDATE_DOCS=1 cargo test -p creso-ui-shared shortcut_docs` to rewrite them.

use creso_core::KeymapPreset;

use super::defaults::default_keys_in;
use super::{KeyStyle, SHORTCUT_SPECS, ShortcutSpec, format_binding};

/// The shortcut reference.
const SHORTCUTS_DOC: &str = include_str!("../../../../docs/user/keyboard-shortcuts.md");
/// Path of the shortcut reference from this crate's folder.
const SHORTCUTS_DOC_PATH: &str = "../../docs/user/keyboard-shortcuts.md";
const BEGIN: &str = "<!-- generated shortcuts: begin -->\n";
const END: &str = "<!-- generated shortcuts: end -->";

/// Keys of `spec` as shown in menus, each in backticks, or `—` without any.
fn keys(spec: &ShortcutSpec, style: KeyStyle, preset: KeymapPreset) -> String {
    let keys = default_keys_in(spec, style, preset);
    if keys.is_empty() {
        return String::from("—");
    }
    keys.iter()
        .map(|key| format!("`{}`", format_binding(key, style)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The generated part of the reference: one table per category, then the Emacs changes.
fn generated() -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut category = None;
    for spec in SHORTCUT_SPECS {
        if category != Some(spec.category) {
            category = Some(spec.category);
            parts.push(format!(
                "\n### {}\n\n| Action | Id | macOS | Linux |\n|---|---|---|---|\n",
                spec.category.english()
            ));
        }
        parts.push(format!(
            "| {} | `{}` | {} | {} |\n",
            spec.label.english(),
            spec.id,
            keys(spec, KeyStyle::Mac, KeymapPreset::Default),
            keys(spec, KeyStyle::LinuxCtrl, KeymapPreset::Default),
        ));
    }
    parts.push(String::from(concat!(
        "\n## Emacs keymap preset\n\n",
        "With **Keymap preset → Emacs** these actions get these keys (all other actions keep ",
        "their defaults). `M-` is Alt (Option on a Mac). Terminal panes keep sending these keys ",
        "to the shell.\n\n",
        "| Action | Id | macOS | Linux |\n|---|---|---|---|\n",
    )));
    for spec in SHORTCUT_SPECS {
        let mac = keys(spec, KeyStyle::Mac, KeymapPreset::Emacs);
        let linux = keys(spec, KeyStyle::LinuxCtrl, KeymapPreset::Emacs);
        if mac != keys(spec, KeyStyle::Mac, KeymapPreset::Default)
            || linux != keys(spec, KeyStyle::LinuxCtrl, KeymapPreset::Default)
        {
            parts.push(format!(
                "| {} | `{}` | {mac} | {linux} |\n",
                spec.label.english(),
                spec.id
            ));
        }
    }
    parts.concat()
}

/// The part of `doc` between the markers.
fn generated_part(doc: &str) -> Option<&str> {
    let start = doc.find(BEGIN)? + BEGIN.len();
    let end = doc.get(start..)?.find(END)? + start;
    doc.get(start..end)
}

#[expect(
    clippy::disallowed_methods,
    reason = "test-only rewrite of the documentation file, opted in with CRESO_UPDATE_DOCS"
)]
fn rewrite_doc(expected: &str) -> std::io::Result<()> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SHORTCUTS_DOC_PATH);
    let doc = std::fs::read_to_string(&path)?;
    let Some(start) = doc.find(BEGIN).map(|start| start + BEGIN.len()) else {
        return Err(std::io::Error::other("missing begin marker"));
    };
    let Some(end) = doc.get(start..).and_then(|rest| rest.find(END)) else {
        return Err(std::io::Error::other("missing end marker"));
    };
    let mut updated = String::with_capacity(doc.len());
    updated.push_str(doc.get(..start).unwrap_or_default());
    updated.push_str(expected);
    updated.push_str(doc.get(start + end..).unwrap_or_default());
    std::fs::write(path, updated)
}

#[test]
fn shortcut_reference_lists_every_action_with_its_default_keys() -> std::io::Result<()> {
    let expected = generated();
    if std::env::var_os("CRESO_UPDATE_DOCS").is_some() {
        rewrite_doc(&expected)?;
        return Ok(());
    }
    assert!(
        generated_part(SHORTCUTS_DOC) == Some(expected.as_str()),
        "docs/user/keyboard-shortcuts.md is out of date. Run \
         `CRESO_UPDATE_DOCS=1 cargo test -p creso-ui-shared shortcut_docs`."
    );
    Ok(())
}

#[test]
fn every_action_id_appears_in_the_reference() {
    let part = generated_part(SHORTCUTS_DOC).unwrap_or_default();
    for spec in SHORTCUT_SPECS {
        assert!(
            part.contains(&format!("| `{}` |", spec.id)),
            "{} is missing",
            spec.id
        );
    }
}
