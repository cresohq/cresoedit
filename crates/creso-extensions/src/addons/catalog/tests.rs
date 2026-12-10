use ring::signature::{Ed25519KeyPair, KeyPair as _};
use serde_json::{Value, json};

use super::{
    ADDONS_REPO, AddonError, CATALOG_FILE, GITHUB_OWNER, catalog_url, decode_hex, release_zip_url,
    verify,
};

mod platforms;

const MAC: &str = "macos-aarch64";

#[test]
fn github_urls_are_anchored_to_owner_constant() {
    let catalog = catalog_url();
    assert!(
        catalog.starts_with(&format!(
            "https://raw.githubusercontent.com/{GITHUB_OWNER}/{ADDONS_REPO}/"
        )),
        "catalog URL must use {GITHUB_OWNER}/{ADDONS_REPO}"
    );
    assert!(
        catalog.ends_with(CATALOG_FILE),
        "catalog URL must end with {CATALOG_FILE}"
    );
    assert_eq!(
        release_zip_url("creso.language-rust", "1.2.3", None),
        format!(
            "https://github.com/{GITHUB_OWNER}/{ADDONS_REPO}/releases/download/addon-creso.language-rust-v1.2.3/creso.language-rust-1.2.3.zip"
        )
    );
    assert_eq!(
        release_zip_url("creso.pdf-viewer", "1.1.0", Some("linux-x86_64")),
        format!(
            "https://github.com/{GITHUB_OWNER}/{ADDONS_REPO}/releases/download/addon-creso.pdf-viewer-v1.1.0/creso.pdf-viewer-1.1.0-linux-x86_64.zip"
        )
    );
}

fn signed_catalog(payload: &str) -> Result<(Value, [u8; 32]), AddonError> {
    let pair =
        Ed25519KeyPair::from_seed_unchecked(&[94; 32]).map_err(|_| AddonError::Verification)?;
    let public_key = pair
        .public_key()
        .as_ref()
        .try_into()
        .map_err(|_| AddonError::Verification)?;
    let signature = pair.sign(payload.as_bytes());
    Ok((
        json!({
            "payload": payload,
            "signature": hex(signature.as_ref()),
        }),
        public_key,
    ))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

fn release(id: &str, version: &str, sha256: &str) -> Value {
    json!({
        "manifest": {
            "id": id,
            "name": "Test language",
            "description": "",
            "version": version,
            "api_version": 1,
            "kind": "language"
        },
        "sha256": sha256
    })
}

#[test]
fn decode_hex_accepts_exact_length_and_rejects_malformed_input() {
    assert_eq!(decode_hex::<2>("0aFf"), Some([0x0a, 0xff]));
    assert_eq!(decode_hex::<2>("0aF"), None, "too short");
    assert_eq!(decode_hex::<2>("0aFf00"), None, "too long");
    assert_eq!(decode_hex::<2>("0aZz"), None, "non-hex digits");
    assert_eq!(decode_hex::<2>("+a0b"), None, "sign is not a hex digit");
    assert_eq!(decode_hex::<1>("é"), None, "non-ascii");
}

#[test]
fn verifies_signed_catalog_and_rejects_tampering() -> Result<(), AddonError> {
    let (mut signed, public_key) = signed_catalog(r#"{"schema":1,"releases":[]}"#)?;
    assert!(verify(&serde_json::to_vec(&signed)?, public_key, MAC)?.is_empty());
    signed
        .as_object_mut()
        .ok_or(AddonError::Verification)?
        .insert("payload".into(), json!(r#"{"schema":1,"releases":[{}]}"#));
    assert!(matches!(
        verify(&serde_json::to_vec(&signed)?, public_key, MAC),
        Err(AddonError::Verification)
    ));
    Ok(())
}

#[test]
fn rejects_missing_malformed_and_untrusted_signatures() -> Result<(), AddonError> {
    let payload = r#"{"schema":1,"releases":[]}"#;
    let (signed, public_key) = signed_catalog(payload)?;
    assert!(matches!(
        verify(
            &serde_json::to_vec(&json!({"payload": payload}))?,
            public_key,
            MAC
        ),
        Err(AddonError::Json(_))
    ));
    assert!(matches!(
        verify(
            &serde_json::to_vec(&json!({"payload": payload, "signature": "bad"}))?,
            public_key,
            MAC
        ),
        Err(AddonError::Verification)
    ));
    let other =
        Ed25519KeyPair::from_seed_unchecked(&[17; 32]).map_err(|_| AddonError::Verification)?;
    let other_key = other
        .public_key()
        .as_ref()
        .try_into()
        .map_err(|_| AddonError::Verification)?;
    assert!(matches!(
        verify(&serde_json::to_vec(&signed)?, other_key, MAC),
        Err(AddonError::Verification)
    ));
    Ok(())
}

#[test]
fn sorts_releases_by_id_and_descending_semver() -> Result<(), AddonError> {
    let digest = "ab".repeat(32);
    let payload = json!({"schema": 1, "releases": [
        release("creso.language-rust", "1.0.0", &digest),
        release("creso.language-python", "1.9.0", &digest),
        release("creso.language-python", "1.10.0", &digest),
    ]});
    let (signed, public_key) = signed_catalog(&payload.to_string())?;
    let releases = verify(&serde_json::to_vec(&signed)?, public_key, MAC)?;
    let ordered: Vec<_> = releases
        .iter()
        .map(|entry| {
            (
                entry.manifest.id.as_str(),
                entry.manifest.version.to_string(),
            )
        })
        .collect();
    assert_eq!(
        ordered,
        [
            ("creso.language-python", "1.10.0".into()),
            ("creso.language-python", "1.9.0".into()),
            ("creso.language-rust", "1.0.0".into()),
        ]
    );
    Ok(())
}

#[test]
fn reads_image_tools_alongside_existing_release_kinds() -> Result<(), AddonError> {
    let digest = "ab".repeat(32);
    let image_tool = json!({
        "manifest": {
            "id": "test.image-tool",
            "name": "Test image tool",
            "description": "",
            "version": "1.0.0",
            "api_version": 1,
            "kind": "image-tool",
            "platform": "macos-aarch64",
            "image_formats": ["png"],
            "commands": [{"id": "crop", "label": "Crop"}]
        },
        "sha256": digest
    });
    let payload = json!({
        "schema": 1,
        "releases": [release("creso.language-rust", "1.0.0", &digest)],
        "image_tools": [image_tool]
    });
    let (signed, public_key) = signed_catalog(&payload.to_string())?;
    let releases = verify(&serde_json::to_vec(&signed)?, public_key, MAC)?;
    assert_eq!(releases.len(), 2);
    assert!(
        releases
            .iter()
            .any(|entry| entry.manifest.id == "test.image-tool")
    );
    Ok(())
}

#[test]
fn reads_paged_documents_and_rejects_them_in_other_lists() -> Result<(), AddonError> {
    let digest = "ab".repeat(32);
    let viewer = json!({
        "manifest": {
            "id": "creso.pdf-viewer",
            "name": "PDF Viewer",
            "description": "",
            "version": "1.0.0",
            "api_version": 1,
            "kind": "paged-document",
            "platform": "macos-aarch64",
            "document_formats": ["pdf"]
        },
        "sha256": digest
    });
    let misplaced = json!({"schema": 1, "releases": [&viewer]});
    let payload = json!({
        "schema": 1,
        "releases": [release("creso.language-rust", "1.0.0", &digest)],
        "paged_documents": [viewer]
    });
    let (signed, public_key) = signed_catalog(&payload.to_string())?;
    let releases = verify(&serde_json::to_vec(&signed)?, public_key, MAC)?;
    let viewer_release = releases
        .iter()
        .find(|entry| entry.manifest.id == "creso.pdf-viewer")
        .ok_or(AddonError::Invalid("missing viewer"))?;
    assert_eq!(viewer_release.manifest.kind.max_package(), 32 * 1024 * 1024);

    let (signed, public_key) = signed_catalog(&misplaced.to_string())?;
    assert!(verify(&serde_json::to_vec(&signed)?, public_key, MAC).is_err());
    Ok(())
}

#[test]
fn download_timeout_grows_with_the_package_limit() {
    assert_eq!(super::download_timeout(0), super::BASE_TIMEOUT);
    assert_eq!(
        super::download_timeout(4 * 1024 * 1024),
        std::time::Duration::from_secs(46)
    );
    assert_eq!(
        super::download_timeout(32 * 1024 * 1024),
        std::time::Duration::from_secs(158)
    );
}

#[test]
fn rejects_invalid_metadata_even_when_the_catalog_is_signed() -> Result<(), AddonError> {
    let digest = "ab".repeat(32);
    let valid = release("creso.language-rust", "1.0.0", &digest);
    for (payload, reason) in [
        (
            json!({"schema": 2, "releases": []}),
            "unsupported catalog schema",
        ),
        (
            json!({"schema": 1, "releases": [valid, valid]}),
            "invalid or duplicate catalog release",
        ),
        (
            json!({"schema": 1, "releases": [
                release("creso.language-rust", "1.0.0+build", &digest)
            ]}),
            "invalid or duplicate catalog release",
        ),
        (
            json!({"schema": 1, "releases": [
                release("creso.language-rust", "1.0.0", "short")
            ]}),
            "invalid or duplicate catalog release",
        ),
        (
            json!({"schema": 1, "releases": [
                release("creso.rust", "1.0.0", &digest)
            ]}),
            "invalid language extension ID",
        ),
    ] {
        let (signed, public_key) = signed_catalog(&payload.to_string())?;
        assert!(
            matches!(
                verify(&serde_json::to_vec(&signed)?, public_key, MAC),
                Err(AddonError::Invalid(message)) if message == reason
            ),
            "{payload}"
        );
    }
    Ok(())
}
