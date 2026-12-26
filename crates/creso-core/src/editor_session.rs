//! Saved editor state of a window or project: the split panes with their tabs, and each file's
//! caret, selection, and scroll position.
//!
//! Stored in `session.toml` (per window) and `projects.toml` (per project) next to the plain
//! `open_files` list, which stays so older versions still restore the tabs. Older versions ignore
//! the new field; a damaged field reads as empty instead of failing the whole file.

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use crate::layout::DEFAULT_SPLIT_RATIO;

/// Orientation of a saved split, like [`crate::SplitAxis`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SavedAxis {
    /// Top/bottom rows.
    Horizontal,
    /// Left/right columns.
    Vertical,
}

/// One node of a saved split tree, stored in preorder: a split is followed by its first and then
/// its second child; a pane has no children.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutNode {
    /// Orientation for a split, `None` for a pane.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split: Option<SavedAxis>,
    /// Share of the first child in a split.
    pub ratio: f32,
    /// Files open as tabs in a pane, in tab order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<PathBuf>,
    /// Active tab of a pane.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<PathBuf>,
}

impl Default for LayoutNode {
    fn default() -> Self {
        Self {
            split: None,
            ratio: DEFAULT_SPLIT_RATIO,
            tabs: Vec::new(),
            active: None,
        }
    }
}

impl LayoutNode {
    /// A pane node with `tabs` and its `active` tab.
    pub fn pane(tabs: Vec<PathBuf>, active: Option<PathBuf>) -> Self {
        Self {
            tabs,
            active,
            ..Self::default()
        }
    }

    /// A split node; its two children follow it.
    pub fn split(axis: SavedAxis, ratio: f32) -> Self {
        Self {
            split: Some(axis),
            ratio,
            ..Self::default()
        }
    }
}

/// Where a file's caret, selection, and viewport were. Lines and columns are 0-based; columns
/// count characters.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FileView {
    /// The file.
    pub path: PathBuf,
    /// Caret line.
    pub line: u32,
    /// Caret column.
    pub column: u32,
    /// Line of the selection's other end, when text was selected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_line: Option<u32>,
    /// Column of the selection's other end, when text was selected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_column: Option<u32>,
    /// Vertical scroll offset in logical pixels.
    pub scroll_top: u32,
}

impl FileView {
    /// The caret as `(line, column)`.
    pub const fn caret(&self) -> (u32, u32) {
        (self.line, self.column)
    }

    /// The selection's other end; the caret when nothing was selected.
    pub const fn anchor(&self) -> (u32, u32) {
        match (self.anchor_line, self.anchor_column) {
            (Some(line), Some(column)) => (line, column),
            _ => self.caret(),
        }
    }

    /// Whether this is the start of the file with nothing selected or scrolled.
    pub fn is_origin(&self) -> bool {
        self.caret() == (0, 0) && self.anchor() == (0, 0) && self.scroll_top == 0
    }
}

/// Moves a saved `(line, column)` into a file of `line_count` lines: a line past the end becomes
/// the end of the last line. Columns past a line's end are left for the editor to clamp.
pub fn clamp_point(point: (u32, u32), line_count: usize) -> (u32, u32) {
    let (line, column) = point;
    let last = u32::try_from(line_count.saturating_sub(1)).unwrap_or(u32::MAX);
    if line > last {
        (last, u32::MAX)
    } else {
        (line, column)
    }
}

/// The saved scroll position for an editor's vertical offset (`<= 0`, in pixels).
pub fn scroll_top_from_offset(offset_y: f64) -> u32 {
    let top = (-offset_y).round();
    if !top.is_finite() || top <= 0.0 {
        return 0;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "positive, finite, and capped at u32::MAX"
    )]
    let top = top.min(f64::from(u32::MAX)) as u32;
    top
}

/// The editor's vertical offset for a saved scroll position.
pub fn offset_from_scroll_top(scroll_top: u32) -> f64 {
    -f64::from(scroll_top)
}

/// Saved split layout and file positions of a window or project.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSession {
    /// Split tree in preorder (see [`LayoutNode`]). Empty without a split: a single pane is
    /// what `open_files` and the active file already describe.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layout: Vec<LayoutNode>,
    /// Index of the focused pane among the pane nodes of `layout`.
    pub focused_pane: usize,
    /// Caret and scroll position of each open file that has moved from the start.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileView>,
}

impl EditorSession {
    /// Whether nothing was saved.
    pub const fn is_empty(&self) -> bool {
        self.layout.is_empty() && self.files.is_empty()
    }

    /// The saved position of `path`.
    pub fn file_view(&self, path: &Path) -> Option<&FileView> {
        self.files.iter().find(|view| view.path == path)
    }

    /// Whether the panes and tabs are the same, ignoring file positions.
    pub fn same_layout(&self, other: &Self) -> bool {
        self.layout == other.layout && self.focused_pane == other.focused_pane
    }

    /// Rewrites every path for a renamed folder.
    pub fn follow_folder_move(&mut self, moved: &crate::FolderMove) {
        for node in &mut self.layout {
            for path in node.tabs.iter_mut().chain(&mut node.active) {
                moved.apply(path);
            }
        }
        for view in &mut self.files {
            moved.apply(&mut view.path);
        }
    }

    /// Leaves out every tab, active tab, and file position whose path is not valid UTF-8.
    ///
    /// Text formats such as TOML can only store UTF-8 paths; dropping the few that are not keeps
    /// the rest of the session writable.
    pub fn retain_utf8_paths(&mut self) {
        for node in &mut self.layout {
            node.tabs.retain(|path| path.to_str().is_some());
            if node
                .active
                .as_deref()
                .is_some_and(|path| path.to_str().is_none())
            {
                node.active = None;
            }
        }
        self.files.retain(|view| view.path.to_str().is_some());
    }
}

/// Reads a field written by any version: a value that does not parse reads as the default, so a
/// damaged or newer layout never costs the rest of the file.
///
/// # Errors
///
/// Only when the TOML itself cannot be read, which the surrounding parse reports anyway.
pub fn deserialize_lenient<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = toml::Value::deserialize(deserializer)?;
    Ok(value.try_into().unwrap_or_else(|err| {
        tracing::warn!(%err, "Ignoring unreadable saved editor layout");
        T::default()
    }))
}

#[cfg(test)]
mod tests;
