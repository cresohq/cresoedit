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

/// A release whose assets are listed by name, each with its checksum file.
fn release_with(tag: &str, names: &[&str]) -> Result<Release, UpdateError> {
    let base = format!("https://github.com/cresohq/cresoedit/releases/download/{tag}");
    let assets: Vec<String> = names
        .iter()
        .map(|name| {
            format!(r#"{{"name": "{name}", "size": 10, "browser_download_url": "{base}/{name}"}}"#)
        })
        .collect();
    Release::parse(&format!(
        r#"{{"tag_name": "{tag}", "html_url": "https://github.com/cresohq/cresoedit/releases/tag/{tag}", "assets": [{}]}}"#,
        assets.join(",")
    ))
}

#[test]
fn packages_of_another_version_are_not_offered() -> TestResult {
    // The tag says 2.3.0, but the files were built for 2.2.0 (a mislabeled release).
    let release = release_with(
        "v2.3.0",
        &[
            "cresoedit-2.2.0-linux-x86_64.tar.gz",
            "cresoedit-2.2.0-linux-x86_64.tar.gz.sha256",
        ],
    )?;
    let update = available_update(
        "2.2.0",
        &release,
        Some(&installed(PackageKind::Tarball)),
        Some(Arch::X86_64),
    )
    .ok_or("no update")?;
    assert_eq!(update.package, None);

    // An older release or a downgrade through a lower tag is never an update.
    let older = release_with("v1.9.0", &["cresoedit-1.9.0-linux-x86_64.tar.gz"])?;
    let kind = installed(PackageKind::Tarball);
    assert_eq!(
        available_update("2.2.0", &older, Some(&kind), Some(Arch::X86_64)),
        None
    );
    for tag in ["v2.3", "2.3.0.1", "latest", ""] {
        assert!(release_with(tag, &[]).is_err(), "{tag}");
    }
    Ok(())
}

#[test]
fn packages_of_another_architecture_or_platform_are_not_offered() -> TestResult {
    let release = release_with(
        "v2.3.0",
        &[
            "cresoedit-2.3.0-linux-aarch64.tar.gz",
            "cresoedit-2.3.0-linux-aarch64.tar.gz.sha256",
            "cresoedit-2.3.0-windows-x86_64.zip",
            "cresoedit-2.3.0-windows-x86_64.zip.sha256",
            "cresoedit-2.3.0-windows-x86_64-setup.exe",
            "cresoedit-2.3.0-windows-x86_64-setup.exe.sha256",
            "CresoEdit-2.3.0.dmg",
        ],
    )?;
    let package = |arch| {
        available_update(
            "2.2.0",
            &release,
            Some(&installed(PackageKind::Tarball)),
            Some(arch),
        )
        .and_then(|update| update.package)
    };
    assert_eq!(package(Arch::X86_64), None);
    assert_eq!(
        package(Arch::Aarch64).map(|package| package.asset.name),
        Some(String::from("cresoedit-2.3.0-linux-aarch64.tar.gz"))
    );
    Ok(())
}

#[test]
fn a_release_with_missing_assets_offers_no_package() -> TestResult {
    let kind = installed(PackageKind::AppImage);
    for names in [
        &[][..],
        &["CresoEdit-2.3.0-x86_64.AppImage"][..],
        &["CresoEdit-2.3.0-x86_64.AppImage.sha256"][..],
        &[
            "CresoEdit-2.3.0-x86_64.AppImage.sha512",
            "CresoEdit-2.3.0-x86_64.AppImage",
        ][..],
    ] {
        let release = release_with("v2.3.0", names)?;
        let update = available_update("2.2.0", &release, Some(&kind), Some(Arch::X86_64))
            .ok_or("no update")?;
        assert_eq!(update.package, None, "{names:?}");
    }
    Ok(())
}

#[test]
fn the_windows_setup_is_offered_only_with_its_signature_and_a_pinned_key() -> TestResult {
    let setup = "cresoedit-2.3.0-windows-x86_64-setup.exe";
    let signed = release_with(
        "v2.3.0",
        &[
            setup,
            &format!("{setup}.sha256"),
            &format!("{setup}.minisig"),
        ],
    )?;
    let offered = package_with_key(&signed, PackageKind::WindowsSetup, Arch::X86_64, true)
        .ok_or("no package")?;
    assert_eq!(offered.asset.name, setup);
    assert!(offered.checksum_url.ends_with("-setup.exe.sha256"));
    assert!(
        offered
            .signature_url
            .as_deref()
            .is_some_and(|url| url.ends_with("-setup.exe.minisig"))
    );
    // Without a pinned key, Windows installs get no package, whatever the release carries.
    assert_eq!(
        package_with_key(&signed, PackageKind::WindowsSetup, Arch::X86_64, false),
        None
    );
    let shipped = available_update(
        "2.2.0",
        &signed,
        Some(&installed(PackageKind::WindowsSetup)),
        Some(Arch::X86_64),
    )
    .and_then(|update| update.package);
    assert_eq!(shipped, Some(offered), "the shipped build pins a key");
    // Without a signature asset the setup program is not offered even with a key.
    let unsigned = release_with("v2.3.0", &[setup, &format!("{setup}.sha256")])?;
    assert_eq!(
        package_with_key(&unsigned, PackageKind::WindowsSetup, Arch::X86_64, true),
        None
    );
    // The portable ZIP and other systems' installs never get the setup program.
    for kind in [PackageKind::Tarball, PackageKind::AppImage] {
        assert_eq!(package_with_key(&signed, kind, Arch::X86_64, true), None);
    }
    Ok(())
}

#[test]
fn the_packages_of_the_cresocli_command_are_no_app_update() -> TestResult {
    let release = release_with(
        "v2.3.0",
        &[
            "cresocli-2.3.0-linux-x86_64.tar.gz",
            "cresocli-2.3.0-linux-x86_64.tar.gz.sha256",
            "cresocli-2.3.0-linux-aarch64.tar.gz",
            "cresocli-2.3.0-linux-aarch64.tar.gz.sha256",
            "cresocli-2.3.0-macos-arm64.tar.gz",
            "cresocli-2.3.0-macos-arm64.tar.gz.sha256",
        ],
    )?;
    for kind in [
        PackageKind::AppImage,
        PackageKind::Tarball,
        PackageKind::Deb,
        PackageKind::Pacman,
        PackageKind::WindowsSetup,
    ] {
        for arch in [Arch::X86_64, Arch::Aarch64] {
            assert_eq!(package_with_key(&release, kind, arch, true), None);
        }
    }
    Ok(())
}

#[test]
fn a_used_up_request_limit_is_named() {
    let named = |status| name_rate_limit(Box::new(ureq::Error::StatusCode(status)).into());
    assert!(matches!(named(403), UpdateError::RateLimited));
    assert!(matches!(named(429), UpdateError::RateLimited));
    assert!(matches!(named(500), UpdateError::Http(_)));
}

/// Answers one request on a local port with `status` and `body`, and returns the address.
#[cfg(unix)]
fn serve_once(status: u16, body: String) -> Result<String, Box<dyn std::error::Error>> {
    use std::io::{BufRead as _, BufReader, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}/release", listener.local_addr()?);
    std::thread::spawn(move || -> std::io::Result<()> {
        let (stream, _) = listener.accept()?;
        let mut reader = BufReader::new(&stream);
        let mut line = String::new();
        while reader.read_line(&mut line)? > 2 {
            line.clear();
        }
        let length = body.len();
        write!(
            &stream,
            "HTTP/1.1 {status} X\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        )
    });
    Ok(url)
}

#[cfg(unix)]
#[test]
fn a_version_without_a_release_has_no_package() -> Result<(), Box<dyn std::error::Error>> {
    let agent = ureq::Agent::new_with_defaults();
    let missing = fetch_release_from(&agent, &serve_once(404, String::new())?);
    assert!(
        matches!(missing, Err(UpdateError::NoPackage)),
        "{missing:?}"
    );
    let limited = fetch_release_from(&agent, &serve_once(403, String::new())?);
    assert!(
        matches!(limited, Err(UpdateError::RateLimited)),
        "{limited:?}"
    );
    let json = r#"{"tag_name": "v5.0.0", "html_url": "https://github.com/x", "assets": []}"#;
    let found = fetch_release_from(&agent, &serve_once(200, json.to_owned())?)?;
    assert_eq!(found.version, Version::new(5, 0, 0));
    Ok(())
}
