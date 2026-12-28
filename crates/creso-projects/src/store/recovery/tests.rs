use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use tempfile::tempdir;

use super::super::ProjectStore;
use super::{BACKUP_PREFIX, parse_lenient};

const TWO_PROJECTS: &str = r#"
active_project = "/work/alpha"

[[projects]]
name = "alpha"
root_path = "/work/alpha"
pinned = true

[[projects]]
name = "beta"
root_path = "/work/beta"
"#;

const NO_BACKUPS: [PathBuf; 0] = [];
const NO_NAMES: [&str; 0] = [];

fn backups(dir: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(BACKUP_PREFIX))
        {
            found.push(path);
        }
    }
    Ok(found)
}

fn names(store: &ProjectStore) -> Vec<&str> {
    store
        .sorted_projects()
        .into_iter()
        .map(|entry| entry.name.as_str())
        .collect()
}

#[test]
fn a_file_with_a_syntax_error_is_kept_before_it_is_saved_over() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store_path = temp.path().join("projects.toml");
    let broken = format!("{TWO_PROJECTS}\n[[projects]\nname = ");
    fs::write(&store_path, &broken)?;

    let store = ProjectStore::load_or_empty(store_path.clone());
    assert_eq!(names(&store), NO_NAMES);
    assert!(!store.saving_disabled);
    store.save()?;

    let kept = backups(temp.path())?;
    assert_eq!(kept.len(), 1);
    let kept = kept.first().ok_or("no backup")?;
    assert_eq!(fs::read_to_string(kept)?, broken);
    assert_eq!(ProjectStore::load(store_path)?.sorted_projects().len(), 0);
    Ok(())
}

#[test]
fn one_project_with_a_wrong_type_does_not_discard_the_others() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store_path = temp.path().join("projects.toml");
    let damaged = TWO_PROJECTS.replace("pinned = true", "pinned = \"yes\"");
    fs::write(&store_path, &damaged)?;

    assert_eq!(names(&ProjectStore::load(store_path.clone())?), ["beta"]);
    assert_eq!(backups(temp.path())?, NO_BACKUPS, "load never writes");

    let store = ProjectStore::load_or_empty(store_path);
    assert_eq!(names(&store), ["beta"]);
    assert_eq!(store.active_project_path(), Some(Path::new("/work/alpha")));
    let kept = backups(temp.path())?;
    assert_eq!(kept.len(), 1);
    assert_eq!(
        fs::read_to_string(kept.first().ok_or("no backup")?)?,
        damaged
    );
    Ok(())
}

#[test]
fn a_readable_file_is_not_backed_up() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store_path = temp.path().join("projects.toml");
    fs::write(&store_path, TWO_PROJECTS)?;

    let store = ProjectStore::load_or_empty(store_path);
    assert_eq!(names(&store), ["alpha", "beta"]);
    assert_eq!(backups(temp.path())?, NO_BACKUPS);
    Ok(())
}

#[test]
fn a_missing_file_starts_empty_and_saves() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store_path = temp.path().join("projects.toml");
    let store = ProjectStore::load_or_empty(store_path.clone());
    assert_eq!(names(&store), NO_NAMES);
    store.save()?;
    assert!(store_path.is_file());
    assert_eq!(backups(temp.path())?, NO_BACKUPS);
    Ok(())
}

#[test]
fn a_file_that_cannot_be_read_is_never_saved_over() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    // A directory in place of the file fails to read with an I/O error that is not "not found".
    let store_path = temp.path().join("projects.toml");
    fs::create_dir(&store_path)?;
    fs::write(store_path.join("keep"), "data")?;

    let mut store = ProjectStore::load_or_empty(store_path.clone());
    assert!(store.saving_disabled);
    let project = temp.path().join("project");
    fs::create_dir(&project)?;
    store.add_or_open(&project)?;
    store.save()?;

    assert!(store_path.is_dir());
    assert_eq!(fs::read_to_string(store_path.join("keep"))?, "data");
    assert_eq!(backups(temp.path())?, NO_BACKUPS);
    Ok(())
}

/// Without a copy, saving would lose the projects of the damaged file for good.
#[cfg(unix)]
#[test]
fn a_damaged_file_without_a_copy_is_never_saved_over() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = tempdir()?;
    let store_path = temp.path().join("projects.toml");
    let damaged = TWO_PROJECTS.replace("pinned = true", "pinned = \"yes\"");
    fs::write(&store_path, &damaged)?;
    fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o500))?;
    let blocked = fs::write(temp.path().join("probe"), "").is_err();
    let store = ProjectStore::load_or_empty(store_path.clone());
    fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700))?;
    if !blocked {
        return Ok(()); // Root writes everywhere.
    }
    assert_eq!(names(&store), ["beta"]);
    assert_eq!(backups(temp.path())?, NO_BACKUPS);
    // The folder is writable again, so only the store itself can hold the save back.
    store.save()?;
    assert_eq!(fs::read_to_string(&store_path)?, damaged);
    Ok(())
}

#[test]
fn damaged_commit_histories_and_active_project_are_skipped_alone() -> Result<(), Box<dyn Error>> {
    let raw = format!(
        "{}\n[commit_messages]\n\"/work/alpha\" = [\"Fix bug\"]\n\"/work/beta\" = 3\n",
        TWO_PROJECTS.replace("active_project = \"/work/alpha\"", "active_project = 7")
    );
    let parsed = parse_lenient(raw.as_bytes())?;
    assert!(parsed.damaged);
    assert_eq!(parsed.file.active_project, None);
    assert_eq!(parsed.file.projects.len(), 2);
    assert_eq!(
        parsed
            .file
            .commit_messages
            .get(Path::new("/work/alpha"))
            .map(Vec::as_slice),
        Some(["Fix bug".to_owned()].as_slice())
    );
    assert!(
        !parsed
            .file
            .commit_messages
            .contains_key(Path::new("/work/beta"))
    );
    Ok(())
}

#[test]
fn wrong_shapes_and_invalid_bytes_are_reported() -> Result<(), Box<dyn Error>> {
    assert!(parse_lenient(b"projects = 3\n")?.damaged);
    assert!(parse_lenient(b"commit_messages = []\n")?.damaged);
    assert!(!parse_lenient(TWO_PROJECTS.as_bytes())?.damaged);
    assert!(!parse_lenient(b"")?.damaged);
    assert!(parse_lenient(&[0xff, 0xfe]).is_err());
    Ok(())
}
