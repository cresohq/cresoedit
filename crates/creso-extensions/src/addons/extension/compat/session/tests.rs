use std::path::{Path, PathBuf};

use serde_json::Value;

use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn fixtures(version: u32) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/addons/extension/compat/fixtures")
        .join(format!("session-v{version}"))
}

/// Every recording of `version` as `(host, extension)` JSON.
fn recordings(version: u32) -> Result<Vec<(Value, Value)>, Box<dyn std::error::Error>> {
    let mut pairs = Vec::new();
    for entry in std::fs::read_dir(fixtures(version))? {
        let mut pair: serde_json::Map<String, Value> =
            serde_json::from_str(&std::fs::read_to_string(entry?.path())?)?;
        let host = pair.remove("host").ok_or("missing `host`")?;
        let extension = pair.remove("extension").ok_or("missing `extension`")?;
        pairs.push((host, extension));
    }
    Ok(pairs)
}

#[test]
fn every_supported_version_has_an_adapter_and_recordings() -> TestResult {
    assert_eq!(*SUPPORTED_SESSION_APIS.end(), VERSION);
    let expected_oldest = VERSION.saturating_sub(1).max(FIRST_STABLE_SESSION_API);
    assert_eq!(OLDEST_SESSION_API, expected_oldest);
    assert!(SUPPORTED_SESSION_APIS.clone().count() <= 2);
    for version in SUPPORTED_SESSION_APIS {
        let protocol = SessionProtocol::negotiate(version)
            .ok_or_else(|| format!("session API {version} has no adapter"))?;
        assert_eq!(protocol.api_version(), version);
        assert!(
            !recordings(version)?.is_empty(),
            "session API {version} has no recordings"
        );
    }
    assert!(SessionProtocol::negotiate(OLDEST_SESSION_API - 1).is_none());
    assert!(SessionProtocol::negotiate(VERSION + 1).is_none());
    Ok(())
}

#[test]
fn recordings_decode_and_re_encode_unchanged() -> TestResult {
    for version in SUPPORTED_SESSION_APIS {
        let protocol = SessionProtocol::negotiate(version).ok_or("unsupported")?;
        for (host, extension) in recordings(version)? {
            let message: HostMessage = serde_json::from_value(host.clone())?;
            assert_eq!(serde_json::to_value(protocol.host(&message))?, host);
            let message: ExtensionMessage = serde_json::from_value(extension.clone())?;
            assert_eq!(
                serde_json::to_value(protocol.extension(message))?,
                extension
            );
        }
    }
    Ok(())
}

#[test]
fn the_current_version_does_not_copy_messages() {
    let message = HostMessage::Shutdown;
    assert!(matches!(
        SessionProtocol::Current.host(&message),
        Cow::Borrowed(_)
    ));
}

#[test]
fn the_ready_version_must_be_supported_and_not_newer_than_the_host() {
    assert_eq!(
        accept(VERSION, VERSION).ok(),
        Some(SessionProtocol::Current)
    );
    let message = |host, extension| match accept(host, extension) {
        Err(ExtensionError::Incompatible(message)) => message,
        other => format!("{other:?}"),
    };
    assert!(message(VERSION, VERSION + 1).contains("Update CresoEdit or the extension"));
    assert!(message(VERSION + 1, VERSION + 1).contains("Update CresoEdit or the extension"));
    assert!(message(VERSION, OLDEST_SESSION_API - 1).contains("no longer supports"));
}
