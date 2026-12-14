use tempfile::tempdir;

use super::package::{Package, parse_manifest};
use super::tests::archive;
use super::{AddonError, AddonKind, AddonRuntime, AddonStore, Incompatibility, PDF_VIEWER};

/// Version 1.0.1 used a paged-document kind of its own and a PDF tab built into CresoEdit.
const RETIRED: &str = r#"id = "creso.pdf-viewer"
name = "PDF Viewer"
description = "Open, read, and search PDFs."
version = "1.0.1"
api_version = 1
kind = "paged-document"
platform = "macos-aarch64"
document_formats = ["pdf"]
"#;

/// Version 2.0.0: a regular extension with a canvas editor that opens PDFs by default.
const CURRENT: &str = r#"id = "creso.pdf-viewer"
name = "PDF Viewer"
description = "Open, read, and search PDFs."
version = "2.0.0"
api_version = 1
kind = "extension"
platform = "macos-aarch64"

[[editors]]
id = "pdf"
title = "PDF Viewer"
extensions = ["pdf"]
default = true
surface = "canvas"
"#;

#[test]
fn version_two_is_a_regular_extension_with_a_canvas_editor() -> Result<(), AddonError> {
    let text = CURRENT.replace("macos-aarch64", &super::host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(manifest.id, PDF_VIEWER);
    assert_eq!(manifest.kind, AddonKind::Extension);
    assert!(manifest.compatible());
    let [editor] = manifest.editors.as_slice() else {
        return Err(AddonError::Invalid("expected one editor"));
    };
    assert_eq!(editor.surface, crate::editors::Surface::Canvas);
    assert!(editor.default);
    let package = Package::read(&archive(&text, Some(("plugin", b"\x7fELF")))?)?;
    assert!(matches!(
        package.activate(None)?,
        AddonRuntime::Extension(_)
    ));
    Ok(())
}

#[test]
fn version_one_packages_are_retired_but_kept() -> Result<(), AddonError> {
    let text = RETIRED.replace("macos-aarch64", &super::host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(manifest.kind, AddonKind::PagedDocument);
    assert_eq!(manifest.incompatibility(), Some(Incompatibility::Retired));
    let package = Package::read(&archive(&text, Some(("plugin", b"\x7fELF")))?)?;
    assert!(matches!(package.activate(None), Err(AddonError::Retired)));
    // Only the PDF Viewer may use the old kind.
    assert!(parse_manifest(&text.replace(PDF_VIEWER, "example.pdf")).is_err());

    let dir = tempdir()?;
    let store = AddonStore {
        directory: dir.path().to_owned(),
        bundled_color: None,
    };
    let path = dir.path().join(format!("{PDF_VIEWER}.zip"));
    std::fs::write(&path, archive(&text, Some(("plugin", b"\x7fELF")))?)?;
    let inventory = store.inventory()?;
    assert!(inventory.installed.is_empty());
    assert!(
        inventory
            .errors
            .iter()
            .any(|error| error.starts_with(PDF_VIEWER) && error.contains("no longer supported"))
    );
    assert!(path.exists(), "nothing is deleted");
    // A retired package cannot be installed again either.
    let bytes = archive(&text, Some(("plugin", b"\x7fELF")))?;
    assert!(matches!(
        store.install_archive(&bytes, None, true),
        Err(AddonError::Retired)
    ));
    Ok(())
}
