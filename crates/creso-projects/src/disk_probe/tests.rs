use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{PathStampProbe, open_paths_outside_root, outside_root_paths_match};

fn temp_dir(label: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("creso-disk-probe-{label}-{nonce}"));
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[test]
fn outside_root_filters_project_paths() {
    let root = Some(Path::new("/Users/me/project"));
    let open = [
        Path::new("/Users/me/project/src/main.rs"),
        Path::new("/Users/me/other/notes.txt"),
        Path::new("/Users/me/project-backup/main.rs"),
        Path::new("/tmp/scratch.rs"),
    ];
    let outside = open_paths_outside_root(root, open);
    assert_eq!(
        outside,
        vec![
            PathBuf::from("/Users/me/other/notes.txt"),
            PathBuf::from("/Users/me/project-backup/main.rs"),
            PathBuf::from("/tmp/scratch.rs"),
        ]
    );
}

#[test]
fn outside_root_match_detects_opened_and_closed_tabs() {
    let root = Some(Path::new("/p"));
    let tracked = vec![PathBuf::from("/x/a.rs")];
    let same = [Path::new("/p/in.rs"), Path::new("/x/a.rs")];
    let opened = [Path::new("/x/a.rs"), Path::new("/y/b.rs")];
    assert!(outside_root_paths_match(root, same, &tracked));
    assert!(!outside_root_paths_match(root, opened, &tracked));
    assert!(!outside_root_paths_match(
        root,
        [Path::new("/p/in.rs")],
        &tracked
    ));
    assert!(outside_root_paths_match(root, [Path::new("/p/in.rs")], &[]));
}

#[test]
fn without_a_root_every_open_path_is_outside() {
    let open = [Path::new("/p/in.rs"), Path::new("/x/a.rs")];
    let outside = open_paths_outside_root(None, open);
    assert_eq!(
        outside,
        vec![PathBuf::from("/p/in.rs"), PathBuf::from("/x/a.rs")]
    );
    assert!(outside_root_paths_match(None, open, &outside));
    assert!(!outside_root_paths_match(
        None,
        [Path::new("/x/a.rs")],
        &outside
    ));
}

#[test]
fn unchanged_path_set_keeps_existing_stamps() -> Result<(), Box<dyn std::error::Error>> {
    let dir = temp_dir("keep")?;
    let file = dir.join("a.txt");
    fs::write(&file, "one")?;

    let mut probe = PathStampProbe::new();
    let paths = [file.clone()];
    probe.set_paths(&paths);
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&file, "two")?;
    // Re-applying the same set must not re-seed the stamp and hide the change.
    probe.set_paths(&paths);
    assert!(probe.poll_changed());

    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn opening_a_path_does_not_count_as_change() -> Result<(), Box<dyn std::error::Error>> {
    let dir = temp_dir("open")?;
    let file = dir.join("a.txt");
    fs::write(&file, "one")?;

    let mut probe = PathStampProbe::new();
    probe.set_paths(&[file]);
    assert!(!probe.poll_changed());

    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn content_rewrite_is_detected() -> Result<(), Box<dyn std::error::Error>> {
    let dir = temp_dir("rewrite")?;
    let file = dir.join("a.txt");
    fs::write(&file, "one")?;

    let mut probe = PathStampProbe::new();
    probe.set_paths(std::slice::from_ref(&file));
    assert!(!probe.poll_changed());

    // Ensure mtime can move forward on coarse filesystems.
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&file, "two")?;
    assert!(probe.poll_changed());
    assert!(!probe.poll_changed());

    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn deletion_and_recreate_are_detected() -> Result<(), Box<dyn std::error::Error>> {
    let dir = temp_dir("delete")?;
    let file = dir.join("a.txt");
    fs::write(&file, "one")?;

    let mut probe = PathStampProbe::new();
    probe.set_paths(std::slice::from_ref(&file));
    assert!(!probe.poll_changed());

    fs::remove_file(&file)?;
    assert!(probe.poll_changed());
    assert!(!probe.poll_changed());

    std::thread::sleep(Duration::from_millis(20));
    fs::write(&file, "again")?;
    assert!(probe.poll_changed());

    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn dropped_paths_stop_being_polled() -> Result<(), Box<dyn std::error::Error>> {
    let dir = temp_dir("drop")?;
    let file = dir.join("a.txt");
    fs::write(&file, "one")?;

    let mut probe = PathStampProbe::new();
    probe.set_paths(std::slice::from_ref(&file));
    probe.set_paths(&[]);
    probe.clear();

    std::thread::sleep(Duration::from_millis(20));
    fs::write(&file, "two")?;
    // No tracked paths → quiet even if the file changed on disk.
    assert!(!probe.poll_changed());

    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn changed_paths_name_only_the_edited_file() -> Result<(), Box<dyn std::error::Error>> {
    let dir = temp_dir("changed-paths")?;
    let edited = dir.join("a.txt");
    let untouched = dir.join("b.txt");
    fs::write(&edited, "one")?;
    fs::write(&untouched, "one")?;

    let mut probe = PathStampProbe::new();
    probe.set_paths(&[edited.clone(), untouched]);
    assert_eq!(probe.poll_changed_paths(), Vec::<PathBuf>::new());

    std::thread::sleep(Duration::from_millis(20));
    fs::write(&edited, "one, appended")?;
    assert_eq!(probe.poll_changed_paths(), vec![edited]);
    assert_eq!(probe.poll_changed_paths(), Vec::<PathBuf>::new());

    fs::remove_dir_all(dir)?;
    Ok(())
}
