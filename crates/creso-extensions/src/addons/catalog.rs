mod serial;
mod source;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::Duration;

use creso_core::language_addons::{ADDONS, LanguageDefinition, Pack};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest as _, Sha256};

pub use source::{CatalogSource, is_community_id};

use super::{
    AddonError, AddonKind, AddonManifest, AddonStore, LANGUAGE_PREFIX, host_platform, read_limited,
    valid_platform,
};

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

/// Download URL of a release archive.
///
/// `platform` is `None` for the entry's own package (`<id>-<version>.zip`, the only archive older
/// app versions know) and names the target of an additional platform package
/// (`<id>-<version>-<platform>.zip`).
fn release_zip_url(id: &str, version: &str, platform: Option<&str>) -> String {
    let suffix = platform.map_or_else(String::new, |platform| format!("-{platform}"));
    format!(
        "https://github.com/{GITHUB_OWNER}/{ADDONS_REPO}/releases/download/addon-{id}-v{version}/{id}-{version}{suffix}.zip"
    )
}

/// A versioned package from the authenticated store catalog, resolved for this platform.
#[derive(Debug, Clone)]
pub struct Release {
    /// Extra language slot from the signed catalog, absent for built-in languages.
    pub language: Option<&'static Pack>,
    /// Metadata signed by the catalog publisher. For a native extension, `platform` names the
    /// package for this machine when the version ships one, or else the entry's own package
    /// (which then fails [`AddonManifest::compatible`]).
    pub manifest: AddonManifest,
    sha256: String,
    /// Target of an additional platform package, `None` for the entry's own package.
    package_platform: Option<String>,
    /// Download archive size in bytes, when published in the catalog.
    pub size: Option<u64>,
    /// Where a community extension was built from; `None` for CresoEdit's own extensions.
    pub source: Option<CatalogSource>,
}

impl Release {
    /// Whether this is a third-party extension (any ID outside `creso.*`).
    #[must_use]
    pub fn is_community(&self) -> bool {
        is_community_id(&self.manifest.id)
    }
}

/// One version of an extension as published in the catalog.
///
/// `manifest`, `sha256` and the archive `<id>-<version>.zip` describe the entry's own package,
/// the only one older app versions read. A native extension can list further packages for other
/// platforms in `packages`; their manifests equal `manifest` except for `platform`.
#[derive(Debug, Deserialize)]
struct CatalogEntry {
    #[serde(default)]
    language: Option<LanguageDefinition>,
    #[serde(skip)]
    pack: Option<&'static Pack>,
    manifest: AddonManifest,
    sha256: String,
    #[serde(default)]
    size: Option<u64>,
    // Added with Linux packages; older builds ignore it and only see the entry's own package.
    #[serde(default)]
    packages: BTreeMap<String, PlatformPackage>,
    // Added with community extensions; older builds ignore it.
    #[serde(default)]
    source: Option<CatalogSource>,
}

/// An additional platform package of a catalog entry.
#[derive(Debug, Deserialize)]
struct PlatformPackage {
    sha256: String,
    #[serde(default)]
    size: Option<u64>,
}

impl CatalogEntry {
    fn validate(&self) -> Result<(), AddonError> {
        self.manifest.validate()?;
        source::validate(&self.manifest.id, self.source.as_ref())?;
        if !self.manifest.version.build.is_empty() || decode_hex::<32>(&self.sha256).is_none() {
            return Err(AddonError::Invalid("invalid or duplicate catalog release"));
        }
        if self.packages.is_empty() {
            return Ok(());
        }
        let Some(own) = self.manifest.platform.as_deref() else {
            return Err(AddonError::Invalid(
                "platform packages require a native extension",
            ));
        };
        if self.packages.iter().any(|(platform, package)| {
            platform == own
                || !valid_platform(platform)
                || decode_hex::<32>(&package.sha256).is_none()
        }) {
            return Err(AddonError::Invalid("invalid platform package"));
        }
        Ok(())
    }

    /// Picks the package for `platform`, falling back to the entry's own package.
    fn resolve(mut self, platform: &str) -> Release {
        let own = self.manifest.platform.as_deref();
        match self.packages.remove(platform) {
            Some(package) if own.is_some_and(|own| own != platform) => {
                self.manifest.platform = Some(platform.to_owned());
                Release {
                    language: self.pack,
                    manifest: self.manifest,
                    sha256: package.sha256,
                    package_platform: Some(platform.to_owned()),
                    size: package.size,
                    source: self.source,
                }
            }
            _ => Release {
                language: self.pack,
                manifest: self.manifest,
                sha256: self.sha256,
                package_platform: None,
                size: self.size,
                source: self.source,
            },
        }
    }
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

/// Signed catalog payload. Entries stay raw JSON so one invalid entry skips only itself.
#[derive(Deserialize)]
struct Catalog {
    schema: u32,
    /// Raised with every published catalog, so an older copy can be told apart from the
    /// newest one this machine accepted. Catalogs signed before the field existed count as 0.
    #[serde(default)]
    serial: u64,
    releases: Vec<Value>,
    // Older builds ignore this field and can still read their supported release kinds.
    #[serde(default)]
    image_tools: Vec<Value>,
    // PDF Viewer 1.x (retired kind); kept so installed copies show that an update exists.
    #[serde(default)]
    paged_documents: Vec<Value>,
    // Added with the Hex Editor extension; older builds ignore it.
    #[serde(default)]
    hex_editors: Vec<Value>,
    // Added with the Creso Tables extension; older builds ignore it.
    #[serde(default)]
    tables: Vec<Value>,
    // Added with the GitHub Stars extension; older builds ignore it.
    #[serde(default)]
    github_stars: Vec<Value>,
    #[serde(default)]
    extensions: Vec<Value>,
    // Color theme packages; older builds ignore the list.
    #[serde(default)]
    themes: Vec<Value>,
    // Extensions with `credential_help`; CresoEdit 3.0 ignores the field and keeps the older
    // version, which it can still ask for the credential.
    #[serde(default)]
    credential_extensions: Vec<Value>,
    // Extensions with a canvas editor (`surface = "canvas"`), such as Image Editor 2.0;
    // CresoEdit 3.0 ignores the field and keeps the older version it can run.
    #[serde(default)]
    canvas_extensions: Vec<Value>,
    // Extensions with `[[language_tools]]`, such as Color Picker 2.0; CresoEdit 3.0 ignores the
    // field and keeps the older version, for example Color Picker 1.1.0.
    #[serde(default)]
    language_tool_extensions: Vec<Value>,
}

/// The catalog lists that hold extensions an older CresoEdit cannot run. An extension belongs
/// in its list and nowhere else, because CresoEdit 3.0 reads the other lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NewerList {
    /// Not a list of its own: everything an older CresoEdit runs.
    None,
    /// `credential_extensions`: extensions that declare `credential_help`.
    Credential,
    /// `canvas_extensions`: extensions with a canvas editor.
    Canvas,
    /// `language_tool_extensions`: extensions with language tools.
    LanguageTools,
}

impl NewerList {
    /// The list `manifest` belongs in.
    fn of(manifest: &super::AddonManifest) -> Self {
        if manifest.kind != AddonKind::Extension {
            Self::None
        } else if manifest.credential_help.is_some() {
            Self::Credential
        } else if manifest
            .editors
            .iter()
            .any(|editor| editor.surface == crate::editors::Surface::Canvas)
        {
            Self::Canvas
        } else if !manifest.language_tools.is_empty() {
            Self::LanguageTools
        } else {
            Self::None
        }
    }
}

/// An authenticated catalog resolved for one platform.
#[derive(Debug)]
struct Verified {
    serial: u64,
    releases: Vec<Release>,
    /// Skipped entries: the ID they name (or `?`) and why they were rejected.
    rejected: Vec<(String, AddonError)>,
}

impl StoreCatalog {
    /// Downloads and authenticates the catalog. Run in the background.
    ///
    /// A catalog older than the newest one accepted on this machine is refused, and a newer
    /// one is remembered in the user's add-on directory.
    ///
    /// # Errors
    /// Returns an error if the catalog cannot be retrieved or verified, or is out of date.
    pub fn fetch() -> Result<Self, AddonError> {
        let key = option_env!("CRESO_ADDON_PUBLIC_KEY")
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .unwrap_or_else(|| include_str!("catalog-key.txt").trim());
        let key = decode_hex::<32>(key).ok_or(AddonError::Verification)?;
        let serial_path = serial::path(&AddonStore::for_user()?.directory);
        let agent = agent();
        let bytes = fetch(&agent, &catalog_url(), MAX_CATALOG)?;
        let releases = accept(&bytes, key, &host_platform(), &serial_path)?;
        Ok(Self { agent, releases })
    }

    /// All releases in the catalog, ordered by ID and descending version.
    pub fn releases(&self) -> &[Release] {
        &self.releases
    }

    /// Selects the latest compatible release for a language pack.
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
        release.manifest.check_compatibility()?;
        let id = &release.manifest.id;
        let version = release.manifest.version.to_string();
        let limit = release.manifest.kind.max_package();
        let url = release_zip_url(id, &version, release.package_platform.as_deref());
        let bytes = fetch_with_timeout(&self.agent, &url, limit, download_timeout(limit))?;
        let digest = format!("{:x}", Sha256::digest(&bytes));
        if digest != release.sha256 {
            return Err(AddonError::Verification);
        }
        Ok(bytes)
    }

    /// Probes the download size of `release` in bytes. Returns the signed catalog size when
    /// present, otherwise issues a short `HEAD` request to read `Content-Length`. Run in the
    /// background.
    #[must_use]
    pub fn probe_download_size(&self, release: &Release) -> Option<u64> {
        if let Some(size) = release.size {
            return Some(size);
        }
        let release = self
            .releases
            .iter()
            .find(|entry| entry.manifest == release.manifest && entry.sha256 == release.sha256)?;
        if !release.manifest.compatible() {
            return None;
        }
        let url = release_zip_url(
            &release.manifest.id,
            &release.manifest.version.to_string(),
            release.package_platform.as_deref(),
        );
        let response = self
            .agent
            .head(&url)
            .config()
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .header("User-Agent", "CresoEdit")
            .call()
            .ok()?;
        response
            .headers()
            .get("content-length")?
            .to_str()
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|&bytes| bytes > 0)
    }
}

/// Verifies the catalog against the newest serial recorded at `serial_path` and records a
/// newer one.
fn accept(
    bytes: &[u8],
    key: [u8; 32],
    platform: &str,
    serial_path: &Path,
) -> Result<Vec<Release>, AddonError> {
    // Held until the newer serial is recorded, so an overlapping fetch of an older catalog
    // cannot check against the same old serial and overwrite the newer one (#376).
    let _lock = serial::lock(serial_path)
        .inspect_err(|error| {
            // Usually an unwritable directory, where no serial can be recorded either. The
            // check against the recorded serial still runs, just without the lock.
            tracing::warn!(%error, "could not lock the add-on catalog serial");
        })
        .ok();
    let accepted = serial::read(serial_path)?;
    let verified = verify(bytes, key, platform, accepted)?;
    for (id, error) in &verified.rejected {
        tracing::warn!(%id, %error, "skipped an invalid add-on catalog entry");
    }
    if verified.serial > accepted
        && let Err(error) = serial::record(serial_path, verified.serial)
    {
        // The catalog itself is authentic; only the rollback check for later fetches is lost.
        tracing::warn!(%error, "could not remember the add-on catalog serial");
    }
    Ok(verified.releases)
}

/// Authenticates the signed catalog, refuses it when its serial is below `accepted`, and
/// resolves each valid entry for `platform` (`<os>-<arch>`). Invalid entries are skipped.
fn verify(
    bytes: &[u8],
    key: [u8; 32],
    platform: &str,
    accepted: u64,
) -> Result<Verified, AddonError> {
    let signed: SignedCatalog = serde_json::from_slice(bytes)?;
    let signature = decode_hex::<64>(&signed.signature).ok_or(AddonError::Verification)?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(signed.payload.as_bytes(), &signature)
        .map_err(|_| AddonError::Verification)?;
    let catalog: Catalog = serde_json::from_str(&signed.payload)?;
    if catalog.schema != CATALOG_SCHEMA {
        return Err(AddonError::Invalid("unsupported catalog schema"));
    }
    if catalog.serial < accepted {
        return Err(AddonError::OutdatedCatalog {
            serial: catalog.serial,
            accepted,
        });
    }
    let serial = catalog.serial;
    let (entries, mut rejected) = parse_lists(catalog);
    // Two entries for one version are ambiguous, so neither is offered.
    let mut counts = HashMap::<_, usize>::new();
    for entry in &entries {
        *counts
            .entry((entry.manifest.id.as_str(), &entry.manifest.version))
            .or_default() += 1;
    }
    let duplicates: Vec<bool> = entries
        .iter()
        .map(|entry| {
            counts
                .get(&(entry.manifest.id.as_str(), &entry.manifest.version))
                .is_some_and(|count| *count > 1)
        })
        .collect();
    let mut releases = Vec::with_capacity(entries.len());
    for (entry, duplicate) in entries.into_iter().zip(duplicates) {
        if duplicate {
            let error = AddonError::Invalid("invalid or duplicate catalog release");
            rejected.push((entry.manifest.id, error));
        } else {
            releases.push(entry.resolve(platform));
        }
    }
    releases.sort_by(|a, b| {
        a.manifest
            .id
            .cmp(&b.manifest.id)
            .then_with(|| b.manifest.version.cmp(&a.manifest.version))
    });
    Ok(Verified {
        serial,
        releases,
        rejected,
    })
}

/// Parses the entries of every list, rejecting invalid ones and extensions in the wrong list.
fn parse_lists(catalog: Catalog) -> (Vec<CatalogEntry>, Vec<(String, AddonError)>) {
    let mut rejected = Vec::new();
    let mut entries = Vec::new();
    // Extensions CresoEdit 3.0 cannot run (they ask for a credential, draw a canvas, or bring
    // language tools) must be in their own list and nowhere else, because CresoEdit 3.0 reads
    // the other lists.
    let lists = [
        (catalog.releases, None, NewerList::None),
        (
            catalog.image_tools,
            Some(AddonKind::ImageTool),
            NewerList::None,
        ),
        (
            catalog.paged_documents,
            Some(AddonKind::PagedDocument),
            NewerList::None,
        ),
        (
            catalog.hex_editors,
            Some(AddonKind::HexEditor),
            NewerList::None,
        ),
        (catalog.tables, Some(AddonKind::Tables), NewerList::None),
        (
            catalog.github_stars,
            Some(AddonKind::GithubStars),
            NewerList::None,
        ),
        (
            catalog.extensions,
            Some(AddonKind::Extension),
            NewerList::None,
        ),
        (catalog.themes, Some(AddonKind::Theme), NewerList::None),
        (
            catalog.credential_extensions,
            Some(AddonKind::Extension),
            NewerList::Credential,
        ),
        (
            catalog.canvas_extensions,
            Some(AddonKind::Extension),
            NewerList::Canvas,
        ),
        (
            catalog.language_tool_extensions,
            Some(AddonKind::Extension),
            NewerList::LanguageTools,
        ),
    ];
    for (list, kind, newer) in lists {
        for value in list {
            let id = entry_label(&value);
            match parse_entry(value, kind) {
                Ok(entry) if NewerList::of(&entry.manifest) != newer => {
                    rejected.push((
                        id,
                        AddonError::Invalid("extension in the wrong catalog list"),
                    ));
                }
                Ok(entry) => entries.push(entry),
                Err(error) => rejected.push((id, error)),
            }
        }
    }
    (entries, rejected)
}

/// The ID an entry names, for logs about entries that cannot be read.
fn entry_label(value: &Value) -> String {
    value
        .pointer("/manifest/id")
        .and_then(Value::as_str)
        .unwrap_or("?")
        .chars()
        .take(100)
        .collect()
}

/// Reads one entry of a list that holds only `kind`, or (for `releases`, `None`) any kind but
/// the ones that have their own list.
fn parse_entry(value: Value, kind: Option<AddonKind>) -> Result<CatalogEntry, AddonError> {
    let mut entry: CatalogEntry = serde_json::from_value(value)?;
    let found = entry.manifest.kind;
    let allowed = kind.map_or(
        !matches!(
            found,
            AddonKind::ImageTool
                | AddonKind::PagedDocument
                | AddonKind::HexEditor
                | AddonKind::Tables
                | AddonKind::GithubStars
                | AddonKind::Extension
                | AddonKind::Theme
        ),
        |kind| found == kind,
    );
    if !allowed {
        return Err(AddonError::Invalid("invalid release kind in catalog"));
    }
    entry.validate()?;
    if let Some(id) = entry.manifest.id.strip_prefix(LANGUAGE_PREFIX)
        && !ADDONS.iter().any(|spec| spec.id == id)
        && entry.manifest.compatible()
    {
        entry.pack = Some(
            Pack::describe(id, entry.language.as_ref())
                .map_err(|_| AddonError::Invalid("invalid language definition"))?,
        );
    }
    Ok(entry)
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

pub(super) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(BASE_TIMEOUT))
        .build()
        .into()
}

/// Time allowed to download `limit` bytes: the base timeout plus the size at a slow rate.
pub(super) fn download_timeout(limit: usize) -> Duration {
    let bytes = u64::try_from(limit).unwrap_or(u64::MAX);
    BASE_TIMEOUT + Duration::from_secs(bytes.div_ceil(MIN_DOWNLOAD_BYTES_PER_SECOND))
}

pub(super) fn fetch(agent: &ureq::Agent, url: &str, limit: usize) -> Result<Vec<u8>, AddonError> {
    fetch_with_timeout(agent, url, limit, BASE_TIMEOUT)
}

pub(super) fn fetch_with_timeout(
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
