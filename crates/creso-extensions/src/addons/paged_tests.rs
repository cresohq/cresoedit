use tempfile::tempdir;
use zip::CompressionMethod;

use super::package::{Package, parse_manifest};
use super::tests::{archive, archive_with};
use super::{AddonError, AddonKind, AddonRuntime, AddonStore};

const VIEWER: &[u8] = b"#!/bin/sh\nexit 0\n";

fn viewer_manifest(id: &str) -> String {
    include_str!("../../../../extensions/pdf-viewer/extension.toml")
        .replace(
            "macos-aarch64",
            &format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        )
        .replace("creso.pdf-viewer", id)
}

fn store(dir: &std::path::Path) -> AddonStore {
    AddonStore {
        directory: dir.to_owned(),
        bundled_color: None,
    }
}

#[test]
fn paged_document_manifests_need_unique_document_formats() -> Result<(), AddonError> {
    let valid = viewer_manifest("creso.pdf-viewer");
    let manifest = parse_manifest(&valid)?;
    assert_eq!(manifest.kind, AddonKind::PagedDocument);
    assert!(manifest.kind.is_native() && manifest.compatible());
    for invalid in [
        valid.replace(r#"document_formats = ["pdf"]"#, "document_formats = []"),
        valid.replace(r#"["pdf"]"#, r#"["pdf", "pdf"]"#),
        format!("{valid}\n[[commands]]\nid = \"x\"\nlabel = \"X\"\n"),
    ] {
        assert!(matches!(
            parse_manifest(&invalid),
            Err(AddonError::Invalid("invalid paged-document extension"))
        ));
    }
    let image_tool = include_str!("../../../../extensions/image-editor/extension.toml").replace(
        "kind = \"image-tool\"",
        "kind = \"image-tool\"\ndocument_formats = [\"pdf\"]",
    );
    assert!(matches!(
        parse_manifest(&image_tool),
        Err(AddonError::Invalid(
            "document formats require a paged-document extension"
        ))
    ));
    let newer = Package::read(&archive(
        &valid.replace("api_version = 1", "api_version = 2"),
        Some(("plugin", VIEWER)),
    )?)?;
    assert!(matches!(
        newer.check_compatibility(),
        Err(AddonError::Incompatible(2))
    ));
    Ok(())
}

#[test]
fn package_size_limit_depends_on_the_kind() -> Result<(), AddonError> {
    let large = vec![7_u8; 5 * 1024 * 1024];
    let viewer = archive_with(
        &viewer_manifest("creso.pdf-viewer"),
        Some(("plugin", &large)),
        CompressionMethod::Stored,
    )?;
    assert!(viewer.len() > 4 * 1024 * 1024);
    assert!(Package::read(&viewer).is_ok());
    let image_tool = include_str!("../../../../extensions/image-editor/extension.toml");
    let oversized = archive_with(
        image_tool,
        Some(("plugin", &large)),
        CompressionMethod::Stored,
    )?;
    assert!(matches!(Package::read(&oversized), Err(AddonError::Size)));
    Ok(())
}

#[test]
fn only_one_viewer_per_format_is_installed_or_active() -> Result<(), AddonError> {
    let dir = tempdir()?;
    let store = store(dir.path());
    let first = archive(
        &viewer_manifest("creso.pdf-viewer"),
        Some(("plugin", VIEWER)),
    )?;
    assert!(matches!(
        store.install_archive(&first, None, false),
        Err(AddonError::NativeTrustRequired)
    ));
    store.install_archive(&first, None, true)?;
    // Updating the same ID is allowed.
    store.install_archive(&first, None, true)?;
    let second = archive(
        &viewer_manifest("example.other-pdf"),
        Some(("plugin", VIEWER)),
    )?;
    let error = store.install_archive(&second, None, true).err();
    assert!(matches!(
        &error,
        Some(AddonError::FormatConflict { format: "PDF", installed }) if installed == "PDF Viewer"
    ));
    assert!(error.is_some_and(|error| error.to_string().contains("PDF Viewer already opens PDF")));

    // A copy placed by hand loads but stays inactive.
    std::fs::write(store.marker("example.other-pdf", "zip"), &second)?;
    let inventory = store.inventory()?;
    let active: Vec<_> = inventory
        .installed
        .iter()
        .filter(|addon| matches!(addon.runtime, Some(AddonRuntime::PagedDocument(_))))
        .map(|addon| addon.manifest.id.as_str())
        .collect();
    assert_eq!(active, ["creso.pdf-viewer"]);
    let other = inventory
        .installed
        .iter()
        .find(|addon| addon.manifest.id == "example.other-pdf")
        .ok_or(AddonError::Invalid("missing duplicate"))?;
    assert!(other.enabled && other.inactive.is_some());

    // Disabling the active viewer lets the other one take over.
    store.set_enabled("creso.pdf-viewer", false)?;
    let inventory = store.inventory()?;
    assert!(
        inventory
            .installed
            .iter()
            .any(|addon| { addon.manifest.id == "example.other-pdf" && addon.runtime.is_some() })
    );
    Ok(())
}
