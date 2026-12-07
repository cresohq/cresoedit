use std::error::Error;
use std::path::PathBuf;

use super::*;

type TestResult = Result<(), Box<dyn Error>>;

/// A release as the GitHub API returns it, reduced to a few assets.
const RELEASE_JSON: &str = r#"{
  "tag_name": "v2.3.0",
  "html_url": "https://github.com/cresohq/cresoedit/releases/tag/v2.3.0",
  "draft": false,
  "prerelease": false,
  "assets": [
    {"name": "CresoEdit-2.3.0.dmg", "size": 9, "browser_download_url": "https://github.com/cresohq/cresoedit/releases/download/v2.3.0/CresoEdit-2.3.0.dmg"},
    {"name": "CresoEdit-2.3.0-x86_64.AppImage", "size": 100, "browser_download_url": "https://github.com/cresohq/cresoedit/releases/download/v2.3.0/CresoEdit-2.3.0-x86_64.AppImage"},
    {"name": "CresoEdit-2.3.0-x86_64.AppImage.sha256", "size": 98, "browser_download_url": "https://github.com/cresohq/cresoedit/releases/download/v2.3.0/CresoEdit-2.3.0-x86_64.AppImage.sha256"},
    {"name": "cresoedit_2.3.0_amd64.deb", "size": 200, "browser_download_url": "https://github.com/cresohq/cresoedit/releases/download/v2.3.0/cresoedit_2.3.0_amd64.deb"}
  ]
}"#;

fn installed(kind: PackageKind) -> Installation {
    Installation {
        kind,
        target: PathBuf::from("/opt/cresoedit/lib/cresoedit"),
    }
}

#[test]
fn reads_a_github_release() -> TestResult {
    let release = Release::parse(RELEASE_JSON)?;
    assert_eq!(release.version, Version::new(2, 3, 0));
    assert_eq!(
        release.page_url,
        "https://github.com/cresohq/cresoedit/releases/tag/v2.3.0"
    );
    assert_eq!(release.assets.len(), 4);
    assert_eq!(
        release
            .asset("cresoedit_2.3.0_amd64.deb")
            .map(|asset| asset.size),
        Some(200)
    );
    Ok(())
}

#[test]
fn rejects_releases_it_cannot_trust() {
    for json in [
        "",
        "{}",
        r#"{"tag_name": "nightly", "html_url": "https://github.com/cresohq/cresoedit/releases/tag/nightly"}"#,
        r#"{"tag_name": "v2.3.0", "html_url": "https://example.com/releases/v2.3.0"}"#,
        r#"{"tag_name": "v2.3.0", "html_url": "https://github.com/cresohq/cresoedit/releases/tag/v2.3.0",
            "assets": [{"name": "a.deb", "size": 1, "browser_download_url": "http://github.com/a.deb"}]}"#,
    ] {
        assert!(Release::parse(json).is_err(), "{json}");
    }
}

#[test]
fn only_a_newer_release_is_an_update() -> TestResult {
    let release = Release::parse(RELEASE_JSON)?;
    for (current, newer) in [
        ("2.2.9", true),
        ("2.1.0", true),
        ("2.3.0-beta.1", true),
        ("2.3.0", false),
        ("2.3.1", false),
        ("3.0.0", false),
        ("not a version", false),
    ] {
        let update = available_update(current, &release, None, Some(Arch::X86_64));
        assert_eq!(update.is_some(), newer, "{current}");
    }
    Ok(())
}

#[test]
fn the_package_matches_the_installation_and_needs_its_checksum() -> TestResult {
    let release = Release::parse(RELEASE_JSON)?;
    let package = |installation: Option<&Installation>, arch| {
        available_update("2.1.0", &release, installation, arch).and_then(|update| update.package)
    };

    let appimage = package(Some(&installed(PackageKind::AppImage)), Some(Arch::X86_64));
    assert_eq!(
        appimage.as_ref().map(|package| package.asset.name.as_str()),
        Some("CresoEdit-2.3.0-x86_64.AppImage")
    );
    assert!(appimage.is_some_and(|package| package.checksum_url.ends_with(".AppImage.sha256")));

    // The .deb is there, but its checksum file is not.
    assert_eq!(
        package(Some(&installed(PackageKind::Deb)), Some(Arch::X86_64)),
        None
    );
    // No archive, no build for the other architecture, no packaged installation.
    assert_eq!(
        package(Some(&installed(PackageKind::Tarball)), Some(Arch::X86_64)),
        None
    );
    assert_eq!(
        package(Some(&installed(PackageKind::AppImage)), Some(Arch::Aarch64)),
        None
    );
    assert_eq!(package(Some(&installed(PackageKind::AppImage)), None), None);
    assert_eq!(package(None, Some(Arch::X86_64)), None);
    Ok(())
}

#[test]
fn a_distribution_package_hears_of_the_release_but_gets_no_package() -> TestResult {
    let release = Release::parse(RELEASE_JSON)?;
    let update = available_update(
        "2.1.0",
        &release,
        Some(&installed(PackageKind::System)),
        Some(Arch::X86_64),
    )
    .ok_or("no update")?;
    assert_eq!(update.version, release.version);
    assert_eq!(update.page_url, release.page_url);
    assert_eq!(update.package, None);
    Ok(())
}
