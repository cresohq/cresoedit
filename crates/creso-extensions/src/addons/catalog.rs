use std::collections::HashSet;
use std::time::Duration;

use ring::signature::{ED25519, UnparsedPublicKey};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use super::{AddonError, AddonKind, AddonManifest, LANGUAGE_PREFIX, MAX_PACKAGE, read_limited};

/// GitHub organization hosting `cresoedit` and `cresoedit-addons`.
///
/// Keep scripts and workflows in sync with this value (`scripts/publish-extensions.py`,
/// `.github/workflows/extension-release.yml`, addon READMEs).
pub(crate) const GITHUB_OWNER: &str = "cresohq";
const ADDONS_REPO: &str = "cresoedit-addons";
const CATALOG_REF: &str = "addon-catalog";
const CATALOG_FILE: &str = "catalog-v2.json";
const MAX_CATALOG: usize = 1024 * 1024;
/// Catalog payload schema accepted by this build.
pub(crate) const CATALOG_SCHEMA: u32 = 1;

/// Signed catalog URL (`schema: 1` payload inside Ed25519 envelope).
///
/// File name stays `catalog-v2.json` for historical branch layout; the JSON payload uses
/// `"schema": 1`. There is no fallback to older catalog URLs.
#[must_use]
pub(crate) fn catalog_url() -> String {
    format!(
        "https://raw.githubusercontent.com/{GITHUB_OWNER}/{ADDONS_REPO}/{CATALOG_REF}/{CATALOG_FILE}"
    )
}

fn release_zip_url(id: &str, version: &str) -> String {
    format!(
        "https://github.com/{GITHUB_OWNER}/{ADDONS_REPO}/releases/download/addon-{id}-v{version}/{id}-{version}.zip"
    )
}

/// A versioned package from the authenticated store catalog.
#[derive(Debug, Clone, Deserialize)]
pub struct Release {
    /// Metadata signed by the catalog publisher.
    pub manifest: AddonManifest,
    sha256: String,
}

/// Verified store metadata and a download client.
#[derive(Debug, Clone)]
pub struct StoreCatalog {
    agent: ureq::Agent,
    releases: Vec<Release>,
}

#[derive(Deserialize)]
struct SignedCatalog {
    payload: String,
    signature: String,
}

#[derive(Deserialize)]
struct Catalog {
    schema: u32,
    releases: Vec<Release>,
    // Older builds ignore this field and can still read their supported release kinds.
    #[serde(default)]
    image_tools: Vec<Release>,
}

impl StoreCatalog {
    /// Downloads and authenticates the catalog. Run in the background.
    ///
    /// # Errors
    /// Returns an error if the catalog cannot be retrieved or verified.
    pub fn fetch() -> Result<Self, AddonError> {
        let key = option_env!("CRESO_ADDON_PUBLIC_KEY")
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .unwrap_or_else(|| include_str!("catalog-key.txt").trim());
        let key = decode_hex::<32>(key).ok_or(AddonError::Verification)?;
        let agent = agent();
        let bytes = fetch(&agent, &catalog_url(), MAX_CATALOG)?;
        let releases = verify(&bytes, key)?;
        Ok(Self { agent, releases })
    }

    /// All releases in the catalog, ordered by ID and descending version.
    pub fn releases(&self) -> &[Release] {
        &self.releases
    }

    /// Selects the latest compatible release for a built-in grammar slot.
    pub fn language_release(&self, id: &str) -> Option<&Release> {
        self.releases.iter().find(|release| {
            release.manifest.id.strip_prefix(LANGUAGE_PREFIX) == Some(id)
                && release.manifest.compatible()
        })
    }

    /// Downloads the ZIP and verifies its hash against this authenticated catalog.
    ///
    /// # Errors
    /// Fails if the release is incompatible, the download fails or its digest differs.
    pub fn download(&self, release: &Release) -> Result<Vec<u8>, AddonError> {
        let release = self
            .releases
            .iter()
            .find(|entry| entry.manifest == release.manifest && entry.sha256 == release.sha256)
            .ok_or(AddonError::Verification)?;
        if !release.manifest.compatible() {
            return Err(AddonError::Incompatible(release.manifest.api_version));
        }
        let id = &release.manifest.id;
        let version = release.manifest.version.to_string();
        let bytes = fetch(&self.agent, &release_zip_url(id, &version), MAX_PACKAGE)?;
        let digest = format!("{:x}", Sha256::digest(&bytes));
        if digest != release.sha256 {
            return Err(AddonError::Verification);
        }
        Ok(bytes)
    }
}

fn verify(bytes: &[u8], key: [u8; 32]) -> Result<Vec<Release>, AddonError> {
    let signed: SignedCatalog = serde_json::from_slice(bytes)?;
    let signature = decode_hex::<64>(&signed.signature).ok_or(AddonError::Verification)?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(signed.payload.as_bytes(), &signature)
        .map_err(|_| AddonError::Verification)?;
    let mut catalog: Catalog = serde_json::from_str(&signed.payload)?;
    if catalog.schema != CATALOG_SCHEMA {
        return Err(AddonError::Invalid("unsupported catalog schema"));
    }
    if catalog
        .image_tools
        .iter()
        .any(|entry| entry.manifest.kind != AddonKind::ImageTool)
        || catalog
            .releases
            .iter()
            .any(|entry| entry.manifest.kind == AddonKind::ImageTool)
    {
        return Err(AddonError::Invalid("invalid release kind in catalog"));
    }
    catalog.releases.append(&mut catalog.image_tools);
    let mut versions = HashSet::new();
    for release in &catalog.releases {
        release.manifest.validate()?;
        if !release.manifest.version.build.is_empty()
            || decode_hex::<32>(&release.sha256).is_none()
            || !versions.insert((&release.manifest.id, &release.manifest.version))
        {
            return Err(AddonError::Invalid("invalid or duplicate catalog release"));
        }
    }
    catalog.releases.sort_by(|a, b| {
        a.manifest
            .id
            .cmp(&b.manifest.id)
            .then_with(|| b.manifest.version.cmp(&a.manifest.version))
    });
    Ok(catalog.releases)
}

fn decode_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    // `from_str_radix` alone would accept a leading `+`, so require pure hex digits.
    if text.len() != N * 2 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut result = [0; N];
    let (pairs, _) = text.as_bytes().as_chunks::<2>();
    for (byte, pair) in result.iter_mut().zip(pairs) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(result)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into()
}

fn fetch(agent: &ureq::Agent, url: &str, limit: usize) -> Result<Vec<u8>, AddonError> {
    let mut response = agent
        .get(url)
        .header("User-Agent", "CresoEdit")
        .call()
        .map_err(Box::new)?;
    read_limited(response.body_mut().as_reader(), limit)
}

#[cfg(test)]
mod tests {
    use ring::signature::{Ed25519KeyPair, KeyPair as _};
    use serde_json::{Value, json};

    use super::{
        ADDONS_REPO, AddonError, CATALOG_FILE, GITHUB_OWNER, catalog_url, decode_hex,
        release_zip_url, verify,
    };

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
            release_zip_url("creso.language-rust", "1.2.3"),
            format!(
                "https://github.com/{GITHUB_OWNER}/{ADDONS_REPO}/releases/download/addon-creso.language-rust-v1.2.3/creso.language-rust-1.2.3.zip"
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
        assert!(verify(&serde_json::to_vec(&signed)?, public_key)?.is_empty());
        signed
            .as_object_mut()
            .ok_or(AddonError::Verification)?
            .insert("payload".into(), json!(r#"{"schema":1,"releases":[{}]}"#));
        assert!(matches!(
            verify(&serde_json::to_vec(&signed)?, public_key),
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
                public_key
            ),
            Err(AddonError::Json(_))
        ));
        assert!(matches!(
            verify(
                &serde_json::to_vec(&json!({"payload": payload, "signature": "bad"}))?,
                public_key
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
            verify(&serde_json::to_vec(&signed)?, other_key),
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
        let releases = verify(&serde_json::to_vec(&signed)?, public_key)?;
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
        let releases = verify(&serde_json::to_vec(&signed)?, public_key)?;
        assert_eq!(releases.len(), 2);
        assert!(
            releases
                .iter()
                .any(|entry| entry.manifest.id == "test.image-tool")
        );
        Ok(())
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
                    verify(&serde_json::to_vec(&signed)?, public_key),
                    Err(AddonError::Invalid(message)) if message == reason
                ),
                "{payload}"
            );
        }
        Ok(())
    }
}
