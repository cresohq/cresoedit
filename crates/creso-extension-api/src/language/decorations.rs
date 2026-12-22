//! Editor decorations from language tools (capability [`DECORATIONS_CAPABILITY`]).
//!
//! Gutter icons, background highlights, underlines and short inline hints mark up text without
//! reporting problems, for example test coverage, TODO highlighting or type hints.
//!
//! A `[[language_tools]]` entry declares `decorations = true`. The host negotiates the
//! capability only while **Settings → Editor → Extension decorations** is on.
//!
//! Reports ([`super::Report`]) carry `decorations`: [`DecorationSet`]s for the document at the
//! request's revision. Each set has an id, a kind and items. A published set replaces the set
//! with the same id as a whole; an empty set removes it; sets the report does not name stay.
//! Until a newer report arrives, edits move the items along with the text; sets of an older
//! revision are dropped. [`super::OpenedParams::hidden_decorations`] names the sets the user
//! turned off: skip computing them, the host would not draw them.
//!
//! Colors are always theme [`Tone`]s, so every theme works. A set with a `command` makes its
//! gutter icons and hints clickable: the host runs that `[[commands]]` entry of the package
//! with the item's id in `Event::Command::item`.

use std::ops::Range;

use serde::{Deserialize, Serialize};

/// Optional capability: reports may carry [`DecorationSet`]s.
pub const DECORATIONS_CAPABILITY: &str = "language.decorations";
/// Most decoration sets per extension and document.
pub const MAX_DECORATION_SETS: usize = 8;
/// Most items in one set.
pub const MAX_DECORATION_ITEMS: usize = 10_000;
/// Longest inline hint text in bytes.
pub const MAX_HINT_TEXT: usize = 64;
/// Longest tooltip in bytes.
pub const MAX_DECORATION_TOOLTIP: usize = 1_024;
/// Longest item id in bytes.
pub const MAX_DECORATION_ITEM_ID: usize = 128;
/// Longest set title in bytes.
pub const MAX_DECORATION_TITLE: usize = 48;

/// A theme color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Tone {
    /// The theme's success color (green in most themes).
    Success,
    /// The theme's warning color.
    Warning,
    /// The theme's error color.
    Error,
    /// The theme's info color.
    Info,
    /// The theme's muted text color.
    Muted,
    /// The theme's accent color.
    Accent,
}

/// An icon from the fixed set the host draws in the gutter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum GutterIcon {
    /// A circle.
    Circle,
    /// A check mark.
    Check,
    /// A crossed circle.
    Cross,
    /// A warning triangle.
    Warning,
    /// An info circle.
    Info,
    /// A star.
    Star,
    /// A bookmark.
    Bookmark,
    /// A flag.
    Flag,
    /// A bug.
    Bug,
    /// A light bulb.
    Lightbulb,
    /// A plus sign.
    Plus,
    /// A minus sign.
    Minus,
}

/// How an underline is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum UnderlineStyle {
    /// A straight line.
    #[default]
    Solid,
    /// A dotted line.
    Dotted,
    /// A wavy line, like a spell checker.
    Wavy,
}

/// Where an inline hint stands relative to its offset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum HintSide {
    /// The hint precedes the text at the offset, like a parameter name before an argument.
    /// The cursor at the offset stands after the hint.
    Before,
    /// The hint follows the text before the offset, like a type after a name or a note at
    /// the end of a line. The cursor at the offset stands before the hint.
    #[default]
    After,
}

/// An icon in the gutter of one line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct GutterMark {
    /// Zero-based line.
    pub line: usize,
    /// The icon.
    pub icon: GutterIcon,
    /// Its color.
    pub tone: Tone,
    /// Shown while the pointer rests on the icon, at most [`MAX_DECORATION_TOOLTIP`] bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    /// Sent with the set's command when the icon is clicked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// A background highlight of a range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Highlight {
    /// A non-empty byte range.
    pub range: Range<usize>,
    /// Its color, drawn faintly behind the text.
    pub tone: Tone,
}

/// An underline of a range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Underline {
    /// A non-empty byte range.
    pub range: Range<usize>,
    /// Its color.
    pub tone: Tone,
    /// How it is drawn.
    #[serde(default)]
    pub style: UnderlineStyle,
}

/// A short text shown between characters or at the end of a line. It is not part of the
/// document: the cursor, selections and copied text skip it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct InlineHint {
    /// Byte offset where the hint stands.
    pub offset: usize,
    /// One line of at most [`MAX_HINT_TEXT`] bytes.
    pub text: String,
    /// Whether it precedes or follows the offset.
    #[serde(default)]
    pub side: HintSide,
    /// Its color.
    pub tone: Tone,
    /// Shown while the pointer rests on the hint, at most [`MAX_DECORATION_TOOLTIP`] bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    /// Sent with the set's command when the hint is clicked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// The kind of a set and its items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", content = "items", rename_all = "snake_case")]
#[non_exhaustive]
pub enum DecorationItems {
    /// Gutter icons.
    Gutter(Vec<GutterMark>),
    /// Background highlights.
    Background(Vec<Highlight>),
    /// Underlines.
    Underline(Vec<Underline>),
    /// Inline hints.
    InlineHint(Vec<InlineHint>),
}

impl DecorationItems {
    /// How many items there are.
    pub const fn len(&self) -> usize {
        match self {
            Self::Gutter(items) => items.len(),
            Self::Background(items) => items.len(),
            Self::Underline(items) => items.len(),
            Self::InlineHint(items) => items.len(),
        }
    }

    /// Whether there are no items.
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A named set of decorations of one kind, for example `coverage` or `todo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct DecorationSet {
    /// Id of the set: lowercase ASCII letters, digits, `-` and `.`, starting with a letter.
    pub id: String,
    /// Name in the status bar menu, at most [`MAX_DECORATION_TITLE`] bytes; the id when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Local id of a `[[commands]]` entry of the package that a click on a gutter icon or hint
    /// of this set runs, with the item's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The kind and the items, at most [`MAX_DECORATION_ITEMS`].
    #[serde(flatten)]
    pub items: DecorationItems,
}

impl DecorationSet {
    /// Checks the limits for a document of `length` bytes. Character boundaries and line
    /// numbers are checked by the host, which has the text.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self, length: usize) -> Result<(), &'static str> {
        if !crate::session::valid_name(&self.id) {
            return Err("invalid decoration set id");
        }
        if self
            .title
            .as_deref()
            .is_some_and(|title| !super::valid_line(title, MAX_DECORATION_TITLE))
        {
            return Err("invalid decoration set title");
        }
        if self
            .command
            .as_deref()
            .is_some_and(|command| !crate::session::valid_name(command))
        {
            return Err("invalid decoration command");
        }
        if self.items.len() > MAX_DECORATION_ITEMS {
            return Err("too many decorations in one set");
        }
        let range = |range: &Range<usize>| range.start < range.end && range.end <= length;
        match &self.items {
            DecorationItems::Gutter(items) => items
                .iter()
                .try_for_each(|item| check_extras(item.tooltip.as_deref(), item.id.as_deref())),
            DecorationItems::Background(items) => {
                if items.iter().all(|item| range(&item.range)) {
                    Ok(())
                } else {
                    Err("decoration range outside the document")
                }
            }
            DecorationItems::Underline(items) => {
                if items.iter().all(|item| range(&item.range)) {
                    Ok(())
                } else {
                    Err("decoration range outside the document")
                }
            }
            DecorationItems::InlineHint(items) => items.iter().try_for_each(|item| {
                if item.offset > length {
                    return Err("hint outside the document");
                }
                if !super::valid_line(&item.text, MAX_HINT_TEXT) {
                    return Err("invalid hint text");
                }
                check_extras(item.tooltip.as_deref(), item.id.as_deref())
            }),
        }
    }

    /// The name to show for the set.
    pub fn display_title(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.id)
    }
}

/// Checks a list of published sets: at most [`MAX_DECORATION_SETS`], unique ids, each valid.
///
/// # Errors
/// Names the first broken rule.
pub fn validate_sets(sets: &[DecorationSet], length: usize) -> Result<(), &'static str> {
    if sets.len() > MAX_DECORATION_SETS {
        return Err("too many decoration sets");
    }
    let mut ids = std::collections::HashSet::new();
    for set in sets {
        if !ids.insert(set.id.as_str()) {
            return Err("repeated decoration set id");
        }
        set.validate(length)?;
    }
    Ok(())
}

fn check_extras(tooltip: Option<&str>, id: Option<&str>) -> Result<(), &'static str> {
    if tooltip
        .is_some_and(|tooltip| tooltip.trim().is_empty() || tooltip.len() > MAX_DECORATION_TOOLTIP)
    {
        return Err("invalid decoration tooltip");
    }
    if id.is_some_and(|id| !super::valid_line(id, MAX_DECORATION_ITEM_ID)) {
        return Err("invalid decoration item id");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
