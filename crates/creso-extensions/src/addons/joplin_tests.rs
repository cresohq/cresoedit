use tempfile::tempdir;

use super::package::{Package, parse_manifest};
use super::tests::archive;
use super::{AddonError, AddonKind, AddonRuntime, AddonStore, Incompatibility, JOPLIN};
use crate::ExtensionIcon;

/// The current package: a regular extension with a document sidebar that needs a token.
const MANIFEST: &str = include_str!("../../../../extensions/joplin/extension.toml");
/// Version 1.0.0 used a document-provider kind of its own.
const RETIRED: &str = r#"id = "creso.joplin"
name = "Joplin"
description = "Open, search and edit notes from Joplin Desktop via the Web Clipper service."
version = "1.0.0"
api_version = 1
kind = "document-provider"
platform = "macos-aarch64"
"#;

#[test]
fn joplin_is_a_regular_extension_with_a_credential_sidebar() -> Result<(), AddonError> {
    let text = MANIFEST.replace("macos-aarch64", &super::host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(manifest.id, JOPLIN);
    assert_eq!(manifest.kind, AddonKind::Extension);
    assert!(manifest.compatible());
    let package = Package::read(&archive(&text, Some(("plugin", b"\x7fELF")))?)?;
    let AddonRuntime::Extension(runtime) = package.activate(None)? else {
        return Err(AddonError::Invalid("expected an extension runtime"));
    };
    let sidebar = runtime
        .sidebar()
        .ok_or(AddonError::Invalid("expected a sidebar"))?;
    assert_eq!(sidebar.id, JOPLIN);
    assert_eq!(sidebar.icon, ExtensionIcon::Notebook);
    assert!(sidebar.credential_help.is_some());
    assert!(sidebar.document_management);
    let old = parse_manifest(&text.replace("document_management = true", ""))?;
    assert!(!old.document_management);
    Ok(())
}

#[test]
fn credential_help_and_icons_belong_to_a_document_sidebar() {
    let text = MANIFEST.replace("macos-aarch64", &super::host_platform());
    let without_sidebar = text
        .lines()
        .filter(|line| !line.starts_with("document_search"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(parse_manifest(&without_sidebar).is_err());
    let multiline = text.replace("copy its authorization", "copy\\nits authorization");
    assert!(parse_manifest(&multiline).is_err());
    let long = text.replace("Web Clipper settings.", &"x".repeat(600));
    assert!(parse_manifest(&long).is_err());
    // Other kinds cannot ask for credentials.
    let image_tool = RETIRED
        .replace("document-provider", "image-tool")
        .replace(JOPLIN, "example.tool")
        + "credential_help = \"Token\"\n";
    assert!(parse_manifest(&image_tool).is_err());
    // An icon from a newer version falls back to the puzzle.
    let future = text.replace("\"notebook\"", "\"rocket\"");
    assert!(
        parse_manifest(&future)
            .is_ok_and(|manifest| manifest.document_icon == Some(ExtensionIcon::Puzzle))
    );
}

#[test]
fn version_one_packages_are_retired_but_kept() -> Result<(), AddonError> {
    let manifest = parse_manifest(RETIRED)?;
    assert_eq!(manifest.incompatibility(), Some(Incompatibility::Retired));
    let package = Package::read(&archive(RETIRED, Some(("plugin", b"\x7fELF")))?)?;
    assert!(matches!(package.activate(None), Err(AddonError::Retired)));
    // Only Joplin may use the old kind.
    assert!(parse_manifest(&RETIRED.replace(JOPLIN, "example.notes")).is_err());

    let dir = tempdir()?;
    let store = AddonStore {
        directory: dir.path().to_owned(),
        bundled_color: None,
    };
    let path = dir.path().join(format!("{JOPLIN}.zip"));
    std::fs::write(&path, archive(RETIRED, Some(("plugin", b"\x7fELF")))?)?;
    let inventory = store.inventory()?;
    assert!(inventory.installed.is_empty());
    assert!(
        inventory
            .incompatible
            .iter()
            .any(|manifest| manifest.id == JOPLIN && !manifest.compatible())
    );
    assert!(path.exists(), "nothing is deleted");
    Ok(())
}
