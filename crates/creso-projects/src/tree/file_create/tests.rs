use std::error::Error;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;

use tempfile::tempdir;

use super::{ProjectError, create_file};

#[test]
fn creates_nested_files_relative_to_the_selected_parent() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().canonicalize()?;
    let parent = root.join("selected");
    fs::create_dir(&parent)?;

    let file = create_file(&parent, "one/two/file.txt", &root)?;
    assert_eq!(file, parent.join("one/two/file.txt"));
    assert_eq!(fs::read(&file)?, b"");

    fs::write(&file, "keep me")?;
    let sibling = create_file(&parent, "one/two/sibling.txt", &root)?;
    assert_eq!(sibling, parent.join("one/two/sibling.txt"));
    assert_eq!(fs::read_to_string(&file)?, "keep me");
    Ok(())
}

#[test]
fn refuses_to_replace_an_existing_entry_or_use_a_file_as_a_folder() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().canonicalize()?;
    fs::create_dir(root.join("folder"))?;
    let existing = root.join("folder/file.txt");
    fs::write(&existing, "keep me")?;

    assert!(matches!(
        create_file(&root, "folder/file.txt", &root),
        Err(ProjectError::AlreadyExists(path)) if path == existing
    ));
    assert!(matches!(
        create_file(&root, "folder/file.txt/child.txt", &root),
        Err(ProjectError::InvalidDirectory(path)) if path == existing
    ));
    assert_eq!(fs::read_to_string(existing)?, "keep me");
    Ok(())
}

#[test]
fn rejects_invalid_paths_before_creating_directories() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().canonicalize()?;
    for name in [
        "",
        "/absolute.txt",
        #[cfg(windows)]
        r"..\outside",
        #[cfg(windows)]
        "file:stream",
        #[cfg(windows)]
        "nul",
        #[cfg(windows)]
        "folder/CON.txt",
        #[cfg(windows)]
        "com1 .log",
        #[cfg(windows)]
        "Lpt9",
        #[cfg(windows)]
        "what?.txt",
        #[cfg(windows)]
        "a|b",
        #[cfg(windows)]
        "quote\".txt",
        #[cfg(windows)]
        "trailing.",
        #[cfg(windows)]
        "tab\tname",
        "../outside.txt",
        "first/../file.txt",
        "first/.",
        "first/",
        "first/bad\0name",
    ] {
        assert!(matches!(
            create_file(&root, name, &root),
            Err(ProjectError::InvalidEntryName(_))
        ));
    }
    assert_eq!(fs::read_dir(root)?.count(), 0);
    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_symlinks_in_the_path_and_at_the_destination() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().canonicalize()?.join("project");
    let outside = temp.path().join("outside");
    fs::create_dir(&root)?;
    fs::create_dir(&outside)?;
    let link = root.join("external");
    symlink(&outside, &link)?;
    let dangling = root.join("dangling.txt");
    symlink(outside.join("new.txt"), &dangling)?;

    assert!(create_file(&root, "external/new/file.txt", &root).is_err());
    assert!(create_file(&link, "plain.txt", &root).is_err());
    assert!(create_file(&outside, "plain.txt", &root).is_err());
    assert!(matches!(
        create_file(&root, "dangling.txt", &root),
        Err(ProjectError::AlreadyExists(path)) if path == dangling
    ));
    assert!(fs::symlink_metadata(dangling)?.is_symlink());
    assert_eq!(fs::read_dir(outside)?.count(), 0);
    Ok(())
}

#[test]
fn removes_empty_folders_created_before_a_file_error() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().canonicalize()?;
    fs::create_dir(root.join("existing"))?;
    let name = format!("existing/first/second/{}", "x".repeat(512));

    assert!(create_file(&root, &name, &root).is_err());
    assert_eq!(fs::read_dir(root.join("existing"))?.count(), 0);
    Ok(())
}

#[cfg(windows)]
#[test]
fn names_that_only_look_like_devices_are_allowed() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().canonicalize()?;
    for name in [
        "console.txt",
        "nullable.rs",
        "com10",
        "lpt",
        "auxiliary/com0.md",
        "con-fig",
    ] {
        create_file(&root, name, &root)?;
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn a_root_spelled_differently_from_the_folder_still_works() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let root = temp.path().canonicalize()?;
    // `canonicalize` spells the root `\\?\C:\…`; the folder comes in the plain form.
    let plain = std::path::PathBuf::from(root.to_string_lossy().trim_start_matches(r"\\?\"));
    assert_ne!(plain, root);
    let parent = plain.join("Sub");
    fs::create_dir(&parent)?;
    let file = create_file(
        parent.to_string_lossy().to_uppercase().as_ref(),
        "x/new.txt",
        &root,
    )?;
    assert!(file.starts_with(parent.to_string_lossy().to_uppercase()));
    assert!(root.join("Sub/x/new.txt").is_file());
    Ok(())
}
