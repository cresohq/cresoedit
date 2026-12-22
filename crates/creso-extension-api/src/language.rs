//! Language tools: linters, spell checkers and similar tools that watch the text of open files
//! and report problems (capability [`CAPABILITY`], optionally [`HOVER_CAPABILITY`]).
//!
//! A package declares its tools in `[[language_tools]]` of its manifest, with the file types they
//! handle and whether they need the full text or only the visible lines. When the first matching
//! file opens, the host starts the package's session if it does not run yet and opens every
//! matching file as a [`crate::session::Handle`]. The session ends when nothing uses it any
//! more: no open file, visible view or running command.
//!
//! Every request carries the document's handle and its revision, which grows with every edit:
//!
//! - [`method::OPENED`] with [`OpenedParams`]: a matching file opened. Answer with a [`Report`].
//! - [`method::CHANGED`] with [`ChangedParams`]: the text changed. The host combines edits and
//!   sends at most one message per document every 150 ms. Answer with a [`Report`].
//! - [`method::SAVED`] with [`SavedParams`]: the file was saved. Answer with a [`Report`].
//! - [`method::CLOSED`] without parameters: the file closed; its handle is released next.
//! - [`method::HOVER`] with [`HoverParams`] (only with [`HOVER_CAPABILITY`]): the pointer rests
//!   on a position. Answer with `null` or a [`Hover`].
//!
//! A [`Report`] holds the problems of the document at the request's revision. The host draws
//! them as underlines and gutter marks, lists them in its Problems view and shows their message
//! on hover. Reports for an older revision are dropped; until a new one arrives, edits move the
//! existing problems along with the text. A problem may offer up to [`MAX_FIXES`] quick fixes.
//! The host applies a fix as one undo step, and only while the text is still at the revision
//! the fix was reported for.
//!
//! A tool that needs longer, such as a bridge to a language server, answers these requests at
//! once with an empty [`Report`] and sends the problems later with
//! [`Notifier::publish`](crate::session::Notifier::publish) ([`PUBLISH_CAPABILITY`]).
//!
//! Tools may also offer completions and format documents (see [`assist`]), report color
//! literals that the host shows as swatches with a color picker (see [`colors`]), answer Go to
//! Definition, Find References and Rename Symbol (see [`navigation`]) and decorate the editor
//! with gutter icons, highlights, underlines and inline hints (see [`decorations`]).
//!
//! All ranges and offsets are UTF-8 byte offsets; both ends must be character boundaries.

pub mod assist;
mod build;
pub mod colors;
pub mod decorations;
pub mod navigation;
mod publish;

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::editors::Replacement;

pub use self::assist::{
    COMPLETION_CAPABILITY, CompleteParams, CompletionItem, Completions, FORMATTING_CAPABILITY,
    FormatParams, Formatted,
};
pub use self::colors::{
    COLORS_CAPABILITY, ColorDecoration, FormatColorParams, FormattedColor, MAX_COLORS,
};
pub use self::decorations::{DECORATIONS_CAPABILITY, DecorationItems, DecorationSet};
pub use self::navigation::{
    DEFINITION_CAPABILITY, FileEdit, Location, Locations, PositionParams, REFERENCES_CAPABILITY,
    RENAME_CAPABILITY, RenameParams, WorkspaceEdit,
};

/// Capability name in the session handshake; every language tool supports it.
pub const CAPABILITY: &str = "language.diagnostics";
/// Optional capability: the tool answers [`method::HOVER`].
pub const HOVER_CAPABILITY: &str = "language.hover";
/// Optional capability: the tool sends reports on its own with
/// [`Notifier::publish`](crate::session::Notifier::publish).
pub const PUBLISH_CAPABILITY: &str = "language.publish";
/// Most problems in one report.
pub const MAX_DIAGNOSTICS: usize = 1024;
/// Longest problem message in bytes.
pub const MAX_MESSAGE: usize = 1024;
/// Longest problem code in bytes.
pub const MAX_CODE: usize = 64;
/// Most quick fixes per problem.
pub const MAX_FIXES: usize = 8;
/// Longest quick fix title in bytes.
pub const MAX_FIX_TITLE: usize = 128;
/// Most text edits per quick fix.
pub const MAX_FIX_EDITS: usize = 64;
/// Longest hover text in bytes.
pub const MAX_HOVER: usize = 8 * 1024;

/// Request methods of the capability.
pub mod method {
    /// A matching file opened: [`super::OpenedParams`] → [`super::Report`].
    pub const OPENED: &str = "language.opened";
    /// The text changed: [`super::ChangedParams`] → [`super::Report`].
    pub const CHANGED: &str = "language.changed";
    /// The file was saved: [`super::SavedParams`] → [`super::Report`].
    pub const SAVED: &str = "language.saved";
    /// The file closed: no parameters → `null`.
    pub const CLOSED: &str = "language.closed";
    /// Text for a position: [`super::HoverParams`] → `null` or [`super::Hover`].
    pub const HOVER: &str = "language.hover";
    /// Completions at the cursor: [`super::CompleteParams`] → `null` or
    /// [`super::Completions`].
    pub const COMPLETE: &str = "language.complete";
    /// Format the document: [`super::FormatParams`] → `null` or [`super::Formatted`].
    pub const FORMAT: &str = "language.format";
    /// A new color for a literal: [`super::FormatColorParams`] → `null` or
    /// [`super::FormattedColor`].
    pub const FORMAT_COLOR: &str = "language.format-color";
    /// Go to Definition: [`super::PositionParams`] → `null` or [`super::Locations`].
    pub const DEFINITION: &str = "language.definition";
    /// Find References: [`super::PositionParams`] → `null` or [`super::Locations`].
    pub const REFERENCES: &str = "language.references";
    /// Rename Symbol: [`super::RenameParams`] → `null` or [`super::WorkspaceEdit`].
    pub const RENAME: &str = "language.rename";
}

/// What text a tool receives, from its `text` field in the manifest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum TextScope {
    /// The whole text on open, then every edit with its inserted text.
    Full,
    /// Only the visible lines on open and after every change or scroll; edits come as ranges.
    #[default]
    Visible,
}

/// A part of the document: the visible lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Excerpt {
    /// Where the part starts and ends in the document.
    pub range: Range<usize>,
    /// The text of that range.
    pub text: String,
}

/// Parameters of [`method::OPENED`]. The request's handle names the document from now on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct OpenedParams {
    /// Id of the `[[language_tools]]` entry that matched the file.
    pub tool: String,
    /// Absolute path, or `ssh://host/path` for a file of a remote project.
    pub path: String,
    /// Folder of the open project, in the same form as `path`. Absent without a project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Language key of the file, for example `rust` or `markdown`.
    pub language: String,
    /// Length of the text in bytes.
    pub length: usize,
    /// The whole text, for [`TextScope::Full`] tools.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The visible lines, for [`TextScope::Visible`] tools.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<Excerpt>,
    /// Whether the host draws this tool's decorations. Skip computing them when it does not;
    /// the host opens the document again when the user turns them on.
    #[serde(default = "drawn", skip_serializing_if = "Clone::clone")]
    pub decorations: bool,
    /// Ids of the decoration sets the user turned off for this extension: the host does not
    /// draw them, so the tool may skip them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_decorations: Vec<String>,
}

const fn drawn() -> bool {
    true
}

/// One edit, in order: replace `range` of the text before this edit with `new_len` bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Change {
    /// Replaced range in the text before this edit.
    pub range: Range<usize>,
    /// Length of the inserted text in bytes.
    pub new_len: usize,
    /// The inserted text, for [`TextScope::Full`] tools.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Parameters of [`method::CHANGED`]: everything since the previous message about the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct ChangedParams {
    /// Edits in order, each relative to the result of the previous one. Empty when only the
    /// visible lines moved, or when `text` replaces the whole document.
    pub changes: Vec<Change>,
    /// Length of the text after the changes, in bytes.
    pub length: usize,
    /// The whole new text, sent to [`TextScope::Full`] tools instead of edits that are too large.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The visible lines after the changes, for [`TextScope::Visible`] tools.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<Excerpt>,
}

/// Parameters of [`method::SAVED`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct SavedParams {
    /// Path the file was saved to.
    pub path: String,
}

/// Parameters of [`method::HOVER`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct HoverParams {
    /// Byte offset under the pointer.
    pub offset: usize,
}

/// Answer to [`method::HOVER`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Hover {
    /// Plain text or Markdown, at most [`MAX_HOVER`] bytes.
    pub text: String,
    /// Whether `text` is Markdown.
    #[serde(default)]
    pub markdown: bool,
}

impl Hover {
    /// Checks the limits.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.text.trim().is_empty() || self.text.len() > MAX_HOVER {
            return Err("invalid hover text");
        }
        Ok(())
    }
}

/// How serious a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Drawn in the theme's error color.
    Error,
    /// Drawn in the theme's warning color.
    Warning,
    /// Drawn in the theme's info color.
    Info,
    /// A suggestion, drawn faintly.
    Hint,
}

/// A text change the user can apply to a problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Fix {
    /// Menu entry, one line of at most [`MAX_FIX_TITLE`] bytes.
    pub title: String,
    /// Disjoint edits with increasing starts, relative to the report's revision.
    pub edits: Vec<Replacement>,
}

/// One problem in a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Diagnostic {
    /// Range the problem covers; empty ranges mark one character.
    pub range: Range<usize>,
    /// How serious it is.
    pub severity: Severity,
    /// Explanation shown on hover and in the Problems view, at most [`MAX_MESSAGE`] bytes.
    pub message: String,
    /// Short rule name, for example `trailing-whitespace`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Quick fixes, at most [`MAX_FIXES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<Fix>,
}

/// Answer to [`method::OPENED`], [`method::CHANGED`] and [`method::SAVED`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Report {
    /// All problems of the document at the request's revision, replacing earlier ones.
    /// `None` keeps the current problems.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<Vec<Diagnostic>>,
    /// All color literals of the document at the request's revision, in increasing order,
    /// replacing earlier ones (tools with `colors = true`). `None` keeps the current colors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<Vec<ColorDecoration>>,
    /// Decoration sets of the document at the request's revision (tools with
    /// `decorations = true`). Each replaces the set with the same id; an empty set removes it;
    /// sets not named stay. `None` keeps every set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decorations: Option<Vec<DecorationSet>>,
}

impl Report {
    /// A report that replaces all problems with `diagnostics`.
    pub const fn new(diagnostics: Vec<Diagnostic>) -> Self {
        Self {
            diagnostics: Some(diagnostics),
            colors: None,
            decorations: None,
        }
    }

    /// A report that replaces all colors with `colors` and keeps the problems.
    pub const fn colors(colors: Vec<ColorDecoration>) -> Self {
        Self {
            diagnostics: None,
            colors: Some(colors),
            decorations: None,
        }
    }

    /// Adds decoration sets to the report.
    #[must_use]
    pub fn with_decorations(mut self, sets: Vec<DecorationSet>) -> Self {
        self.decorations = Some(sets);
        self
    }

    /// Checks every limit for a document of `length` bytes. Character boundaries are checked by
    /// the host, which has the text.
    ///
    /// # Errors
    /// Names the first broken rule.
    pub fn validate(&self, length: usize) -> Result<(), &'static str> {
        if let Some(colors) = &self.colors {
            colors::validate_colors(colors, length)?;
        }
        if let Some(sets) = &self.decorations {
            decorations::validate_sets(sets, length)?;
        }
        let Some(diagnostics) = &self.diagnostics else {
            return Ok(());
        };
        if diagnostics.len() > MAX_DIAGNOSTICS {
            return Err("too many problems");
        }
        diagnostics
            .iter()
            .try_for_each(|diagnostic| diagnostic.validate(length))
    }
}

impl Diagnostic {
    /// Checks the limits for a document of `length` bytes.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self, length: usize) -> Result<(), &'static str> {
        if !valid_range(&self.range, length) {
            return Err("problem range outside the document");
        }
        if self.message.trim().is_empty() || self.message.len() > MAX_MESSAGE {
            return Err("invalid problem message");
        }
        if self
            .code
            .as_deref()
            .is_some_and(|code| !valid_line(code, MAX_CODE))
        {
            return Err("invalid problem code");
        }
        if self.fixes.len() > MAX_FIXES {
            return Err("too many fixes");
        }
        self.fixes.iter().try_for_each(|fix| fix.validate(length))
    }
}

impl Fix {
    /// Checks the limits for a document of `length` bytes.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self, length: usize) -> Result<(), &'static str> {
        if !valid_line(&self.title, MAX_FIX_TITLE) {
            return Err("invalid fix title");
        }
        if self.edits.is_empty() || self.edits.len() > MAX_FIX_EDITS {
            return Err("invalid number of fix edits");
        }
        if valid_edits(&self.edits, length) {
            Ok(())
        } else {
            Err("invalid fix edit range")
        }
    }
}

/// Checks that `edits` are disjoint, start in increasing order and lie within `length` bytes.
pub(crate) fn valid_edits(edits: &[Replacement], length: usize) -> bool {
    let mut previous: Option<&Range<usize>> = None;
    for edit in edits {
        if !valid_range(&edit.range, length)
            || previous
                .is_some_and(|prev| prev.end > edit.range.start || prev.start == edit.range.start)
        {
            return false;
        }
        previous = Some(&edit.range);
    }
    true
}

const fn valid_range(range: &Range<usize>, length: usize) -> bool {
    range.start <= range.end && range.end <= length
}

fn valid_line(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.len() <= max && !text.chars().any(char::is_control)
}

#[cfg(test)]
mod tests;
