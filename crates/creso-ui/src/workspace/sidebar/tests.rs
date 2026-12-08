use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::{
    crud::rename_stem_byte_len,
    selection::{
        clear_expanded_explorer_dirs, compact_segment_click_should_toggle,
        drop_lands_in_dragged_entry, select_sidebar_path_range, sidebar_drop_destination,
    },
};

#[test]
fn collapse_all_clears_expanded_dirs_once() {
    let mut expanded = HashSet::from([PathBuf::from("/proj/src"), PathBuf::from("/proj/crates")]);
    assert!(clear_expanded_explorer_dirs(&mut expanded));
    assert!(expanded.is_empty());
    assert!(!clear_expanded_explorer_dirs(&mut expanded));
}

#[test]
fn compact_intermediate_click_collapses_when_expanded() {
    // Collapsed compact row: intermediate click selects only.
    assert!(!compact_segment_click_should_toggle(false, false, false));
    // Expanded compact row: intermediate click collapses the chain.
    assert!(compact_segment_click_should_toggle(false, false, true));
    // Leaf segment and double-click always toggle.
    assert!(compact_segment_click_should_toggle(true, false, false));
    assert!(compact_segment_click_should_toggle(false, true, false));
}

#[test]
fn rename_selects_stem_and_keeps_extension() {
    assert_eq!(rename_stem_byte_len("handler.rs", false), "handler".len());
    assert_eq!(
        rename_stem_byte_len("archive.tar.gz", false),
        "archive.tar".len()
    );
    assert_eq!(
        rename_stem_byte_len(".gitignore", false),
        ".gitignore".len()
    );
    assert_eq!(rename_stem_byte_len("Makefile", false), "Makefile".len());
    assert_eq!(rename_stem_byte_len("my.folder", true), "my.folder".len());
}

#[test]
fn drop_onto_file_targets_parent_directory() {
    let file = PathBuf::from("/proj/src/main.rs");
    let dir = PathBuf::from("/proj/src");
    assert_eq!(
        sidebar_drop_destination(&file, false),
        PathBuf::from("/proj/src")
    );
    assert_eq!(sidebar_drop_destination(&dir, true), dir);
}

#[test]
fn range_selects_forward_and_backward() {
    let ordered = vec![
        PathBuf::from("a"),
        PathBuf::from("b"),
        PathBuf::from("c"),
        PathBuf::from("d"),
    ];
    let (selected, anchor, focus) = select_sidebar_path_range(
        &ordered,
        Some(Path::new("b")),
        Some(Path::new("b")),
        Path::new("d"),
    );
    assert_eq!(anchor, Some(PathBuf::from("b")));
    assert_eq!(focus, PathBuf::from("d"));
    assert_eq!(selected.len(), 3);
    assert!(selected.contains(Path::new("b")));
    assert!(selected.contains(Path::new("c")));
    assert!(selected.contains(Path::new("d")));

    let (selected, _, _) = select_sidebar_path_range(
        &ordered,
        Some(Path::new("d")),
        Some(Path::new("d")),
        Path::new("b"),
    );
    assert_eq!(selected.len(), 3);
}

#[test]
fn missing_anchor_falls_back_to_target_and_sets_anchor() {
    let ordered = vec![PathBuf::from("a"), PathBuf::from("b")];
    let (selected, anchor, focus) = select_sidebar_path_range(&ordered, None, None, Path::new("b"));
    assert_eq!(selected, HashSet::from([PathBuf::from("b")]));
    assert_eq!(anchor, Some(PathBuf::from("b")));
    assert_eq!(focus, PathBuf::from("b"));
}

#[test]
fn focused_path_can_supply_the_range_anchor_without_setting_selection_anchor() {
    let ordered = vec![PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("c")];
    let (selected, anchor, focus) =
        select_sidebar_path_range(&ordered, None, Some(Path::new("a")), Path::new("c"));
    assert_eq!(selected.len(), 3);
    assert_eq!(anchor, None);
    assert_eq!(focus, PathBuf::from("c"));
}

#[test]
fn dropping_a_selection_onto_its_own_folder_moves_nothing() {
    let dragged = vec![
        PathBuf::from("/proj/a"),
        PathBuf::from("/proj/b"),
        PathBuf::from("/proj/c"),
    ];
    assert!(drop_lands_in_dragged_entry(&dragged, Path::new("/proj/b")));
    assert!(drop_lands_in_dragged_entry(
        &dragged,
        Path::new("/proj/b/inner")
    ));
    assert!(!drop_lands_in_dragged_entry(&dragged, Path::new("/proj/d")));
    assert!(!drop_lands_in_dragged_entry(&dragged, Path::new("/proj")));
    // Only whole path components count: `/proj/bb` is not inside `/proj/b`.
    assert!(!drop_lands_in_dragged_entry(
        &dragged,
        Path::new("/proj/bb")
    ));
}
