//! Catalog entries with several platform packages, and old single-package entries.

use serde_json::{Value, json};

use super::super::{AddonError, Release};
use super::{check, reasons};
use crate::addons::Incompatibility;

fn viewer(platform: &str, sha256: &str) -> Value {
    json!({
        "manifest": {
            "id": "creso.pdf-viewer",
            "name": "PDF Viewer",
            "description": "",
            "version": "2.0.0",
            "api_version": 1,
            "kind": "extension",
            "platform": platform,
            "editors": [{"id": "pdf", "title": "PDF Viewer", "extensions": ["pdf"], "surface": "canvas"}]
        },
        "sha256": sha256
    })
}

fn resolve(entry: &Value, platform: &str) -> Result<Vec<Release>, AddonError> {
    Ok(check(&catalog_of(entry), platform)?.releases)
}

fn catalog_of(entry: &Value) -> Value {
    json!({"schema": 1, "releases": [], "canvas_extensions": [entry]})
}

fn only(releases: &[Release]) -> Result<&Release, AddonError> {
    match releases {
        [release] => Ok(release),
        _ => Err(AddonError::Invalid("expected exactly one release")),
    }
}

fn with_packages(mut entry: Value, packages: Value) -> Value {
    if let Some(object) = entry.as_object_mut() {
        object.insert("packages".into(), packages);
    }
    entry
}

fn multi_platform() -> Value {
    with_packages(
        viewer("macos-aarch64", &"aa".repeat(32)),
        json!({
            "linux-x86_64": {"sha256": "bb".repeat(32)},
            "linux-aarch64": {"sha256": "cc".repeat(32)},
        }),
    )
}

#[test]
fn picks_the_package_for_each_platform() -> Result<(), AddonError> {
    for (platform, digest, package) in [
        ("macos-aarch64", "aa", None),
        ("linux-x86_64", "bb", Some("linux-x86_64")),
        ("linux-aarch64", "cc", Some("linux-aarch64")),
    ] {
        let releases = resolve(&multi_platform(), platform)?;
        let release = only(&releases)?;
        assert_eq!(release.manifest.platform.as_deref(), Some(platform));
        assert_eq!(release.sha256, digest.repeat(32));
        assert_eq!(release.package_platform.as_deref(), package);
    }
    Ok(())
}

#[test]
fn keeps_the_own_package_when_the_platform_has_none() -> Result<(), AddonError> {
    let releases = resolve(&multi_platform(), "windows-x86_64")?;
    let release = only(&releases)?;
    assert_eq!(release.manifest.platform.as_deref(), Some("macos-aarch64"));
    assert_eq!(release.sha256, "aa".repeat(32));
    assert_eq!(release.package_platform, None);
    Ok(())
}

#[test]
fn old_single_package_entries_still_load() -> Result<(), AddonError> {
    let releases = resolve(&viewer("macos-aarch64", &"aa".repeat(32)), "linux-x86_64")?;
    let release = only(&releases)?;
    assert_eq!(release.manifest.platform.as_deref(), Some("macos-aarch64"));
    assert_eq!(release.package_platform, None);
    let releases = resolve(&viewer("macos-aarch64", &"aa".repeat(32)), "macos-aarch64")?;
    assert_eq!(only(&releases)?.sha256, "aa".repeat(32));
    Ok(())
}

#[test]
fn reports_why_a_package_is_unavailable() -> Result<(), AddonError> {
    let releases = resolve(&viewer("plan9-mips", &"aa".repeat(32)), "plan9-mips")?;
    let release = only(&releases)?;
    assert_eq!(
        release.manifest.incompatibility(),
        Some(Incompatibility::Platform)
    );
    assert!(!release.manifest.compatible());
    assert_eq!(
        Incompatibility::Platform.message(),
        "Not available on this platform."
    );
    Ok(())
}

#[test]
fn rejects_invalid_platform_packages() -> Result<(), AddonError> {
    let digest = "aa".repeat(32);
    let packaged = |packages| with_packages(viewer("macos-aarch64", &digest), packages);
    let own_platform = packaged(json!({"macos-aarch64": {"sha256": digest}}));
    let bad_name = packaged(json!({"Linux x86": {"sha256": digest}}));
    let bad_digest = packaged(json!({"linux-x86_64": {"sha256": "short"}}));
    let missing_digest = packaged(json!({"linux-x86_64": {}}));
    for entry in [own_platform, bad_name, bad_digest] {
        let verified = check(&catalog_of(&entry), "linux-x86_64")?;
        assert!(verified.releases.is_empty(), "{entry}");
        assert_eq!(
            reasons(&verified),
            ["Invalid add-on: invalid platform package"],
            "{entry}"
        );
    }
    let verified = check(&catalog_of(&missing_digest), "linux-x86_64")?;
    assert!(verified.releases.is_empty());
    assert!(matches!(
        verified.rejected.as_slice(),
        [(_, AddonError::Json(_))]
    ));
    Ok(())
}

#[test]
fn platform_packages_require_a_native_extension() -> Result<(), AddonError> {
    let digest = "ab".repeat(32);
    let payload = json!({"schema": 1, "releases": [{
        "manifest": {
            "id": "creso.language-rust",
            "name": "Rust",
            "description": "",
            "version": "1.0.0",
            "api_version": 1,
            "kind": "language"
        },
        "sha256": digest,
        "packages": {"linux-x86_64": {"sha256": digest}}
    }]});
    let verified = check(&payload, "linux-x86_64")?;
    assert!(verified.releases.is_empty());
    assert_eq!(
        reasons(&verified),
        ["Invalid add-on: platform packages require a native extension"]
    );
    Ok(())
}

#[test]
fn resolves_optional_download_size_per_platform() -> Result<(), AddonError> {
    let mut entry = viewer("macos-aarch64", &"aa".repeat(32));
    if let Some(obj) = entry.as_object_mut() {
        obj.insert("size".into(), json!(1_500_000));
        obj.insert(
            "packages".into(),
            json!({
                "linux-x86_64": {"sha256": "bb".repeat(32), "size": 2_250_000},
                "linux-aarch64": {"sha256": "cc".repeat(32)},
            }),
        );
    }
    assert_eq!(
        only(&resolve(&entry, "macos-aarch64")?)?.size,
        Some(1_500_000)
    );
    assert_eq!(
        only(&resolve(&entry, "linux-x86_64")?)?.size,
        Some(2_250_000)
    );
    assert_eq!(only(&resolve(&entry, "linux-aarch64")?)?.size, None);
    Ok(())
}
