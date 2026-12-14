use ring::signature::{Ed25519KeyPair, KeyPair as _};
use serde_json::{Value, json};

use super::{
    ADDONS_REPO, AddonError, CATALOG_FILE, GITHUB_OWNER, Release, Verified, catalog_url,
    decode_hex, release_zip_url, verify,
};

mod canvas;
mod platforms;
mod serial;
mod source;

#[test]
fn multi_purpose_packages_have_their_own_catalog_section() -> Result<(), AddonError> {
    let entry = json!({
        "manifest": {
            "id": "test.any", "version": "1.0.0", "kind": "extension", "api_version": 1,
            "name": "Example", "description": "", "platform": MAC,
            "commands": [{"id":"count", "label":"Count", "status_label":"Words"}]
        },
        "sha256": "a".repeat(64)
    });
    let verified = check(
        &json!({"schema":1,"releases":[entry],"extensions":[entry]}),
        MAC,
    )?;
    assert_eq!(verified.releases.len(), 1);
    assert_eq!(verified.rejected.len(), 1);
    Ok(())
}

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

/// Signs `payload` and verifies it for `platform` on a machine that has seen no serial yet.
fn check(payload: &Value, platform: &str) -> Result<Verified, AddonError> {
    let (signed, public_key) = signed_catalog(&payload.to_string())?;
    verify(&serde_json::to_vec(&signed)?, public_key, platform, 0)
}

fn releases(payload: &Value) -> Result<Vec<Release>, AddonError> {
    Ok(check(payload, MAC)?.releases)
}

/// The reasons of all skipped entries.
fn reasons(verified: &Verified) -> Vec<String> {
    verified
        .rejected
        .iter()
        .map(|(_, error)| error.to_string())
        .collect()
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
    let verified = verify(&serde_json::to_vec(&signed)?, public_key, MAC, 0)?;
    assert!(verified.releases.is_empty());
    assert_eq!(verified.serial, 0);
    signed
        .as_object_mut()
        .ok_or(AddonError::Verification)?
        .insert("payload".into(), json!(r#"{"schema":1,"releases":[{}]}"#));
    assert!(matches!(
        verify(&serde_json::to_vec(&signed)?, public_key, MAC, 0),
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
            MAC,
            0
        ),
        Err(AddonError::Json(_))
    ));
    assert!(matches!(
        verify(
            &serde_json::to_vec(&json!({"payload": payload, "signature": "bad"}))?,
            public_key,
            MAC,
            0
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
        verify(&serde_json::to_vec(&signed)?, other_key, MAC, 0),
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
    let releases = releases(&payload)?;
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
    let releases = releases(&payload)?;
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
    let releases = releases(&payload)?;
    let viewer_release = releases
        .iter()
        .find(|entry| entry.manifest.id == "creso.pdf-viewer")
        .ok_or(AddonError::Invalid("missing viewer"))?;
    assert_eq!(viewer_release.manifest.kind.max_package(), 32 * 1024 * 1024);

    let misplaced = check(&misplaced, MAC)?;
    assert!(misplaced.releases.is_empty());
    assert_eq!(
        reasons(&misplaced),
        ["Invalid add-on: invalid release kind in catalog"]
    );
    Ok(())
}

#[test]
fn native_hex_editor_is_the_first_public_release_and_rejects_duplicate_versions()
-> Result<(), AddonError> {
    let digest = "cd".repeat(32);
    let hex = json!({
        "manifest": {
            "id": "creso.hex-editor",
            "name": "Hex Editor",
            "description": "",
            "version": "1.0.0",
            "api_version": 1,
            "kind": "hex-editor"
        },
        "sha256": digest
    });
    let platform = super::host_platform();
    let native: Value = toml::from_str(
        &include_str!("../../../../../extensions/hex-editor/extension.toml")
            .replace("linux-x86_64", &platform),
    )
    .map_err(|_| AddonError::Invalid("invalid Hex Editor manifest"))?;
    let entry = json!({"manifest": native, "sha256": digest});
    let verified = check(
        &json!({"schema": 1, "releases": [], "extensions": [&entry]}),
        &platform,
    )?;
    let [current] = verified.releases.as_slice() else {
        return Err(AddonError::Invalid(
            "expected the native Hex Editor release",
        ));
    };
    assert_eq!(current.manifest.id, "creso.hex-editor");
    assert_eq!(current.manifest.version.to_string(), "1.0.0");
    assert_eq!(current.manifest.editors.len(), 1);
    assert!(current.manifest.compatible());
    let duplicate = check(
        &json!({"schema": 1, "releases": [], "hex_editors": [&hex], "extensions": [entry]}),
        &platform,
    )?;
    assert!(duplicate.releases.is_empty());
    assert_eq!(duplicate.rejected.len(), 2);
    let legacy = check(
        &json!({"schema": 1, "releases": [], "hex_editors": [&hex]}),
        MAC,
    )?;
    let [retired] = legacy.releases.as_slice() else {
        return Err(AddonError::Invalid(
            "expected the retired Hex Editor package",
        ));
    };
    assert_eq!(retired.manifest.id, current.manifest.id);
    assert_eq!(
        retired.manifest.incompatibility(),
        Some(super::super::Incompatibility::Retired)
    );
    let misplaced = check(&json!({"schema": 1, "releases": [hex]}), MAC)?;
    assert!(misplaced.releases.is_empty());
    Ok(())
}

#[test]
fn native_tables_is_the_first_public_release_and_rejects_duplicate_versions()
-> Result<(), AddonError> {
    let digest = "ce".repeat(32);
    let tables = json!({
        "manifest": {
            "id": "creso.tables",
            "name": "Creso Tables",
            "description": "",
            "version": "1.0.0",
            "api_version": 1,
            "kind": "tables"
        },
        "sha256": digest
    });
    let platform = super::host_platform();
    let native: Value = toml::from_str(
        &include_str!("../../../../../extensions/tables/extension.toml")
            .replace("linux-x86_64", &platform),
    )
    .map_err(|_| AddonError::Invalid("invalid Tables manifest"))?;
    let entry = json!({"manifest": native, "sha256": digest});
    let payload = json!({"schema": 1, "releases": [], "extensions": [&entry]});
    let verified = check(&payload, &platform)?;
    let [current] = verified.releases.as_slice() else {
        return Err(AddonError::Invalid("expected the native Tables release"));
    };
    assert_eq!(current.manifest.id, "creso.tables");
    assert_eq!(current.manifest.version.to_string(), "1.0.0");
    assert_eq!(current.manifest.editors.len(), 2);
    assert!(current.manifest.compatible());
    // The local prototype used the same version. Never publish both under one asset name.
    let duplicate = check(
        &json!({"schema": 1, "releases": [], "tables": [&tables], "extensions": [entry]}),
        &platform,
    )?;
    assert!(duplicate.releases.is_empty());
    assert_eq!(duplicate.rejected.len(), 2);
    let legacy = check(
        &json!({"schema": 1, "releases": [], "tables": [&tables]}),
        MAC,
    )?;
    let [retired] = legacy.releases.as_slice() else {
        return Err(AddonError::Invalid("expected the retired Tables package"));
    };
    assert_eq!(retired.manifest.id, current.manifest.id);
    assert_eq!(
        retired.manifest.incompatibility(),
        Some(super::super::Incompatibility::Retired)
    );
    let misplaced = check(&json!({"schema": 1, "releases": [tables]}), MAC)?;
    assert!(misplaced.releases.is_empty());
    Ok(())
}

#[test]
fn native_github_stars_is_the_first_public_release_and_rejects_duplicate_versions()
-> Result<(), AddonError> {
    let digest = "cf".repeat(32);
    let stars = json!({
        "manifest": {
            "id": "creso.github-stars",
            "name": "GitHub Stars",
            "description": "",
            "version": "1.0.0",
            "api_version": 1,
            "kind": "github-stars"
        },
        "sha256": digest
    });
    let platform = super::host_platform();
    let native: Value = toml::from_str(
        &include_str!("../../../../../extensions/github-stars/extension.toml")
            .replace("linux-x86_64", &platform),
    )
    .map_err(|_| AddonError::Invalid("invalid GitHub Stars manifest"))?;
    let entry = json!({"manifest": native, "sha256": digest});
    let verified = check(
        &json!({"schema": 1, "releases": [], "extensions": [&entry]}),
        &platform,
    )?;
    let [current] = verified.releases.as_slice() else {
        return Err(AddonError::Invalid(
            "expected the native GitHub Stars release",
        ));
    };
    assert_eq!(current.manifest.id, "creso.github-stars");
    assert_eq!(current.manifest.version.to_string(), "1.0.0");
    assert_eq!(current.manifest.views.len(), 1);
    assert!(current.manifest.compatible());
    let duplicate = check(
        &json!({"schema": 1, "releases": [], "github_stars": [&stars], "extensions": [entry]}),
        &platform,
    )?;
    assert!(duplicate.releases.is_empty());
    assert_eq!(duplicate.rejected.len(), 2);
    let legacy = check(
        &json!({"schema": 1, "releases": [], "github_stars": [&stars]}),
        MAC,
    )?;
    let [retired] = legacy.releases.as_slice() else {
        return Err(AddonError::Invalid(
            "expected the retired GitHub Stars package",
        ));
    };
    assert_eq!(retired.manifest.id, current.manifest.id);
    assert_eq!(
        retired.manifest.incompatibility(),
        Some(super::super::Incompatibility::Retired)
    );
    let misplaced = check(&json!({"schema": 1, "releases": [stars]}), MAC)?;
    assert!(misplaced.releases.is_empty());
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
fn rejects_an_unsupported_schema_even_when_the_catalog_is_signed() {
    assert!(matches!(
        check(&json!({"schema": 2, "releases": []}), MAC),
        Err(AddonError::Invalid("unsupported catalog schema"))
    ));
}

/// An invalid entry is skipped on its own; the valid entries of the same catalog stay
/// available.
#[test]
fn skips_only_the_invalid_entries_of_a_signed_catalog() -> Result<(), AddonError> {
    let digest = "ab".repeat(32);
    let valid = release("creso.language-python", "1.0.0", &digest);
    let duplicate = release("creso.language-rust", "1.0.0", &digest);
    for (invalid, reasons_expected) in [
        (
            vec![duplicate.clone(), duplicate],
            vec!["invalid or duplicate catalog release"; 2],
        ),
        (
            vec![release("creso.language-rust", "1.0.0+build", &digest)],
            vec!["invalid or duplicate catalog release"],
        ),
        (
            vec![release("creso.language-rust", "1.0.0", "short")],
            vec!["invalid or duplicate catalog release"],
        ),
        (
            vec![release("creso.rust", "1.0.0", &digest)],
            vec!["invalid language extension ID"],
        ),
    ] {
        let mut entries = invalid;
        entries.insert(0, valid.clone());
        let payload = json!({"schema": 1, "releases": entries});
        let verified = check(&payload, MAC)?;
        let ids: Vec<_> = verified
            .releases
            .iter()
            .map(|release| release.manifest.id.as_str())
            .collect();
        assert_eq!(ids, ["creso.language-python"], "{payload}");
        let expected: Vec<_> = reasons_expected
            .iter()
            .map(|reason| format!("Invalid add-on: {reason}"))
            .collect();
        assert_eq!(reasons(&verified), expected, "{payload}");
    }
    Ok(())
}

#[test]
fn skips_entries_that_cannot_be_parsed() -> Result<(), AddonError> {
    let digest = "ab".repeat(32);
    let mut unknown_kind = release("creso.language-go", "1.0.0", &digest);
    if let Some(kind) = unknown_kind.pointer_mut("/manifest/kind") {
        *kind = json!("future-kind");
    }
    let payload = json!({"schema": 1, "releases": [
        {},
        unknown_kind,
        release("creso.language-rust", "1.0.0", &digest),
    ]});
    let verified = check(&payload, MAC)?;
    assert_eq!(verified.releases.len(), 1);
    let ids: Vec<_> = verified
        .rejected
        .iter()
        .map(|(id, _)| id.as_str())
        .collect();
    assert_eq!(ids, ["?", "creso.language-go"]);
    assert!(
        verified
            .rejected
            .iter()
            .all(|(_, error)| matches!(error, AddonError::Json(_)))
    );
    Ok(())
}

#[test]
fn joplin_two_comes_from_the_credential_section_next_to_the_retired_one() -> Result<(), AddonError>
{
    let platform = super::host_platform();
    let native: Value = toml::from_str(
        &include_str!("../../../../../extensions/joplin/extension.toml")
            .replace("macos-aarch64", &platform),
    )
    .map_err(|_| AddonError::Invalid("invalid Joplin manifest"))?;
    let retired = json!({
        "manifest": {
            "id": "creso.joplin",
            "name": "Joplin",
            "description": "",
            "version": "1.0.0",
            "api_version": 1,
            "kind": "document-provider",
            "platform": platform
        },
        "sha256": "ab".repeat(32)
    });
    let current = json!({"manifest": native, "sha256": "cd".repeat(32)});
    let verified = check(
        &json!({"schema": 1, "releases": [&retired], "credential_extensions": [&current]}),
        &platform,
    )?;
    let [newest, old] = verified.releases.as_slice() else {
        return Err(AddonError::Invalid("expected both Joplin releases"));
    };
    assert_eq!(newest.manifest.version.to_string(), "2.0.0");
    assert!(newest.manifest.compatible());
    assert!(newest.manifest.credential_help.is_some());
    assert!(!old.manifest.compatible(), "1.0.0 is retired");
    // In the list CresoEdit 3.0 reads, it would be installed without a credential prompt.
    let misplaced = check(
        &json!({"schema": 1, "releases": [], "extensions": [&current]}),
        &platform,
    )?;
    assert!(misplaced.releases.is_empty());
    assert_eq!(misplaced.rejected.len(), 1);
    Ok(())
}

#[test]
fn image_editor_two_comes_from_the_canvas_section_next_to_the_retired_one() -> Result<(), AddonError>
{
    let platform = super::host_platform();
    let native: Value = toml::from_str(
        &include_str!("../../../../../extensions/image-editor/extension.toml")
            .replace("macos-aarch64", &platform),
    )
    .map_err(|_| AddonError::Invalid("invalid Image Editor manifest"))?;
    let retired: Value = toml::from_str(
        &super::super::image_editor_tests::RETIRED.replace("macos-aarch64", &platform),
    )
    .map_err(|_| AddonError::Invalid("invalid Image Editor 1.0.0 manifest"))?;
    let retired = json!({"manifest": retired, "sha256": "ab".repeat(32)});
    let current = json!({"manifest": native, "sha256": "cd".repeat(32)});
    let verified = check(
        &json!({"schema": 1, "releases": [], "image_tools": [&retired], "canvas_extensions": [&current]}),
        &platform,
    )?;
    let [newest, old] = verified.releases.as_slice() else {
        return Err(AddonError::Invalid("expected both Image Editor releases"));
    };
    assert_eq!(newest.manifest.version.to_string(), "2.0.0");
    assert!(newest.manifest.compatible());
    assert!(!old.manifest.compatible(), "1.0.0 is retired");
    // In a list CresoEdit 3.0 reads, it would replace the version 3.0 can still run.
    for list in ["extensions", "credential_extensions"] {
        let misplaced = check(
            &json!({"schema": 1, "releases": [], list: [&current]}),
            &platform,
        )?;
        assert!(misplaced.releases.is_empty(), "{list}");
        assert_eq!(misplaced.rejected.len(), 1, "{list}");
    }
    // Extensions without a canvas editor stay out of the canvas list.
    let hex: Value = toml::from_str(
        &include_str!("../../../../../extensions/hex-editor/extension.toml")
            .replace("linux-x86_64", &platform),
    )
    .map_err(|_| AddonError::Invalid("invalid Hex Editor manifest"))?;
    let hex = json!({"manifest": hex, "sha256": "ef".repeat(32)});
    let misplaced = check(
        &json!({"schema": 1, "releases": [], "canvas_extensions": [&hex]}),
        &platform,
    )?;
    assert!(misplaced.releases.is_empty());
    Ok(())
}

#[test]
fn color_picker_two_comes_from_the_language_tool_section_next_to_the_retired_one()
-> Result<(), AddonError> {
    let platform = super::host_platform();
    let native: Value = toml::from_str(
        &include_str!("../../../../../extensions/color-picker/extension.toml")
            .replace("macos-aarch64", &platform),
    )
    .map_err(|_| AddonError::Invalid("invalid Color Picker manifest"))?;
    let retired = json!({
        "manifest": {
            "id": "creso.color-picker",
            "name": "Color Picker",
            "description": "",
            "version": "1.1.0",
            "api_version": 2,
            "kind": "color-picker",
            "platform": platform,
            "commands": [{"id": "edit-color-at-cursor", "label": "Edit Color Under Cursor"}]
        },
        "sha256": "ab".repeat(32)
    });
    let current = json!({"manifest": native, "sha256": "cd".repeat(32)});
    let verified = check(
        &json!({"schema": 1, "releases": [&retired], "language_tool_extensions": [&current]}),
        &platform,
    )?;
    let [newest, old] = verified.releases.as_slice() else {
        return Err(AddonError::Invalid("expected both Color Picker releases"));
    };
    assert_eq!(newest.manifest.version.to_string(), "2.0.0");
    assert!(newest.manifest.compatible());
    assert!(
        newest
            .manifest
            .language_tools
            .iter()
            .any(|tool| tool.colors)
    );
    assert_eq!(
        old.manifest.incompatibility(),
        Some(crate::addons::Incompatibility::Retired)
    );
    // CresoEdit 3.0 reads `extensions` and would replace 1.1.0 with a version it cannot run;
    // the credential and canvas lists are wrong too.
    for list in ["extensions", "credential_extensions", "canvas_extensions"] {
        let misplaced = check(
            &json!({"schema": 1, "releases": [], list: [&current]}),
            &platform,
        )?;
        assert!(misplaced.releases.is_empty(), "{list}");
        assert_eq!(misplaced.rejected.len(), 1, "{list}");
    }
    Ok(())
}
