//! Maps inline file operations to the Explorer list and tree rows.

use std::path::Path;

use creso_projects::FlatTreeRow;

use crate::workspace::ExplorerPromptKind;

/// Where an inline explorer create/rename prompt appears in the visible tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InlinePromptPlacement {
    /// Row index: replace this row (rename) or insert a prompt row before it (create).
    pub(crate) index: usize,
    /// Indent depth for an inserted create row.
    pub(crate) depth: usize,
    /// `true` = rename replaces `rows[index]`; `false` = create inserts before `rows[index]`.
    pub(crate) replaces_row: bool,
}

/// Computes the visible-tree placement for an explorer prompt.
pub(crate) fn inline_prompt_placement(
    rows: &[FlatTreeRow],
    root: &Path,
    kind: ExplorerPromptKind,
    target: &Path,
) -> Option<InlinePromptPlacement> {
    match kind {
        ExplorerPromptKind::Rename => {
            let index = rows.iter().position(|row| {
                row.path == target || row.segments.iter().any(|segment| segment.path == target)
            })?;
            let depth = rows.get(index)?.depth;
            Some(InlinePromptPlacement {
                index,
                depth,
                replaces_row: true,
            })
        }
        ExplorerPromptKind::NewFile | ExplorerPromptKind::NewDirectory => {
            if target == root {
                return Some(InlinePromptPlacement {
                    index: 0,
                    depth: 0,
                    replaces_row: false,
                });
            }
            Some(
                rows.iter()
                    .position(|row| {
                        row.path == target
                            || row.segments.iter().any(|segment| segment.path == target)
                    })
                    .map_or(
                        InlinePromptPlacement {
                            index: rows.len(),
                            depth: 0,
                            replaces_row: false,
                        },
                        |parent_idx| InlinePromptPlacement {
                            index: parent_idx.saturating_add(1),
                            depth: rows
                                .get(parent_idx)
                                .map_or(0, |row| row.depth.saturating_add(1)),
                            replaces_row: false,
                        },
                    ),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use creso_core::LanguageId;
    use creso_projects::FlatTreeRow;

    use super::{ExplorerPromptKind, InlinePromptPlacement, inline_prompt_placement};

    fn row(path: &str, depth: usize, is_dir: bool) -> FlatTreeRow {
        FlatTreeRow {
            path: PathBuf::from(path),
            name: Path::new(path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(path)
                .to_owned(),
            segments: Vec::new(),
            depth,
            is_dir,
            is_expanded: is_dir,
            language: LanguageId::PlainText,
        }
    }

    #[test]
    fn create_prompt_inserts_under_parent_and_at_root() {
        let rows = vec![
            row("/proj/src", 0, true),
            row("/proj/src/main.rs", 1, false),
            row("/proj/README.md", 0, false),
        ];
        let root = Path::new("/proj");
        assert_eq!(
            inline_prompt_placement(&rows, root, ExplorerPromptKind::NewFile, Path::new("/proj")),
            Some(InlinePromptPlacement {
                index: 0,
                depth: 0,
                replaces_row: false,
            })
        );
        assert_eq!(
            inline_prompt_placement(
                &rows,
                root,
                ExplorerPromptKind::NewDirectory,
                Path::new("/proj/src")
            ),
            Some(InlinePromptPlacement {
                index: 1,
                depth: 1,
                replaces_row: false,
            })
        );
    }

    #[test]
    fn rename_prompt_replaces_matching_row() {
        let rows = vec![
            row("/proj/src", 0, true),
            row("/proj/src/main.rs", 1, false),
        ];
        assert_eq!(
            inline_prompt_placement(
                &rows,
                Path::new("/proj"),
                ExplorerPromptKind::Rename,
                Path::new("/proj/src/main.rs")
            ),
            Some(InlinePromptPlacement {
                index: 1,
                depth: 1,
                replaces_row: true,
            })
        );
    }

    #[test]
    fn missing_rename_target_has_no_placement() {
        let rows = [row("/proj/unrelated.rs", 0, false)];
        assert_eq!(
            inline_prompt_placement(
                &rows,
                Path::new("/proj"),
                ExplorerPromptKind::Rename,
                Path::new("/proj/removed.rs"),
            ),
            None
        );
    }

    #[test]
    fn create_prompt_has_a_row_in_an_empty_project() {
        let root = Path::new("/proj");
        assert_eq!(
            inline_prompt_placement(&[], root, ExplorerPromptKind::NewFile, root),
            Some(InlinePromptPlacement {
                index: 0,
                depth: 0,
                replaces_row: false,
            })
        );
    }

    #[test]
    fn rename_prompt_replaces_an_intermediate_compact_folder_segment() {
        let mut compact = row("/proj/src/nested", 0, true);
        compact.segments.push(creso_projects::CompactSegment {
            name: "src".to_owned(),
            path: PathBuf::from("/proj/src"),
        });
        let rows = [row("/proj/other", 0, true), compact];
        assert_eq!(
            inline_prompt_placement(
                &rows,
                Path::new("/proj"),
                ExplorerPromptKind::Rename,
                Path::new("/proj/src"),
            ),
            Some(InlinePromptPlacement {
                index: 1,
                depth: 0,
                replaces_row: true,
            })
        );
    }
}
