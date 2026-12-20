use std::collections::HashMap;

use creso_extensions::addons::AddonManifest;

use super::{announce, detail, is_current, key, outdated, still_pending, title};

fn manifest(id: &str, version: &str, api: u32) -> serde_json::Result<AddonManifest> {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "name": id,
        "description": "",
        "kind": "extension",
        "version": version,
        "api_version": api,
    }))
}

#[test]
fn only_newer_runnable_catalog_versions_are_offered() -> serde_json::Result<()> {
    let installed = [
        manifest("a.newer", "1.0.0", 1)?,
        manifest("b.same", "1.0.0", 1)?,
        manifest("c.older-in-catalog", "2.0.0", 1)?,
        manifest("d.incompatible-release", "1.0.0", 1)?,
        manifest("e.not-in-catalog", "1.0.0", 1)?,
    ];
    let catalog: HashMap<&str, AddonManifest> = [
        ("a.newer", manifest("a.newer", "1.1.0", 1)?),
        ("b.same", manifest("b.same", "1.0.0", 1)?),
        (
            "c.older-in-catalog",
            manifest("c.older-in-catalog", "1.0.0", 1)?,
        ),
        (
            "d.incompatible-release",
            manifest("d.incompatible-release", "2.0.0", 999)?,
        ),
    ]
    .into_iter()
    .collect();
    let offered = outdated(&installed, |id| catalog.get(id), |release| release);
    let ids: Vec<_> = offered.iter().map(|release| release.id.as_str()).collect();
    assert_eq!(ids, ["a.newer"]);
    Ok(())
}

#[test]
fn the_key_ignores_order_and_changes_with_versions() -> serde_json::Result<()> {
    let a = manifest("a.one", "1.1.0", 1)?;
    let b = manifest("b.two", "2.0.0", 1)?;
    let first = key([&a, &b]);
    assert_eq!(first, key([&b, &a]));
    assert_eq!(first, "a.one@1.1.0\nb.two@2.0.0");
    let newer = manifest("b.two", "2.1.0", 1)?;
    assert_ne!(first, key([&a, &newer]));
    assert_ne!(first, key([&a]));
    Ok(())
}

#[test]
fn a_dismissed_set_shows_again_only_when_it_changes() {
    assert!(!announce("", None, 0));
    assert!(announce("a@1", None, 1));
    assert!(!announce("a@1", Some("a@1"), 1));
    assert!(announce("a@1\nb@2", Some("a@1"), 2));
    assert!(announce("a@2", Some("a@1"), 1));
}

#[test]
fn toast_text_counts_and_names_the_updates() {
    assert_eq!(title(1), "1 extension update available");
    assert_eq!(title(3), "3 extension updates available");
    assert_eq!(detail(&["Hex Editor"]), "Hex Editor");
    assert_eq!(detail(&["A", "B"]), "A and B");
    assert_eq!(detail(&["A", "B", "C", "D"]), "A, B, C and D");
    assert_eq!(
        detail(&["A", "B", "C", "D", "E", "F"]),
        "A, B, C and 3 more"
    );
}

#[test]
fn installed_updates_leave_the_toast_and_the_queue() -> serde_json::Result<()> {
    let old = manifest("a.one", "1.0.0", 1)?;
    let new = manifest("a.one", "1.1.0", 1)?;
    assert!(still_pending(Some(&old), &new));
    assert!(!still_pending(Some(&new), &new));
    assert!(!still_pending(None, &new));
    assert!(!is_current(Some(&old), &new));
    assert!(is_current(Some(&new), &new));
    assert!(is_current(Some(&new), &old));
    assert!(!is_current(None, &new));
    Ok(())
}
