use std::cell::Cell;
use std::sync::Mutex;
use std::time::Instant;

use super::{
    CLAUDE_ACP_VERSION, LATEST_FRESH, ResolvedRelease, choose_release, latest_release,
    lookup_status_error, newer_of, parse_latest_release,
};

const ASSET: &str = "claude-agent-acp-linux-x64.tar.gz";
const HASH: &str = "ab2a823c1f5d6c724b2fdea075ee8c7998f4a0507357d574c94f01cd71d36979";

fn release_json(tag: &str, digest: &str) -> String {
    format!(
        r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"body":"notes",
            "assets":[{{"name":"other.zip","digest":"sha256:{HASH}"}},
                      {{"name":"{ASSET}","digest":"{digest}"}}]}}"#
    )
}

#[test]
fn reads_version_url_and_hash_of_the_platform_asset() -> Result<(), String> {
    let release = parse_latest_release(
        &release_json("v1.2.3", &format!("sha256:{}", HASH.to_uppercase())),
        ASSET,
    )?;
    assert_eq!(
        release,
        ResolvedRelease {
            version: String::from("1.2.3"),
            name: String::from(ASSET),
            url: format!(
                "https://github.com/agentclientprotocol/claude-agent-acp/releases/download/v1.2.3/{ASSET}"
            ),
            sha256: String::from(HASH),
        }
    );
    Ok(())
}

#[test]
fn refuses_releases_without_a_usable_hash_or_tag() {
    let ok_digest = format!("sha256:{HASH}");
    assert!(parse_latest_release(&release_json("v1.2.3", "md5:abc"), ASSET).is_err());
    assert!(parse_latest_release(&release_json("v1.2.3", "sha256:abc"), ASSET).is_err());
    assert!(parse_latest_release(&release_json("v1.2.3", &ok_digest), "missing.zip").is_err());
    assert!(parse_latest_release(&release_json("v../../x", &ok_digest), ASSET).is_err());
    assert!(parse_latest_release(&release_json("latest", &ok_digest), ASSET).is_err());
    let prerelease =
        release_json("v1.2.3", &ok_digest).replace(r#""prerelease":false"#, r#""prerelease":true"#);
    assert!(parse_latest_release(&prerelease, ASSET).is_err());
    assert!(parse_latest_release("<html>", ASSET).is_err());
}

#[test]
fn never_installs_an_older_release_than_the_pinned_one() -> Result<(), String> {
    let pinned = ResolvedRelease {
        version: String::from(CLAUDE_ACP_VERSION),
        name: String::from(ASSET),
        url: String::from("pinned"),
        sha256: String::from(HASH),
    };
    let older = parse_latest_release(&release_json("v0.0.1", &format!("sha256:{HASH}")), ASSET)?;
    assert_eq!(newer_of(older, Some(pinned.clone())), pinned);
    let newer = parse_latest_release(&release_json("v999.0.0", &format!("sha256:{HASH}")), ASSET)?;
    assert_eq!(newer_of(newer.clone(), Some(pinned)), newer);
    Ok(())
}

fn release(version: &str) -> ResolvedRelease {
    ResolvedRelease {
        version: version.to_owned(),
        name: String::from(ASSET),
        url: format!("https://example.test/{version}"),
        sha256: String::from(HASH),
    }
}

#[test]
fn a_failed_lookup_never_reinstalls_the_installed_version() {
    let failed = || Err(String::from("limit"));
    let pinned = || Some(release("0.119.2"));
    // The reported bug: 0.119.2 was downloaded again and reported as an update.
    for installed in ["0.119.2", "0.120.0"] {
        assert_eq!(
            choose_release(failed(), pinned(), Some(installed)),
            failed()
        );
    }
    // The pinned release still helps an older or missing adapter.
    for installed in [Some("0.118.1"), None] {
        assert_eq!(
            choose_release(failed(), pinned(), installed),
            Ok(release("0.119.2"))
        );
    }
    assert_eq!(
        choose_release(Ok(release("0.120.0")), pinned(), Some("0.119.2")),
        Ok(release("0.120.0"))
    );
}

#[test]
fn the_release_that_was_offered_is_installed_without_asking_again() {
    let cache = Mutex::new(None);
    let requests = Cell::new(0);
    let ask = |answer: Result<ResolvedRelease, String>| {
        latest_release(&cache, || {
            requests.set(requests.get() + 1);
            answer
        })
    };
    assert_eq!(
        ask(Err(String::from("offline"))),
        Err(String::from("offline"))
    );
    assert_eq!(ask(Ok(release("0.120.0"))), Ok(release("0.120.0")));
    assert_eq!(ask(Err(String::from("limit"))), Ok(release("0.120.0")));
    assert_eq!(requests.get(), 2);
}

#[test]
fn an_old_answer_is_refreshed_and_only_kept_when_that_fails() {
    // A machine that just started has no `Instant` this far back.
    let Some(asked) = Instant::now().checked_sub(LATEST_FRESH) else {
        return;
    };
    let cache = Mutex::new(Some((asked, release("0.120.0"))));
    assert_eq!(
        latest_release(&cache, || Err(String::from("limit"))),
        Ok(release("0.120.0"))
    );
    assert_eq!(
        latest_release(&cache, || Ok(release("0.121.0"))),
        Ok(release("0.121.0"))
    );
}

#[test]
fn a_used_up_request_limit_says_when_to_try_again() {
    let limited = |reset| lookup_status_error(403, Some("0"), reset, 1_000);
    assert!(limited(Some("2500")).ends_with("Try again in 25 minutes."));
    assert!(limited(Some("1010")).ends_with("Try again in a minute."));
    assert!(limited(Some("900")).ends_with("Try again in a minute."));
    assert!(limited(None).ends_with("Try again later."));
    assert!(lookup_status_error(429, None, None, 0).contains("request limit"));
    assert!(lookup_status_error(403, Some("12"), None, 0).contains("HTTP 403"));
    assert!(lookup_status_error(500, None, None, 0).contains("HTTP 500"));
}
