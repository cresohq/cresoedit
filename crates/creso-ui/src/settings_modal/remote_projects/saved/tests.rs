use std::collections::HashSet;
use std::error::Error;
use std::path::PathBuf;

use creso_core::RemoteAccessConfig;
use creso_projects::ProjectEntry;

use super::{probe_existing_roots, saved_projects_section_visible, unpinned_saved_projects};

fn entry(name: &str, root: &str) -> Result<ProjectEntry, serde_json::Error> {
    serde_json::from_value(serde_json::json!({ "name": name, "root_path": root }))
}

#[test]
fn unpinned_saved_projects_use_cached_folders_without_touching_disk() -> Result<(), Box<dyn Error>>
{
    // None of these folders exist: the list follows the cached check, not the file system, so
    // rendering never waits on a slow or disconnected volume.
    let kept = entry("kept", "/nonexistent/volume/kept")?;
    let missing = entry("missing", "/nonexistent/volume/missing")?;
    let pinned = entry("pinned", "/nonexistent/volume/pinned")?;
    let existing: HashSet<PathBuf> = [&kept, &pinned]
        .iter()
        .map(|entry| entry.root_path.clone())
        .collect();
    let remote = RemoteAccessConfig {
        pinned_projects: vec![pinned.root_path.clone()],
        ..RemoteAccessConfig::default()
    };

    let offered = unpinned_saved_projects([&kept, &missing, &pinned], &existing, &remote);

    assert_eq!(
        offered,
        vec![("kept".to_owned(), PathBuf::from("/nonexistent/volume/kept"))]
    );
    Ok(())
}

#[test]
fn unpinned_saved_projects_are_empty_before_the_first_check() -> Result<(), Box<dyn Error>> {
    let kept = entry("kept", "/nonexistent/volume/kept")?;
    let offered = unpinned_saved_projects([&kept], &HashSet::new(), &RemoteAccessConfig::default());
    assert_eq!(offered, Vec::new());
    Ok(())
}

#[test]
fn probe_keeps_existing_and_remote_roots() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let present = dir.path().to_path_buf();
    let gone = dir.path().join("gone");
    let remote = creso_ssh::encode("devbox", "/srv/app");

    let existing = probe_existing_roots(vec![present.clone(), gone, remote.clone()]);

    assert_eq!(existing, HashSet::from([present, remote]));
    Ok(())
}

#[test]
fn section_visibility_follows_settings_search() {
    assert!(saved_projects_section_visible(""));
    assert!(saved_projects_section_visible("Pinned"));
    assert!(saved_projects_section_visible("always-available"));
    assert!(saved_projects_section_visible(" headless "));
    assert!(!saved_projects_section_visible("font size"));
}
