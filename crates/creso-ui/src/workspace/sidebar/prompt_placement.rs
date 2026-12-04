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
mod tests;
