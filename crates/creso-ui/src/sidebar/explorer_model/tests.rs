use std::cell::OnceCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_core::LanguageId;
use creso_projects::{CompactSegment, FlatTreeRow};

use super::{TreeRowState, delete_prompt, drag_paths, row_state};

fn row(path: &str, segments: &[&str]) -> FlatTreeRow {
    FlatTreeRow {
        path: PathBuf::from(path),
        name: path.to_owned(),
        segments: segments
            .iter()
            .map(|segment| CompactSegment {
                name: (*segment).to_owned(),
                path: PathBuf::from(segment),
            })
            .collect(),
        depth: 0,
        is_dir: !segments.is_empty(),
        is_expanded: false,
        language: LanguageId::PlainText,
    }
}

fn set(paths: &[&str]) -> HashSet<PathBuf> {
    paths.iter().map(PathBuf::from).collect()
}

#[test]
fn the_open_file_is_accented_without_being_selected() {
    let state = row_state(
        &row("/p/a.rs", &[]),
        &set(&[]),
        None,
        Some(Path::new("/p/a.rs")),
    );
    assert_eq!(
        state,
        TreeRowState {
            accent: true,
            selected: false,
            focused: false,
        }
    );
}

#[test]
fn a_compacted_folder_is_selected_and_focused_through_any_segment() {
    let folder = row("/p/a/b", &["/p/a", "/p/a/b"]);
    let state = row_state(&folder, &set(&["/p/a"]), Some(Path::new("/p/a/b")), None);
    assert!(state.selected && state.accent && state.focused);
}

#[test]
fn dragging_a_selected_row_carries_the_sorted_selection() {
    let selection = set(&["/p/c", "/p/a", "/p/b"]);
    let sorted = OnceCell::new();
    assert_eq!(
        &*drag_paths(&selection, &sorted, Path::new("/p/b"), true),
        [
            PathBuf::from("/p/a"),
            PathBuf::from("/p/b"),
            PathBuf::from("/p/c")
        ]
    );
    assert_eq!(
        &*drag_paths(&selection, &sorted, Path::new("/p/d"), false),
        [PathBuf::from("/p/d")]
    );
    assert_eq!(
        &*drag_paths(&set(&["/p/a"]), &OnceCell::new(), Path::new("/p/a"), true),
        [PathBuf::from("/p/a")]
    );
}

#[test]
fn selected_rows_share_one_sorted_copy_of_a_large_selection() {
    let selection: HashSet<PathBuf> = (0..10_000)
        .rev()
        .map(|index| PathBuf::from(format!("/p/{index:05}")))
        .collect();
    let sorted = OnceCell::new();
    let rows: Vec<_> = (0..40)
        .map(|index| {
            let path = PathBuf::from(format!("/p/{index:05}"));
            drag_paths(&selection, &sorted, &path, true)
        })
        .collect();
    let first = rows.first().map_or_else(|| Arc::from([]), Arc::clone);
    assert!(rows.iter().all(|paths| Arc::ptr_eq(paths, &first)));
    // The 40 rows plus `first` hold the only copy besides the cell itself.
    assert_eq!(Arc::strong_count(&first), 42);
    assert_eq!(first.len(), 10_000);
    assert!(first.windows(2).all(|pair| matches!(pair, [a, b] if a < b)));
}

#[test]
fn delete_prompt_names_one_entry_and_counts_several() {
    assert_eq!(delete_prompt(&[]), None);
    assert_eq!(
        delete_prompt(&[PathBuf::from("/p/notes.md")]).as_deref(),
        Some("Permanently delete “notes.md”?")
    );
    assert_eq!(
        delete_prompt(&[PathBuf::from("/p/a"), PathBuf::from("/p/b")]).as_deref(),
        Some("Permanently delete 2 items?")
    );
}
