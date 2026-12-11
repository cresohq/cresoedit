use std::error::Error;
use std::fs;
#[cfg(unix)]
use std::path::Path;

use super::{import_bytes_into_dir, import_entry_into_dir};
#[cfg(unix)]
use crate::ProjectError;

#[test]
fn clipboard_bytes_create_unique_files_and_stay_inside_the_project() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo").join("screens");
    fs::create_dir_all(&root)?;
    let first = import_bytes_into_dir(b"first", "Screenshot.png", &root, &root)?;
    let second = import_bytes_into_dir(b"second", "Screenshot.png", &root, &root)?;

    assert_eq!(first, root.canonicalize()?.join("Screenshot.png"));
    assert_eq!(second, root.canonicalize()?.join("Screenshot copy.png"));
    assert_eq!(fs::read(first)?, b"first");
    assert_eq!(fs::read(second)?, b"second");
    assert_eq!(fs::read_dir(&root)?.count(), 2);
    assert!(import_bytes_into_dir(b"third", "../outside.png", &root, &root).is_err());
    assert!(import_bytes_into_dir(b"third", "outside.png", temp.path(), &root).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn importing_a_file_cannot_follow_a_dangling_destination_symlink() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    fs::create_dir(&root)?;
    let outside_target = temp.path().join("outside.txt");
    let source = temp.path().join("notes.txt");
    fs::write(&source, "copied from Finder")?;
    std::os::unix::fs::symlink(&outside_target, root.join("notes.txt"))?;

    let copied = import_entry_into_dir(&source, &root, &root)?;
    assert_eq!(copied, root.canonicalize()?.join("notes copy.txt"));
    assert_eq!(fs::read_to_string(copied)?, "copied from Finder");
    assert!(!outside_target.exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn importing_symlinks_preserves_links_without_following_targets() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    let dest = root.join("dest");
    let outside_dir = temp.path().join("outside_dir");
    let outside_file = temp.path().join("outside.txt");
    fs::create_dir_all(&dest)?;
    fs::create_dir_all(&outside_dir)?;
    fs::write(outside_dir.join("secret.txt"), "external dir")?;
    fs::write(&outside_file, "external file")?;

    let dir_link = temp.path().join("dir_link");
    symlink(&outside_dir, &dir_link)?;
    let file_link = temp.path().join("ext_link.txt");
    symlink(&outside_file, &file_link)?;
    let dangling_target = temp.path().join("missing_target.txt");
    let dangling_link = temp.path().join("dangling.txt");
    symlink(&dangling_target, &dangling_link)?;

    // Directory symlink is preserved as a symlink under its own basename.
    let imported_dir_link = import_entry_into_dir(&dir_link, &dest, &root)?;
    assert_eq!(
        imported_dir_link.file_name().and_then(|n| n.to_str()),
        Some("dir_link")
    );
    assert!(
        fs::symlink_metadata(&imported_dir_link)?
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(&imported_dir_link)?, outside_dir);

    // External file symlink is preserved as a symlink rather than copying target contents.
    let imported_file_link = import_entry_into_dir(&file_link, &dest, &root)?;
    assert_eq!(
        imported_file_link.file_name().and_then(|n| n.to_str()),
        Some("ext_link.txt")
    );
    assert!(
        fs::symlink_metadata(&imported_file_link)?
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(&imported_file_link)?, outside_file);

    // Dangling symlink is imported as a dangling symlink instead of failing canonicalize.
    let imported_dangling = import_entry_into_dir(&dangling_link, &dest, &root)?;
    assert_eq!(
        imported_dangling.file_name().and_then(|n| n.to_str()),
        Some("dangling.txt")
    );
    assert!(
        fs::symlink_metadata(&imported_dangling)?
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(&imported_dangling)?, dangling_target);

    // Collision with an existing dangling symlink in dest disambiguates with a copy suffix.
    let escape_target = temp.path().join("should_not_exist.txt");
    symlink(&escape_target, dest.join("collide.txt"))?;
    let collide_src = temp.path().join("collide.txt");
    symlink(&outside_file, &collide_src)?;
    let imported_collide = import_entry_into_dir(&collide_src, &dest, &root)?;
    assert_eq!(
        imported_collide.file_name().and_then(|n| n.to_str()),
        Some("collide copy.txt")
    );
    assert!(
        fs::symlink_metadata(&imported_collide)?
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(&imported_collide)?, outside_file);
    assert!(!escape_target.exists());

    // Importing a directory preserves nested symlinks without following them.
    let bundle = temp.path().join("bundle");
    fs::create_dir(&bundle)?;
    symlink(&outside_file, bundle.join("nested_file_link"))?;
    symlink(&dangling_target, bundle.join("nested_dangling"))?;
    let imported_bundle = import_entry_into_dir(&bundle, &dest, &root)?;
    assert!(
        fs::symlink_metadata(imported_bundle.join("nested_file_link"))?
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_link(imported_bundle.join("nested_file_link"))?,
        outside_file
    );
    assert!(
        fs::symlink_metadata(imported_bundle.join("nested_dangling"))?
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_link(imported_bundle.join("nested_dangling"))?,
        dangling_target
    );

    // Destination symlink pointing outside project_root is rejected.
    let escape_dir = root.join("escape_dir");
    symlink(&outside_dir, &escape_dir)?;
    assert!(matches!(
        import_entry_into_dir(&file_link, &escape_dir, &root),
        Err(ProjectError::OutsideProjectRoot(_))
    ));
    Ok(())
}

/// Duplicating, copying, and importing a folder recreates the symlinks inside it (#209).
#[cfg(unix)]
#[test]
fn folder_copies_recreate_nested_symlinks() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::symlink;

    use crate::tree::{copy_entry_into_dir, duplicate_entry};

    let temp = tempfile::tempdir()?;
    let root = temp.path().join("repo");
    let folder = root.join("folder");
    let dest = root.join("dest");
    fs::create_dir_all(folder.join("nested"))?;
    fs::create_dir_all(&dest)?;
    fs::write(folder.join("real.txt"), "real")?;
    symlink("real.txt", folder.join("file_link"))?;
    symlink("../real.txt", folder.join("nested/up_link"))?;
    symlink("missing.txt", folder.join("dangling"))?;

    let outside = temp.path().join("outside");
    fs::create_dir_all(outside.join("ext"))?;
    fs::write(outside.join("ext/real.txt"), "ext")?;
    symlink("real.txt", outside.join("ext/file_link"))?;

    let duplicated = duplicate_entry(&folder, &root)?;
    let copied = copy_entry_into_dir(&folder, &dest, &root)?;
    let imported = import_entry_into_dir(&outside.join("ext"), &dest, &root)?;

    for copy in [&duplicated, &copied] {
        assert_eq!(
            fs::read_link(copy.join("file_link"))?,
            Path::new("real.txt")
        );
        assert_eq!(fs::read_to_string(copy.join("file_link"))?, "real");
        assert_eq!(
            fs::read_link(copy.join("nested/up_link"))?,
            Path::new("../real.txt")
        );
        assert_eq!(
            fs::read_link(copy.join("dangling"))?,
            Path::new("missing.txt")
        );
    }
    assert_eq!(
        fs::read_link(imported.join("file_link"))?,
        Path::new("real.txt")
    );
    assert_eq!(fs::read_to_string(imported.join("file_link"))?, "ext");
    Ok(())
}
