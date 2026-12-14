use super::super::AddonError;
use super::{
    GithubAsset, GithubRelease, ReleaseSource, ReleaseUrl, is_release_download, parse_url,
    select_asset, tag_version,
};

fn source() -> ReleaseSource {
    ReleaseSource {
        owner: "some-one".into(),
        repository: "creso-hello".into(),
    }
}

#[test]
fn release_links_are_understood() -> Result<(), AddonError> {
    let latest = ReleaseUrl::Release {
        source: source(),
        tag: None,
    };
    for link in [
        "https://github.com/some-one/creso-hello",
        "github.com/some-one/creso-hello.git",
        "https://www.github.com/some-one/creso-hello/releases/",
        "https://github.com/some-one/creso-hello/releases/latest?x=1#top",
    ] {
        assert_eq!(parse_url(link)?, latest, "{link}");
    }
    assert_eq!(
        parse_url(" https://github.com/some-one/creso-hello/releases/tag/v1.2.0 ")?,
        ReleaseUrl::Release {
            source: source(),
            tag: Some("v1.2.0".into())
        }
    );
    let asset = "https://github.com/some-one/creso-hello/releases/download/v1.2.0/your-name.hello-1.2.0-linux-x86_64.zip";
    assert_eq!(
        parse_url(asset)?,
        ReleaseUrl::Asset {
            source: source(),
            url: asset.into()
        }
    );
    assert!(matches!(
        parse_url("https://github.com/some-one/creso-hello/releases/latest/download/x-linux-x86_64.zip")?,
        ReleaseUrl::Asset { url, .. } if url.contains("/releases/latest/download/")
    ));
    Ok(())
}

#[test]
fn other_links_are_refused() {
    for link in [
        "http://github.com/some-one/creso-hello",
        "https://gitlab.com/some-one/creso-hello",
        "https://github.com.evil.example/some-one/creso-hello",
        "https://github.com/some-one",
        "https://github.com/some-one/creso-hello/issues/3",
        "https://github.com/some-one/creso-hello/releases/download/v1/notes.txt",
        "https://github.com/some-one/creso-hello/releases/download/v1/../x.zip",
        "https://github.com/some-one/creso-hello/releases/tag/v1%2F2",
        "https://github.com/some_one!/creso-hello",
        "file:///tmp/x.zip",
    ] {
        assert!(
            matches!(parse_url(link), Err(AddonError::Release(_))),
            "{link}"
        );
    }
}

fn asset(name: &str) -> GithubAsset {
    GithubAsset {
        name: name.into(),
        browser_download_url: format!(
            "https://github.com/some-one/creso-hello/releases/download/v1.0.0/{name}"
        ),
    }
}

#[test]
fn the_asset_for_this_platform_is_picked() -> Result<(), AddonError> {
    let assets = [
        asset("your-name.hello-1.0.0-macos-aarch64.zip"),
        asset("your-name.hello-1.0.0-linux-x86_64.zip"),
        asset("your-name.hello-1.0.0-linux-aarch64.zip"),
        asset("your-name.hello-1.0.0-linux-x86_64.zip.sha256"),
        asset("source.tar.gz"),
    ];
    for platform in ["macos-aarch64", "linux-x86_64", "linux-aarch64"] {
        let picked = select_asset(&assets, platform)?;
        assert!(picked.name.ends_with(&format!("-{platform}.zip")));
        assert!(is_release_download(&picked.browser_download_url));
    }
    let missing = select_asset(&assets, "windows-x86_64").err();
    assert!(missing.is_some_and(|e| e.to_string().contains("no package for windows-x86_64")));
    let twice = [asset("a-linux-x86_64.zip"), asset("b-linux-x86_64.zip")];
    assert!(select_asset(&twice, "linux-x86_64").is_err());
    Ok(())
}

#[test]
fn releases_decode_and_tags_give_versions() -> Result<(), Box<dyn std::error::Error>> {
    let release: GithubRelease = serde_json::from_str(
        r#"{"tag_name":"v1.4.0","name":"x","assets":[{"name":"a-linux-x86_64.zip","browser_download_url":"https://github.com/some-one/creso-hello/releases/download/v1.4.0/a-linux-x86_64.zip","size":3}]}"#,
    )?;
    assert_eq!(release.assets.len(), 1);
    assert_eq!(
        tag_version(&release.tag_name),
        Some(semver::Version::new(1, 4, 0))
    );
    assert_eq!(tag_version("2.0.1"), Some(semver::Version::new(2, 0, 1)));
    assert_eq!(tag_version("nightly"), None);
    assert!(!is_release_download("https://example.com/a.zip"));
    assert!(!is_release_download(
        "https://github.com/x/y/releases/download/../a.zip"
    ));
    assert!(!is_release_download("https://github.com/x/y/archive/a.zip"));
    // Renamed or differently cased repositories still download from github.com.
    assert!(is_release_download(
        "https://github.com/Other/Creso-Hello/releases/download/release%2F1/a.zip"
    ));
    assert_eq!(
        source().api_url(Some("v1.0.0")),
        "https://api.github.com/repos/some-one/creso-hello/releases/tags/v1.0.0"
    );
    Ok(())
}
