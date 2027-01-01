use std::collections::BTreeSet;

use creso_extensions::addons::{AddonManifest, InstalledAddon, Inventory};

use super::{Row, installed_rows, offered_ids};

fn manifest(id: &str, name: &str, kind: &str) -> serde_json::Result<AddonManifest> {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": name, "description": "Edits things", "kind": kind,
        "version": "1.0.0", "api_version": 1,
        "settings": [{"id": "token", "title": "Access token", "type": "string"}],
    }))
}

fn installed(manifest: AddonManifest) -> InstalledAddon {
    InstalledAddon {
        manifest,
        enabled: true,
        runtime: None,
        development: None,
        source: None,
        build: None,
    }
}

#[test]
fn extensions_that_do_not_run_come_before_the_others_by_name() -> serde_json::Result<()> {
    let inventory = Inventory {
        installed: vec![
            installed(manifest("a.zebra", "zebra", "extension")?),
            installed(manifest("z.apple", "Apple", "extension")?),
        ],
        incompatible: vec![manifest("m.old", "Old", "extension")?],
        ..Inventory::default()
    };
    let rows = installed_rows(Some(&inventory), |_| None);
    let names: Vec<_> = rows.iter().map(|row| row.manifest.name.as_str()).collect();
    assert_eq!(names, ["Old", "Apple", "zebra"]);
    assert!(rows.iter().all(|row| row.current().is_some()));
    assert!(installed_rows(None, |_| None).is_empty());
    Ok(())
}

#[test]
fn the_catalog_offers_each_extension_once_without_languages() -> serde_json::Result<()> {
    let catalog = [
        manifest("a.one", "One", "extension")?,
        manifest("a.one", "One", "extension")?,
        manifest("a.two", "Two", "extension")?,
        manifest("creso.language-go", "Go", "language")?,
    ];
    let ids = offered_ids(catalog.iter(), &BTreeSet::from(["a.two"]));
    assert_eq!(ids, BTreeSet::from(["a.one"]));
    Ok(())
}

#[test]
fn search_finds_an_extension_by_its_settings() -> serde_json::Result<()> {
    let manifest = manifest("a.one", "One", "extension")?;
    let row = Row {
        manifest: &manifest,
        installed: None,
        broken: false,
        unmanaged: false,
        release: None,
    };
    for (filter, found) in [
        ("one", true),
        ("edits", true),
        ("access token", true),
        ("id:a.one", true),
        ("id:edits", false),
        ("joplin", false),
    ] {
        assert_eq!(row.matches(filter), found, "{filter}");
    }
    Ok(())
}
