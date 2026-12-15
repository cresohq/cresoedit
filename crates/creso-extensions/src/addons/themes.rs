//! Color theme packages (`kind = "theme"`): data-only archives of theme JSON files.
//!
//! The files use the format of the built-in themes (`crates/creso-ui/themes/*.json`). This
//! module checks their structure on install; the UI turns them into schemes when the picker or
//! the active theme needs them.

use std::collections::{BTreeMap, HashSet};

use serde::Deserialize;

use super::manifest::field;
use super::{AddonError, AddonManifest};

/// Most theme files one package can name.
pub(super) const MAX_FILES: usize = 16;
/// Largest theme file in bytes.
pub(super) const MAX_FILE: usize = 256 * 1024;
/// Most themes in one file.
const MAX_THEMES_PER_FILE: usize = 16;
/// Longest theme name in bytes.
const MAX_NAME: usize = 64;

/// A `[[themes]]` entry of the manifest.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ThemeContribution {
    /// Path of the theme JSON file inside the package, for example `themes/night.json`.
    pub file: String,
}

/// One theme file read from an installed package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeSource {
    /// Path inside the package, as written in the manifest.
    pub file: String,
    /// The JSON text, already checked on install.
    pub json: String,
}

#[derive(Deserialize)]
struct FileShape {
    themes: Vec<ThemeShape>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Light,
    Dark,
}

/// The fields the UI reads again; here they are parsed to reject bad values.
#[derive(Deserialize)]
#[expect(dead_code, reason = "fields are only checked while deserializing")]
struct ThemeShape {
    name: String,
    mode: Mode,
    colors: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    category: Option<creso_core::theme::ThemeCategory>,
    #[serde(default)]
    active_tab_accent: Option<String>,
    #[serde(default)]
    terminal_ansi: Option<[creso_core::theme::Rgb24; 16]>,
}

/// Whether `path` is a safe relative path to a `.json` file such as `themes/night.json`.
fn valid_path(path: &str) -> bool {
    path.len() <= 128
        && path
            .strip_suffix(".json")
            .is_some_and(|stem| !stem.is_empty())
        && !path.starts_with('/')
        && path.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
}

/// Whether `text` is a `#RGB`, `#RGBA`, `#RRGGBB` or `#RRGGBBAA` color.
fn valid_color(text: &str) -> bool {
    text.strip_prefix('#').is_some_and(|hex| {
        matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

/// Checks the `[[themes]]` entries of a `kind = "theme"` manifest.
pub(super) fn validate_manifest(manifest: &AddonManifest) -> Result<(), AddonError> {
    let themes = &manifest.themes;
    if themes.is_empty() || themes.len() > MAX_FILES {
        return Err(field(
            "themes",
            format!("list 1 to {MAX_FILES} theme files"),
        ));
    }
    let mut seen = HashSet::new();
    for (index, theme) in themes.iter().enumerate() {
        if !valid_path(&theme.file) {
            return Err(field(
                format!("themes[{index}].file"),
                "use a relative path of letters, digits, `-`, `_` and `.` ending in `.json`",
            ));
        }
        if !seen.insert(theme.file.as_str()) {
            return Err(field(
                format!("themes[{index}].file"),
                format!("`{}` is listed twice", theme.file),
            ));
        }
    }
    if manifest.platform.is_some()
        || !manifest.commands.is_empty()
        || manifest.editor_access != super::EditorAccess::None
    {
        return Err(AddonError::Invalid("invalid theme package"));
    }
    Ok(())
}

/// Checks one theme file: valid JSON in the built-in theme format with usable colors.
///
/// # Errors
/// Names the file and the first problem found.
pub(super) fn validate_file(file: &str, text: &str) -> Result<(), AddonError> {
    let fail = |reason: String| field(format!("themes `{file}`"), reason);
    if text.len() > MAX_FILE {
        return Err(AddonError::Size);
    }
    let shape: FileShape = serde_json::from_str(text).map_err(|error| fail(error.to_string()))?;
    if shape.themes.is_empty() || shape.themes.len() > MAX_THEMES_PER_FILE {
        return Err(fail(format!(
            "`themes` must hold 1 to {MAX_THEMES_PER_FILE} themes"
        )));
    }
    let mut names = HashSet::new();
    for theme in &shape.themes {
        let name = theme.name.trim();
        if name.is_empty() || theme.name.len() > MAX_NAME || name.chars().any(char::is_control) {
            return Err(fail(format!("a theme name must be 1 to {MAX_NAME} bytes")));
        }
        if !names.insert(theme.name.as_str()) {
            return Err(fail(format!("theme `{name}` appears twice")));
        }
        for required in ["background", "foreground"] {
            if !theme.colors.contains_key(required) {
                return Err(fail(format!("theme `{name}` has no `{required}` color")));
            }
        }
        for (key, value) in &theme.colors {
            if !value.as_str().is_some_and(valid_color) {
                return Err(fail(format!(
                    "theme `{name}`: color `{key}` must be a `#RRGGBB` or `#RRGGBBAA` string"
                )));
            }
        }
        if theme
            .active_tab_accent
            .as_deref()
            .is_some_and(|accent| !valid_color(accent))
        {
            return Err(fail(format!(
                "theme `{name}`: `active_tab_accent` must be a color"
            )));
        }
    }
    Ok(())
}
