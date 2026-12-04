use std::collections::HashSet;
use std::path::{Path, PathBuf};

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
    assert_eq!(
        drag_paths(&selection, Path::new("/p/b"), true),
        vec![
            PathBuf::from("/p/a"),
            PathBuf::from("/p/b"),
            PathBuf::from("/p/c")
        ]
    );
    assert_eq!(
        drag_paths(&selection, Path::new("/p/d"), false),
        vec![PathBuf::from("/p/d")]
    );
    assert_eq!(
        drag_paths(&set(&["/p/a"]), Path::new("/p/a"), true),
        vec![PathBuf::from("/p/a")]
    );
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
