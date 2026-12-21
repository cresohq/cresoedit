use std::error::Error;
use std::fs;

use tempfile::tempdir;

#[cfg(unix)]
use super::FsSnapshot;
use super::{
    create_directory, create_file, delete_entry, duplicate_entry, import_entry_into_dir,
    move_entry_exact, move_entry_into_dir, relative_display_path, rename_entry, restore_snapshot,
    snapshot_entry,
};
#[cfg(any(unix, windows))]
use crate::ProjectError;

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

/// Makes `path` unreadable and reports whether that took effect (it does not for root).
#[cfg(unix)]
fn make_unreadable(path: &std::path::Path) -> Result<bool, Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o000))?;
    Ok(fs::File::open(path).is_err())
}

#[cfg(unix)]
#[test]
fn failed_duplicate_leaves_no_partial_copy() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempdir()?;
    let root = temp.path().join("proj");
    let folder = root.join("docs");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("a.txt"), "readable")?;
    let locked = folder.join("z.txt");
    fs::write(&locked, "secret")?;
    if !make_unreadable(&locked)? {
        return Ok(());
    }

    let folder_result = duplicate_entry(&folder, &root);
    let file_result = duplicate_entry(&locked, &root);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644))?;

    assert!(folder_result.is_err());
    assert!(file_result.is_err());
    assert!(!root.join("docs copy").exists());
    assert!(!folder.join("z copy.txt").exists());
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

#[cfg(unix)]
#[test]
fn delete_entry_removes_symlinks_without_touching_targets() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::symlink;

    let temp = tempdir()?;
    let root = temp.path().join("repo");
    let real_dir = root.join("real_dir");
    let real_file = real_dir.join("keep.txt");
    fs::create_dir_all(&real_dir)?;
    fs::write(&real_file, "do not delete")?;

    let outside_dir = temp.path().join("outside_dir");
    let outside_file = temp.path().join("outside.txt");
    fs::create_dir_all(&outside_dir)?;
    fs::write(&outside_file, "external file")?;
    fs::write(outside_dir.join("secret.txt"), "external secret")?;

    // 1. Symlink to a directory inside the project: removes only the link.
    let dir_link = root.join("dir_link");
    symlink(&real_dir, &dir_link)?;
    delete_entry(&dir_link, &root)?;
    assert!(fs::symlink_metadata(&dir_link).is_err());
    assert!(real_dir.is_dir());
    assert_eq!(fs::read_to_string(&real_file)?, "do not delete");

    // 2. Symlink to a file outside the project: removes only the link.
    let outside_link = root.join("outside_link.txt");
    symlink(&outside_file, &outside_link)?;
    delete_entry(&outside_link, &root)?;
    assert!(fs::symlink_metadata(&outside_link).is_err());
    assert_eq!(fs::read_to_string(&outside_file)?, "external file");

    // 3. Dangling symlink inside the project: removes the dangling link cleanly.
    let dangling = root.join("dangling_link");
    symlink(temp.path().join("missing_target"), &dangling)?;
    delete_entry(&dangling, &root)?;
    assert!(fs::symlink_metadata(&dangling).is_err());

    // 4. Deleting a file through a symlinked directory pointing outside root is refused.
    let outside_dir_link = root.join("outside_dir_link");
    symlink(&outside_dir, &outside_dir_link)?;
    assert!(matches!(
        delete_entry(&outside_dir_link.join("secret.txt"), &root),
        Err(ProjectError::OutsideProjectRoot(_))
    ));
    assert_eq!(
        fs::read_to_string(outside_dir.join("secret.txt"))?,
        "external secret"
    );

    // 5. Deleting root via `.` or `..` traversal is refused.
    assert!(matches!(
        delete_entry(&root.join("."), &root),
        Err(ProjectError::OutsideProjectRoot(_))
    ));
    assert!(matches!(
        delete_entry(&real_dir.join(".."), &root),
        Err(ProjectError::OutsideProjectRoot(_))
    ));
    assert!(real_dir.is_dir());
    Ok(())
}

#[cfg(unix)]
#[test]
fn duplicate_preserves_symlinks_as_links() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::symlink;

    let temp = tempdir()?;
    let root = temp.path().join("repo");
    let real_dir = root.join("real_dir");
    fs::create_dir_all(&real_dir)?;
    fs::write(real_dir.join("a.txt"), "inside")?;

    let outside = temp.path().join("outside.txt");
    fs::write(&outside, "external")?;
    let dir_link = root.join("dir_link");
    symlink("real_dir", &dir_link)?;
    let outside_link = root.join("ext.txt");
    symlink(&outside, &outside_link)?;
    let dangling = root.join("broken.txt");
    symlink("does_not_exist.txt", &dangling)?;
    // Duplicating symlinks creates sibling symlinks with the same raw target.
    let dup_dir = duplicate_entry(&dir_link, &root)?;
    assert_eq!(
        dup_dir.file_name().and_then(|n| n.to_str()),
        Some("dir_link copy")
    );
    assert!(fs::symlink_metadata(&dup_dir)?.file_type().is_symlink());
    assert_eq!(fs::read_link(&dup_dir)?, std::path::Path::new("real_dir"));

    let dup_outside = duplicate_entry(&outside_link, &root)?;
    assert!(fs::symlink_metadata(&dup_outside)?.file_type().is_symlink());
    assert_eq!(fs::read_link(&dup_outside)?, outside);
    assert_eq!(fs::read_to_string(&outside)?, "external");

    let dup_dangling = duplicate_entry(&dangling, &root)?;
    assert!(
        fs::symlink_metadata(&dup_dangling)?
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_link(&dup_dangling)?,
        std::path::Path::new("does_not_exist.txt")
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn move_operations_move_symlinks_themselves_and_preserve_targets() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::symlink;

    let temp = tempdir()?;
    let root = temp.path().join("repo");
    let real_dir = root.join("real_dir");
    let dest = root.join("dest");
    fs::create_dir_all(&real_dir)?;
    fs::create_dir_all(&dest)?;
    fs::write(real_dir.join("item.txt"), "stay here")?;

    let outside = temp.path().join("outside.txt");
    fs::write(&outside, "external")?;

    let dir_link = root.join("dir_link");
    symlink(&real_dir, &dir_link)?;
    let outside_link = root.join("outside_link");
    symlink(&outside, &outside_link)?;
    let dangling = root.join("dangling_link");
    symlink(temp.path().join("missing"), &dangling)?;

    // Move symlink to directory into dest (target dir stays in place).
    let moved_dir_link = move_entry_into_dir(&dir_link, &dest, &root)?;
    assert!(fs::symlink_metadata(&dir_link).is_err());
    assert!(
        fs::symlink_metadata(&moved_dir_link)?
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(&moved_dir_link)?, real_dir);
    assert_eq!(fs::read_to_string(real_dir.join("item.txt"))?, "stay here");

    // Moving a symlink into its own parent is a no-op returning the link path.
    let same = move_entry_into_dir(&moved_dir_link, &dest, &root)?;
    assert_eq!(same, moved_dir_link);

    // Move symlink to outside file and dangling symlink.
    let moved_outside = move_entry_into_dir(&outside_link, &dest, &root)?;
    assert!(
        fs::symlink_metadata(&moved_outside)?
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(&moved_outside)?, outside);
    assert_eq!(fs::read_to_string(&outside)?, "external");

    let moved_dangling = move_entry_into_dir(&dangling, &dest, &root)?;
    assert!(
        fs::symlink_metadata(&moved_dangling)?
            .file_type()
            .is_symlink()
    );

    // Exact move (used by Undo/Redo) moves symlinks and dangling symlinks back without following
    // targets, and refuses to overwrite a dangling symlink at the destination.
    let restored_link = root.canonicalize()?.join("restored_sub/dangling_link");
    move_entry_exact(&moved_dangling, &restored_link, &root)?;
    assert!(fs::symlink_metadata(&moved_dangling).is_err());
    assert!(
        fs::symlink_metadata(&restored_link)?
            .file_type()
            .is_symlink()
    );
    assert!(matches!(
        move_entry_exact(&moved_outside, &restored_link, &root),
        Err(ProjectError::AlreadyExists(_))
    ));
    Ok(())
}

#[cfg(unix)]
#[test]
fn snapshot_and_restore_round_trip_symlinks_and_directories_with_symlinks()
-> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::symlink;

    let temp = tempdir()?;
    let root = temp.path().join("repo");
    let real_dir = root.join("real_dir");
    fs::create_dir_all(&real_dir)?;
    fs::write(real_dir.join("keep.txt"), "keep")?;

    let outside = temp.path().join("outside.txt");
    fs::write(&outside, "external")?;

    // Symlink to inside dir, symlink to outside file, and dangling symlink.
    for (name, target) in [
        ("dir_link", real_dir.clone()),
        ("outside_link", outside.clone()),
        ("dangling_link", temp.path().join("missing.txt")),
    ] {
        let link = root.join(name);
        symlink(&target, &link)?;
        let snap = snapshot_entry(&link, &root)?.ok_or("expected symlink snapshot")?;
        assert!(matches!(&snap, FsSnapshot::Symlink { target: t, .. } if *t == target));
        delete_entry(&link, &root)?;
        assert!(fs::symlink_metadata(&link).is_err());

        restore_snapshot(&snap, &root)?;
        assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
        assert_eq!(fs::read_link(&link)?, target);
    }
    assert_eq!(fs::read_to_string(real_dir.join("keep.txt"))?, "keep");
    assert_eq!(fs::read_to_string(&outside)?, "external");

    // Directory containing a symlink snapshots and restores both regular files and symlinks.
    let folder = root.join("bundle");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("doc.txt"), "notes")?;
    symlink("../outside.txt", folder.join("ref"))?;
    let folder_snap = snapshot_entry(&folder, &root)?.ok_or("expected folder snapshot")?;
    delete_entry(&folder, &root)?;
    assert!(!folder.exists());

    restore_snapshot(&folder_snap, &root)?;
    assert_eq!(fs::read_to_string(folder.join("doc.txt"))?, "notes");
    assert!(
        fs::symlink_metadata(folder.join("ref"))?
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_link(folder.join("ref"))?,
        std::path::Path::new("../outside.txt")
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn create_file_and_rename_refuse_dangling_symlinks_and_existing_files() -> Result<(), Box<dyn Error>>
{
    use std::os::unix::fs::symlink;

    let temp = tempdir()?;
    let root = temp.path().canonicalize()?.join("repo");
    fs::create_dir_all(&root)?;

    let existing = root.join("existing.txt");
    fs::write(&existing, "precious")?;
    assert!(matches!(
        create_file(&root, "existing.txt", &root),
        Err(ProjectError::AlreadyExists(_))
    ));
    assert_eq!(fs::read_to_string(&existing)?, "precious");

    let escape = temp.path().join("escape.txt");
    let dangling = root.join("dangling.txt");
    symlink(&escape, &dangling)?;
    assert!(matches!(
        create_file(&root, "dangling.txt", &root),
        Err(ProjectError::AlreadyExists(_))
    ));
    assert!(!escape.exists());
    assert!(fs::symlink_metadata(&dangling)?.file_type().is_symlink());

    assert!(matches!(
        create_directory(&root, "dangling.txt"),
        Err(ProjectError::AlreadyExists(_))
    ));
    assert!(matches!(
        rename_entry(&existing, "dangling.txt"),
        Err(ProjectError::AlreadyExists(_))
    ));
    assert_eq!(fs::read_to_string(&existing)?, "precious");
    Ok(())
}

#[cfg(unix)]
#[test]
fn restore_snapshot_refuses_ancestor_symlink_escape() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::symlink;

    let temp = tempdir()?;
    let root = temp.path().join("repo");
    let outside = temp.path().join("outside");
    fs::create_dir_all(root.join("sub/deep/bundle"))?;
    fs::create_dir_all(&outside)?;

    let file = root.join("sub/secret.txt");
    fs::write(&file, "undo payload")?;
    let file_snap = snapshot_entry(&file, &root)?.ok_or("expected file snapshot")?;

    let bundle = root.join("sub/deep/bundle");
    fs::write(bundle.join("note.txt"), "nested payload")?;
    let dir_snap = snapshot_entry(&bundle, &root)?.ok_or("expected dir snapshot")?;

    // Remove the ancestor directory and replace it with a symlink pointing outside root.
    delete_entry(&root.join("sub"), &root)?;
    symlink(&outside, root.join("sub"))?;

    assert!(matches!(
        restore_snapshot(&file_snap, &root),
        Err(ProjectError::OutsideProjectRoot(_))
    ));
    assert!(!outside.join("secret.txt").exists());

    assert!(matches!(
        restore_snapshot(&dir_snap, &root),
        Err(ProjectError::OutsideProjectRoot(_))
    ));
    assert!(!outside.join("deep").exists());

    // Replacing the ancestor with a dangling symlink is also rejected without creating targets.
    fs::remove_file(root.join("sub"))?;
    let missing = temp.path().join("missing_dir");
    symlink(&missing, root.join("sub"))?;
    assert!(matches!(
        restore_snapshot(&file_snap, &root),
        Err(ProjectError::InvalidDirectory(_))
    ));
    assert!(!missing.exists());

    // A directory snapshot cannot create an escaping symlink and then write through it.
    let canonical_root = root.canonicalize()?;
    let crafted = FsSnapshot::Dir {
        path: canonical_root.join("crafted"),
        children: vec![
            FsSnapshot::Symlink {
                path: canonical_root.join("crafted/escape"),
                target: outside.clone(),
                kind: crate::LinkKind::File,
            },
            FsSnapshot::File {
                path: canonical_root.join("crafted/escape/escaped.txt"),
                bytes: b"nope".to_vec(),
                permissions: None,
            },
        ],
        permissions: None,
    };
    assert!(matches!(
        restore_snapshot(&crafted, &root),
        Err(ProjectError::OutsideProjectRoot(_))
    ));
    assert!(!outside.join("escaped.txt").exists());
    Ok(())
}

/// Returns `true` when `dir` lives on a case-insensitive volume (the macOS default).
fn is_case_insensitive(dir: &std::path::Path) -> Result<bool, Box<dyn Error>> {
    let probe = dir.join("case-probe.txt");
    fs::write(&probe, "")?;
    let insensitive = fs::symlink_metadata(dir.join("CASE-PROBE.txt")).is_ok();
    fs::remove_file(&probe)?;
    Ok(insensitive)
}

fn listed_names(dir: &std::path::Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut names = fs::read_dir(dir)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<Result<Vec<_>, std::io::Error>>()?;
    names.sort();
    Ok(names)
}

#[test]
fn case_only_rename_and_its_undo_work_on_case_insensitive_volumes() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().canonicalize()?.join("repo");
    fs::create_dir_all(root.join("src"))?;
    if !is_case_insensitive(&root)? {
        // A case-sensitive volume never sees the new spelling as an existing entry.
        return Ok(());
    }
    let lower = root.join("readme.md");
    fs::write(&lower, "hello")?;

    let renamed = rename_entry(&lower, "README.md")?;
    assert_eq!(renamed, root.join("README.md"));
    assert_eq!(listed_names(&root)?, ["README.md", "src"]);
    assert_eq!(fs::read_to_string(&renamed)?, "hello");

    // Sidebar undo moves the entry back to its exact old spelling.
    move_entry_exact(&renamed, &lower, &root)?;
    assert_eq!(listed_names(&root)?, ["readme.md", "src"]);

    // Folders rename the same way.
    let dir = rename_entry(&root.join("src"), "Src")?;
    assert_eq!(listed_names(&root)?, ["Src", "readme.md"]);
    move_entry_exact(&dir, &root.join("src"), &root)?;
    assert_eq!(listed_names(&root)?, ["readme.md", "src"]);
    Ok(())
}

#[test]
fn rename_onto_a_different_existing_entry_is_still_rejected() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().canonicalize()?.join("repo");
    fs::create_dir_all(&root)?;
    let notes = root.join("notes.md");
    let readme = root.join("readme.md");
    fs::write(&notes, "notes")?;
    fs::write(&readme, "readme")?;

    assert!(matches!(
        rename_entry(&notes, "readme.md"),
        Err(crate::ProjectError::AlreadyExists(_))
    ));
    if is_case_insensitive(&root)? {
        // `README.md` resolves to `readme.md`, which is a different file than `notes.md`.
        assert!(matches!(
            rename_entry(&notes, "README.md"),
            Err(crate::ProjectError::AlreadyExists(_))
        ));
    }
    assert!(matches!(
        move_entry_exact(&notes, &readme, &root),
        Err(crate::ProjectError::AlreadyExists(_))
    ));
    assert_eq!(fs::read_to_string(&notes)?, "notes");
    assert_eq!(fs::read_to_string(&readme)?, "readme");
    Ok(())
}

#[cfg(windows)]
#[test]
fn new_folders_and_renames_refuse_names_windows_reserves() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().canonicalize()?;
    let file = root.join("keep.txt");
    fs::write(&file, "keep")?;
    for name in [
        "nul",
        "CON.txt",
        "com1 .log",
        "lpt9",
        "a?b",
        "a|b",
        "x<y",
        "dot.",
        "tab\tname",
    ] {
        assert!(
            matches!(
                create_directory(&root, name),
                Err(ProjectError::InvalidEntryName(_))
            ),
            "{name}"
        );
        assert!(
            matches!(
                rename_entry(&file, name),
                Err(ProjectError::InvalidEntryName(_))
            ),
            "{name}"
        );
    }
    assert_eq!(fs::read_dir(&root)?.count(), 1);
    assert_eq!(fs::read_to_string(&file)?, "keep");
    // Names that only start like a device stay allowed.
    create_directory(&root, "console")?;
    rename_entry(&file, "com10.txt")?;
    Ok(())
}
