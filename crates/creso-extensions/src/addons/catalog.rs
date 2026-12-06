use std::collections::HashSet;
use std::time::Duration;

use ring::signature::{ED25519, UnparsedPublicKey};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use super::{AddonError, AddonKind, AddonManifest, LANGUAGE_PREFIX, read_limited};

/// GitHub organization hosting `cresoedit` and `cresoedit-addons`.
///
/// Keep scripts and workflows in sync with this value (`scripts/publish-extensions.py`,
/// `.github/workflows/extension-release.yml`, addon READMEs).
pub(crate) const GITHUB_OWNER: &str = "cresohq";
const ADDONS_REPO: &str = "cresoedit-addons";
const CATALOG_REF: &str = "addon-catalog";
const CATALOG_FILE: &str = "catalog-v2.json";
const MAX_CATALOG: usize = 1024 * 1024;
/// Timeout for small requests such as the catalog itself.
const BASE_TIMEOUT: Duration = Duration::from_secs(30);
/// Slowest download rate a package download still has to tolerate.
const MIN_DOWNLOAD_BYTES_PER_SECOND: u64 = 256 * 1024;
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
    // Added with paged-document extensions (PDF Viewer); older builds ignore it.
    #[serde(default)]
    paged_documents: Vec<Release>,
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
        let limit = release.manifest.kind.max_package();
        let bytes = fetch_with_timeout(
            &self.agent,
            &release_zip_url(id, &version),
            limit,
            download_timeout(limit),
        )?;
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
            .paged_documents
            .iter()
            .any(|entry| entry.manifest.kind != AddonKind::PagedDocument)
        || catalog.releases.iter().any(|entry| {
            matches!(
                entry.manifest.kind,
                AddonKind::ImageTool | AddonKind::PagedDocument
            )
        })
    {
        return Err(AddonError::Invalid("invalid release kind in catalog"));
    }
    catalog.releases.append(&mut catalog.image_tools);
    catalog.releases.append(&mut catalog.paged_documents);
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
        .timeout_global(Some(BASE_TIMEOUT))
        .build()
        .into()
}

/// Time allowed to download `limit` bytes: the base timeout plus the size at a slow rate.
fn download_timeout(limit: usize) -> Duration {
    let bytes = u64::try_from(limit).unwrap_or(u64::MAX);
    BASE_TIMEOUT + Duration::from_secs(bytes.div_ceil(MIN_DOWNLOAD_BYTES_PER_SECOND))
}

fn fetch(agent: &ureq::Agent, url: &str, limit: usize) -> Result<Vec<u8>, AddonError> {
    fetch_with_timeout(agent, url, limit, BASE_TIMEOUT)
}

fn fetch_with_timeout(
    agent: &ureq::Agent,
    url: &str,
    limit: usize,
    timeout: Duration,
) -> Result<Vec<u8>, AddonError> {
    let mut response = agent
        .get(url)
        .config()
        .timeout_global(Some(timeout))
        .build()
        .header("User-Agent", "CresoEdit")
        .call()
        .map_err(Box::new)?;
    read_limited(response.body_mut().as_reader(), limit)
}

#[cfg(test)]
mod tests;
