//! Effective EditorConfig properties for a path.

use std::collections::HashMap;
use std::path::{Component, Path};
use std::sync::Arc;

use creso_core::LineEnding;

use super::parse::EditorConfigFile;

/// Largest accepted `indent_size` / `tab_width`; larger values are ignored.
const MAX_WIDTH: usize = 64;

/// `indent_style`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentStyle {
    /// Indent with tab characters.
    Tab,
    /// Indent with spaces.
    Space,
}

/// Effective indentation an editor should use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indentation {
    /// Columns per indentation level (and per tab character).
    pub size: usize,
    /// Indent with tab characters instead of spaces.
    pub hard_tabs: bool,
}

/// The supported EditorConfig properties after resolution (`None` = not set).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorConfigProperties {
    pub indent_style: Option<IndentStyle>,
    /// Columns per indentation level (`indent_size = tab` resolved through `tab_width`).
    pub indent_size: Option<usize>,
    pub tab_width: Option<usize>,
    /// `end_of_line`; `cr` is not supported by the editor and stays `None`.
    pub end_of_line: Option<LineEnding>,
    pub insert_final_newline: Option<bool>,
    pub trim_trailing_whitespace: Option<bool>,
}

impl EditorConfigProperties {
    /// Builds properties from raw lowercase `key -> value` pairs, applying the spec defaults:
    /// `indent_style = tab` implies `indent_size = tab`, `indent_size = tab` uses `tab_width`,
    /// and `tab_width` defaults to a numeric `indent_size`.
    #[must_use]
    pub fn from_raw(raw: &HashMap<String, String>) -> Self {
        let get = |key: &str| raw.get(key).map(String::as_str);
        let indent_style = match get("indent_style") {
            Some("tab") => Some(IndentStyle::Tab),
            Some("space") => Some(IndentStyle::Space),
            _ => None,
        };
        let tab_width = get("tab_width").and_then(parse_width);
        let indent_is_tab = match get("indent_size") {
            Some("tab") => true,
            Some(_) => false,
            None => indent_style == Some(IndentStyle::Tab),
        };
        let indent_size = if indent_is_tab {
            tab_width
        } else {
            get("indent_size").and_then(parse_width)
        };
        Self {
            indent_style,
            indent_size,
            tab_width: tab_width.or(if indent_is_tab { None } else { indent_size }),
            end_of_line: match get("end_of_line") {
                Some("lf") => Some(LineEnding::Lf),
                Some("crlf") => Some(LineEnding::Crlf),
                _ => None,
            },
            insert_final_newline: get("insert_final_newline").and_then(parse_bool),
            trim_trailing_whitespace: get("trim_trailing_whitespace").and_then(parse_bool),
        }
    }

    /// Whether no supported property is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The indentation to use, or `None` when the file sets nothing about indentation.
    /// `default_size` fills in a width when only `indent_style` is set.
    #[must_use]
    pub fn indentation(&self, default_size: usize) -> Option<Indentation> {
        if self.indent_style.is_none() && self.indent_size.is_none() && self.tab_width.is_none() {
            return None;
        }
        let hard_tabs = self.indent_style == Some(IndentStyle::Tab);
        // The editor has one width for the indent step and the tab display. With explicit
        // spaces, `tab_width` (how wide stray tabs display) must not change the indent step;
        // otherwise a lone `tab_width` still sets how wide tabs display.
        let size = match self.indent_style {
            Some(IndentStyle::Tab) => self.tab_width.or(self.indent_size),
            Some(IndentStyle::Space) => self.indent_size,
            None => self.indent_size.or(self.tab_width),
        };
        Some(Indentation {
            size: size.unwrap_or(default_size),
            hard_tabs,
        })
    }
}

fn parse_width(value: &str) -> Option<usize> {
    value
        .parse::<usize>()
        .ok()
        .filter(|width| (1..=MAX_WIDTH).contains(width))
}

fn parse_bool(value: &str) -> Option<bool> {
    match value {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// Resolves the effective properties for `path` (an absolute file path).
///
/// `load(dir)` returns the parsed `.editorconfig` of `dir`, if any. Directories are visited from
/// the file's directory upwards until a file with `root = true`; files closer to `path` and
/// later sections override earlier ones. A value of `unset` removes a property.
pub fn resolve_properties(
    path: &Path,
    mut load: impl FnMut(&Path) -> Option<Arc<EditorConfigFile>>,
) -> EditorConfigProperties {
    let mut chain = Vec::new();
    for dir in path.ancestors().skip(1) {
        if let Some(file) = load(dir) {
            let root = file.root;
            chain.push((dir, file));
            if root {
                break;
            }
        }
    }
    let mut raw: HashMap<String, String> = HashMap::new();
    for (dir, file) in chain.iter().rev() {
        let Some(relative) = relative_glob_path(path, dir) else {
            continue;
        };
        for section in &file.sections {
            if !section.glob.matches(&relative) {
                continue;
            }
            for (key, value) in &section.properties {
                if value == "unset" {
                    raw.remove(key);
                } else {
                    raw.insert(key.clone(), value.clone());
                }
            }
        }
    }
    EditorConfigProperties::from_raw(&raw)
}

/// `path` relative to `dir`, joined with `/`.
fn relative_glob_path(path: &Path, dir: &Path) -> Option<String> {
    let relative = path.strip_prefix(dir).ok()?;
    let parts: Vec<String> = relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[cfg(test)]
mod tests;
