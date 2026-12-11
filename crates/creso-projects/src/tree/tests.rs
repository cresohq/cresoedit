use std::collections::HashSet;
use std::error::Error;
use std::fs;

use tempfile::tempdir;

use super::{
    copy_entry_into_dir, create_directory, create_file, delete_entry, duplicate_entry,
    flatten_visible_rows, import_entry_into_dir, move_entry_exact, move_entry_into_dir,
    relative_display_path, rename_entry, restore_snapshot, scan_project_tree, snapshot_entry,
};

#[test]
fn compact_folders_stop_at_files_and_branches() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let leaf = temp.path().join("a/b/c");
    fs::create_dir_all(leaf.join("d/e"))?;
    fs::write(leaf.join("file"), "")?;
    let index = scan_project_tree(temp.path(), 100, true)?;
    let closed = flatten_visible_rows(&index.root, &HashSet::new());
    let [row] = closed.as_slice() else {
        return Err("expected one compact folder".into());
    };
    assert_eq!(row.name, "a/b/c");
    assert_eq!(
        row.segments
            .iter()
            .map(|seg| seg.name.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
    let open = flatten_visible_rows(&index.root, &HashSet::from([row.path.clone()]));
    assert_eq!(
        open.iter()
            .map(|r| (r.name.as_str(), r.depth))
            .collect::<Vec<_>>(),
        [("a/b/c", 0), ("d/e", 1), ("file", 1)]
    );
    Ok(())
}

#[test]
fn move_entry_into_dir_moves_into_intermediate_compact_folder_safely() -> Result<(), Box<dyn Error>>
{
    let temp = tempdir()?;
    let root = temp.path().join("repo");
    let outside = temp.path().join("outside.txt");
    let nested = root.join("ordner1/ordner2");
    fs::create_dir_all(&nested)?;
    fs::write(&outside, "external")?;

    let source = root.join("notes.rs");
    fs::write(&source, "fn main() {}\n")?;

    let moved = move_entry_into_dir(&source, &root.join("ordner1"), &root)?;
    assert_eq!(moved, root.canonicalize()?.join("ordner1/notes.rs"));
    assert!(!source.exists());
    assert!(moved.exists());

    // Moving into same parent is a safe no-op.
    let same = move_entry_into_dir(&moved, &root.join("ordner1"), &root)?;
    assert_eq!(same, moved);

    // Moving a directory into itself or outside root is rejected.
    assert!(move_entry_into_dir(&root.join("ordner1"), &nested, &root).is_err());
    assert!(move_entry_into_dir(&outside, &root.join("ordner1"), &root).is_err());
    assert!(move_entry_into_dir(&moved, temp.path(), &root).is_err());
    Ok(())
}

#[test]
fn file_operations_validate_names_and_enforce_root_boundary() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().join("proj");
    let outside = temp.path().join("outside.txt");
    fs::create_dir_all(&root)?;
    fs::write(&outside, "keep me")?;

    let sub = create_directory(&root, "components")?;
    let created = create_file(&sub, "button.tsx", &root)?;
    let renamed = rename_entry(&created, "card.tsx")?;
    assert!(renamed.exists());

    // Reject path traversal names and out-of-root deletions.
    assert!(create_file(&root, "../evil.rs", &root).is_err());
    assert!(delete_entry(&outside, &root).is_err());
    assert!(delete_entry(&root, &root).is_err());
    assert!(outside.exists());

    delete_entry(&renamed, &root)?;
    assert!(!renamed.exists());
    Ok(())
}

#[test]
fn duplicate_entry_creates_unique_copies_and_respects_root_boundary() -> Result<(), Box<dyn Error>>
{
    let temp = tempdir()?;
    let root = temp.path().join("proj");
    let outside = temp.path().join("outside.txt");
    fs::create_dir_all(&root)?;
    fs::write(&outside, "external")?;

    let source = root.join("main.rs");
    fs::write(&source, "fn main() {}\n")?;

    let copy1 = duplicate_entry(&source, &root)?;
    assert_eq!(
        copy1.file_name().and_then(|n| n.to_str()),
        Some("main copy.rs")
    );
    assert_eq!(fs::read_to_string(&copy1)?, "fn main() {}\n");

    let copy2 = duplicate_entry(&source, &root)?;
    assert_eq!(
        copy2.file_name().and_then(|n| n.to_str()),
        Some("main copy 2.rs")
    );

    // Extensionless files and dotfiles keep clean suffixes.
    let makefile = root.join("Makefile");
    fs::write(&makefile, "all:\n")?;
    let makefile_copy = duplicate_entry(&makefile, &root)?;
    assert_eq!(
        makefile_copy.file_name().and_then(|n| n.to_str()),
        Some("Makefile copy")
    );

    let dotfile = root.join(".gitignore");
    fs::write(&dotfile, "target/\n")?;
    let dotfile_copy = duplicate_entry(&dotfile, &root)?;
    assert_eq!(
        dotfile_copy.file_name().and_then(|n| n.to_str()),
        Some(".gitignore copy")
    );

    // Directories are duplicated recursively.
    let folder = root.join("src");
    fs::create_dir_all(folder.join("nested"))?;
    fs::write(folder.join("nested/mod.rs"), "pub fn ok() {}\n")?;
    let folder_copy = duplicate_entry(&folder, &root)?;
    assert_eq!(
        folder_copy.file_name().and_then(|n| n.to_str()),
        Some("src copy")
    );
    assert_eq!(
        fs::read_to_string(folder_copy.join("nested/mod.rs"))?,
        "pub fn ok() {}\n"
    );

    // Reject duplicating the project root or paths outside the project root.
    assert!(duplicate_entry(&outside, &root).is_err());
    assert!(duplicate_entry(&root, &root).is_err());
    Ok(())
}

#[test]
fn copy_entry_into_dir_copies_files_and_dirs_safely() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().join("repo");
    let outside = temp.path().join("outside.txt");
    let dest = root.join("dest");
    fs::create_dir_all(&dest)?;
    fs::write(&outside, "external")?;

    let source = root.join("hello.rs");
    fs::write(&source, "fn hello() {}\n")?;

    // First copy into empty dest keeps original filename.
    let first = copy_entry_into_dir(&source, &dest, &root)?;
    assert_eq!(first.file_name().and_then(|n| n.to_str()), Some("hello.rs"));
    assert_eq!(fs::read_to_string(&first)?, "fn hello() {}\n");

    // Second copy into same dest creates a collision-free `copy` suffix.
    let second = copy_entry_into_dir(&source, &dest, &root)?;
    assert_eq!(
        second.file_name().and_then(|n| n.to_str()),
        Some("hello copy.rs")
    );

    // Recursive directory copy into another folder.
    let folder = root.join("pkg");
    fs::create_dir_all(folder.join("sub"))?;
    fs::write(folder.join("sub/lib.rs"), "pub fn ok() {}\n")?;
    let folder_copy = copy_entry_into_dir(&folder, &dest, &root)?;
    assert_eq!(
        fs::read_to_string(folder_copy.join("sub/lib.rs"))?,
        "pub fn ok() {}\n"
    );

    // Reject copying a directory into itself or outside project root.
    assert!(copy_entry_into_dir(&folder, &folder.join("sub"), &root).is_err());
    assert!(copy_entry_into_dir(&outside, &dest, &root).is_err());
    assert!(copy_entry_into_dir(&source, temp.path(), &root).is_err());
    Ok(())
}

#[test]
fn import_entry_into_dir_accepts_external_sources() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().join("repo");
    let dest = root.join("src");
    fs::create_dir_all(&dest)?;

    let outside_file = temp.path().join("notes.txt");
    fs::write(&outside_file, "from finder\n")?;
    let imported = import_entry_into_dir(&outside_file, &dest, &root)?;
    assert_eq!(
        imported.file_name().and_then(|n| n.to_str()),
        Some("notes.txt")
    );
    assert_eq!(fs::read_to_string(&imported)?, "from finder\n");

    // Collision gets a unique `copy` suffix.
    let again = import_entry_into_dir(&outside_file, &dest, &root)?;
    assert_eq!(
        again.file_name().and_then(|n| n.to_str()),
        Some("notes copy.txt")
    );

    let outside_dir = temp.path().join("assets");
    fs::create_dir_all(outside_dir.join("img"))?;
    fs::write(outside_dir.join("img/logo.png"), [1, 2, 3])?;
    let imported_dir = import_entry_into_dir(&outside_dir, &dest, &root)?;
    assert!(imported_dir.join("img/logo.png").is_file());

    // Destination must stay inside the project; project root itself is rejected.
    assert!(import_entry_into_dir(&outside_file, temp.path(), &root).is_err());
    assert!(import_entry_into_dir(&root, &dest, &root).is_err());
    Ok(())
}

#[test]
fn relative_display_path_normalizes_inside_root() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().join("repo");
    let nested = root.join("crates/creso-ui/src");
    fs::create_dir_all(&nested)?;
    let file = nested.join("sidebar.rs");
    fs::write(&file, "")?;

    assert_eq!(
        relative_display_path(&file, &root),
        "crates/creso-ui/src/sidebar.rs"
    );
    Ok(())
}

#[test]
fn snapshot_restore_and_exact_move_support_sidebar_undo() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().join("repo");
    fs::create_dir_all(root.join("dir/sub"))?;
    let file = root.join("dir/sub/data.txt");
    fs::write(&file, "hello undo")?;

    let snap = snapshot_entry(&root.join("dir"), &root)?.ok_or("expected snapshot")?;
    delete_entry(&root.join("dir"), &root)?;
    assert!(!file.exists());

    restore_snapshot(&snap, &root)?;
    assert_eq!(fs::read_to_string(&file)?, "hello undo");

    let renamed = root.canonicalize()?.join("dir/sub/renamed.txt");
    move_entry_exact(&file, &renamed, &root)?;
    assert!(renamed.exists());
    assert!(!file.exists());
    Ok(())
}
