//! Code navigation from language tools: Go to Definition, Find References and Rename Symbol
//! (capabilities [`DEFINITION_CAPABILITY`], [`REFERENCES_CAPABILITY`] and
//! [`RENAME_CAPABILITY`]).
//!
//! A `[[language_tools]]` entry declares `definition = true`, `references = true` or
//! `rename = true`. The host asks only tools that declare the feature and whose session
//! negotiated its capability, and only when the user runs the command: nothing is sent while
//! typing or scrolling.
//!
//! - [`super::method::DEFINITION`] with [`PositionParams`]: Go to Definition (F12, ⌘-click).
//!   Answer with `null` or [`Locations`]. The host waits at most [`DEFINITION_BUDGET_MS`] and
//!   then uses its own symbol index instead, as it does for `null`, an empty list and errors.
//! - [`super::method::REFERENCES`] with [`PositionParams`]: Find References. Answer with `null`
//!   or [`Locations`].
//! - [`super::method::RENAME`] with [`RenameParams`]: Rename Symbol. Answer with `null`
//!   (nothing to rename there) or a [`WorkspaceEdit`]. Answer with an error to tell the user
//!   why the symbol cannot be renamed.
//!
//! Every request carries the document's handle and its revision, after the host sent the
//! waiting edits. Locations and edits in other files use UTF-8 byte offsets into those files
//! as they are on disk, or as the host sent them for files open with this tool.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::editors::Replacement;

/// Optional capability: the tool answers [`super::method::DEFINITION`].
pub const DEFINITION_CAPABILITY: &str = "language.definition";
/// Optional capability: the tool answers [`super::method::REFERENCES`].
pub const REFERENCES_CAPABILITY: &str = "language.references";
/// Optional capability: the tool answers [`super::method::RENAME`].
pub const RENAME_CAPABILITY: &str = "language.rename";
/// How long Go to Definition waits for the extension, in milliseconds.
pub const DEFINITION_BUDGET_MS: u64 = 1_500;
/// Most locations in one answer.
pub const MAX_LOCATIONS: usize = 10_000;
/// Most text edits in one rename, across all files.
pub const MAX_RENAME_EDITS: usize = 5_000;
/// Most files one rename changes.
pub const MAX_RENAME_FILES: usize = 500;
/// Longest new name in bytes.
pub const MAX_NEW_NAME: usize = 256;
/// Longest path in a location or edit, in bytes.
pub const MAX_PATH: usize = 4_096;

/// Parameters of [`super::method::DEFINITION`] and [`super::method::REFERENCES`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct PositionParams {
    /// Id of the `[[language_tools]]` entry that follows the document.
    pub tool: String,
    /// Absolute path, or `ssh://host/path` for a file of a remote project.
    pub path: String,
    /// Byte offset of the cursor, or of the click, in the document.
    pub offset: usize,
}

/// A range in a file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Location {
    /// Absolute path, or `ssh://host/path` for a file of a remote project.
    pub path: String,
    /// Byte range in that file; an empty range marks a position.
    pub range: Range<usize>,
}

/// Answer to [`super::method::DEFINITION`] and [`super::method::REFERENCES`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct Locations {
    /// The locations, at most [`MAX_LOCATIONS`]. Definitions: the best target first; several
    /// targets open a picker. References: any order; the host groups them by file.
    pub items: Vec<Location>,
    /// The range of the symbol under the cursor in the request's document, underlined while
    /// ⌘ is held. The word at the offset when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Range<usize>>,
}

impl Locations {
    /// Locations without an origin range.
    pub const fn new(items: Vec<Location>) -> Self {
        Self {
            items,
            origin: None,
        }
    }

    /// Checks the limits. Ranges in other files are checked by the host against their text;
    /// `origin` against the request's document of `length` bytes.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self, length: usize) -> Result<(), &'static str> {
        if self.items.len() > MAX_LOCATIONS {
            return Err("too many locations");
        }
        if self
            .origin
            .as_ref()
            .is_some_and(|origin| !super::valid_range(origin, length))
        {
            return Err("origin range outside the document");
        }
        if self.items.iter().all(Location::is_valid) {
            Ok(())
        } else {
            Err("invalid location")
        }
    }
}

impl Location {
    /// Whether the path is usable and the range is ordered.
    pub fn is_valid(&self) -> bool {
        valid_path(&self.path) && self.range.start <= self.range.end
    }
}

/// Parameters of [`super::method::RENAME`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct RenameParams {
    /// Id of the `[[language_tools]]` entry that follows the document.
    pub tool: String,
    /// Absolute path, or `ssh://host/path` for a file of a remote project.
    pub path: String,
    /// Byte offset of the cursor in the document.
    pub offset: usize,
    /// The name the user entered: one line of at most [`MAX_NEW_NAME`] bytes.
    pub new_name: String,
}

/// The edits of one file in a [`WorkspaceEdit`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct FileEdit {
    /// Absolute path, or `ssh://host/path` for a file of a remote project.
    pub path: String,
    /// The revision of the document the edits were computed for, when the file is open with
    /// this tool (the revision of its last request). The host rejects the whole rename when
    /// the document changed since. Leave it out for files the tool read from disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    /// Disjoint edits with increasing starts, relative to that text.
    pub edits: Vec<Replacement>,
}

/// Answer to [`super::method::RENAME`]: edits across files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct WorkspaceEdit {
    /// One entry per file, each path at most once, at most [`MAX_RENAME_FILES`] files and
    /// [`MAX_RENAME_EDITS`] edits in total.
    pub files: Vec<FileEdit>,
}

impl WorkspaceEdit {
    /// Checks the limits, the paths and the order of the edits in each file. Ranges are
    /// checked by the host against the text of each file.
    ///
    /// # Errors
    /// Names the broken rule.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.files.len() > MAX_RENAME_FILES {
            return Err("the rename changes too many files");
        }
        let edits: usize = self.files.iter().map(|file| file.edits.len()).sum();
        if edits > MAX_RENAME_EDITS {
            return Err("the rename has too many edits");
        }
        let mut paths = std::collections::HashSet::new();
        for file in &self.files {
            if !valid_path(&file.path) || !paths.insert(file.path.as_str()) {
                return Err("invalid or repeated rename path");
            }
            if !super::valid_edits(&file.edits, usize::MAX) {
                return Err("rename edits overlap or are out of order");
            }
        }
        Ok(())
    }
}

/// Whether `name` can be a new name: one line, not blank, at most [`MAX_NEW_NAME`] bytes.
pub fn valid_new_name(name: &str) -> bool {
    super::valid_line(name, MAX_NEW_NAME)
}

fn valid_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= MAX_PATH && !path.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn location(path: &str, range: Range<usize>) -> Location {
        Location {
            path: path.into(),
            range,
        }
    }

    #[test]
    fn locations_have_paths_ordered_ranges_and_a_limit() {
        let mut answer = Locations::new(vec![location("/a.rs", 2..4), location("/b.rs", 0..0)]);
        assert_eq!(answer.validate(10), Ok(()));
        answer.origin = Some(3..11);
        assert!(answer.validate(10).is_err());
        answer.origin = Some(3..5);
        assert_eq!(answer.validate(10), Ok(()));
        assert!(
            Locations::new(vec![location("", 0..1)])
                .validate(10)
                .is_err()
        );
        let backwards = Range { start: 3, end: 2 };
        assert!(
            Locations::new(vec![location("/a", backwards)])
                .validate(10)
                .is_err()
        );
        let many = vec![location("/a", 0..1); MAX_LOCATIONS + 1];
        assert!(Locations::new(many).validate(10).is_err());
    }

    #[test]
    fn workspace_edits_respect_file_and_edit_limits() {
        let edit = |range: Range<usize>| Replacement {
            range,
            text: "x".into(),
        };
        let file = |path: &str, edits| FileEdit {
            path: path.into(),
            revision: None,
            edits,
        };
        let ok = WorkspaceEdit {
            files: vec![
                file("/a", vec![edit(0..1), edit(4..5)]),
                file("/b", vec![edit(2..3)]),
            ],
        };
        assert_eq!(ok.validate(), Ok(()));
        let repeated = WorkspaceEdit {
            files: vec![file("/a", vec![]), file("/a", vec![])],
        };
        assert!(repeated.validate().is_err());
        let unordered = WorkspaceEdit {
            files: vec![file("/a", vec![edit(4..5), edit(0..1)])],
        };
        assert!(unordered.validate().is_err());
        let too_many_files = WorkspaceEdit {
            files: (0..=MAX_RENAME_FILES)
                .map(|index| file(&format!("/{index}"), vec![]))
                .collect(),
        };
        assert!(too_many_files.validate().is_err());
        let too_many_edits = WorkspaceEdit {
            files: vec![file(
                "/a",
                (0..=MAX_RENAME_EDITS)
                    .map(|index| edit(index * 2..index * 2 + 1))
                    .collect(),
            )],
        };
        assert!(too_many_edits.validate().is_err());
    }

    #[test]
    fn new_names_are_single_short_lines() {
        assert!(valid_new_name("total_count"));
        assert!(!valid_new_name(" "));
        assert!(!valid_new_name("a\nb"));
        assert!(!valid_new_name(&"x".repeat(MAX_NEW_NAME + 1)));
    }
}
