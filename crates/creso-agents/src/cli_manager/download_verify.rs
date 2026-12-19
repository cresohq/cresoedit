//! Checks downloaded agent tool files against a known hash before they are unpacked or run.
//!
//! Two formats are supported: a hex SHA-256 kept in the code (pinned release archives) and the
//! npm registry's `dist.integrity` Subresource Integrity string, of which only `sha512` entries
//! are trusted. A missing or unusable hash is an error, never a pass.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use base64::Engine as _;
use sha2::{Digest, Sha256, Sha512};

/// Why a downloaded file was rejected.
#[derive(Debug, thiserror::Error)]
pub(super) enum VerifyError {
    /// No hash was available to check the file against.
    #[error("no {0} hash is available to verify the download")]
    MissingHash(&'static str),
    /// The expected hash could not be parsed.
    #[error("the expected {0} hash is malformed")]
    MalformedHash(&'static str),
    /// The file's hash differs from the expected one.
    #[error("{algorithm} mismatch: expected {expected}, got {actual}")]
    Mismatch {
        /// Hash algorithm that was checked.
        algorithm: &'static str,
        /// Expected hash as published.
        expected: String,
        /// Hash of the downloaded bytes.
        actual: String,
    },
    /// The file could not be read.
    #[error("could not read the download: {0}")]
    Io(#[from] io::Error),
}

/// Streams `reader` through `D` and returns the digest bytes.
fn digest_reader<D: Digest>(mut reader: impl Read) -> io::Result<Vec<u8>> {
    let mut hasher = D::new();
    let mut buf = vec![0_u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buf)?;
        let Some(chunk) = buf.get(..read).filter(|chunk| !chunk.is_empty()) else {
            break;
        };
        hasher.update(chunk);
    }
    Ok(hasher.finalize().to_vec())
}

/// Checks that the SHA-256 of `reader` equals `expected_hex` (case-insensitive hex).
pub(super) fn verify_sha256(
    reader: impl Read,
    expected_hex: Option<&str>,
) -> Result<(), VerifyError> {
    const ALGORITHM: &str = "SHA-256";
    let expected_hex = expected_hex
        .map(str::trim)
        .filter(|hex| !hex.is_empty())
        .ok_or(VerifyError::MissingHash(ALGORITHM))?;
    let expected = hex::decode(expected_hex).map_err(|_| VerifyError::MalformedHash(ALGORITHM))?;
    if expected.len() != Sha256::output_size() {
        return Err(VerifyError::MalformedHash(ALGORITHM));
    }
    let actual = digest_reader::<Sha256>(reader)?;
    if actual == expected {
        Ok(())
    } else {
        Err(VerifyError::Mismatch {
            algorithm: ALGORITHM,
            expected: expected_hex.to_ascii_lowercase(),
            actual: hex::encode(actual),
        })
    }
}

/// Decodes every `sha512-<base64>` entry of an SRI string (entries are space-separated and may
/// carry `?options`). Entries of other algorithms are ignored.
fn sri_sha512_entries(integrity: &str) -> Result<Vec<Vec<u8>>, VerifyError> {
    const ALGORITHM: &str = "sha512";
    let mut digests = Vec::new();
    for entry in integrity.split_whitespace() {
        let Some(encoded) = entry.strip_prefix("sha512-") else {
            continue;
        };
        let encoded = encoded.split('?').next().unwrap_or(encoded);
        let digest = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|_| VerifyError::MalformedHash(ALGORITHM))?;
        if digest.len() != Sha512::output_size() {
            return Err(VerifyError::MalformedHash(ALGORITHM));
        }
        digests.push(digest);
    }
    if digests.is_empty() {
        return Err(VerifyError::MissingHash(ALGORITHM));
    }
    Ok(digests)
}

/// Checks `reader` against the `sha512` entries of an npm `dist.integrity` SRI string.
///
/// Passes when the file matches any of them; fails when there is no `sha512` entry at all.
pub(super) fn verify_sri_sha512(
    reader: impl Read,
    integrity: Option<&str>,
) -> Result<(), VerifyError> {
    let integrity = integrity
        .map(str::trim)
        .filter(|sri| !sri.is_empty())
        .ok_or(VerifyError::MissingHash("sha512"))?;
    let expected = sri_sha512_entries(integrity)?;
    let actual = digest_reader::<Sha512>(reader)?;
    if expected.contains(&actual) {
        Ok(())
    } else {
        Err(VerifyError::Mismatch {
            algorithm: "sha512",
            expected: integrity.to_owned(),
            actual: format!(
                "sha512-{}",
                base64::engine::general_purpose::STANDARD.encode(actual)
            ),
        })
    }
}

/// Runs `check` over the file at `path` and deletes the file when it is rejected.
///
/// Must run off the UI thread (it reads the whole file).
pub(super) fn verify_file_or_delete(
    path: &Path,
    check: impl FnOnce(File) -> Result<(), VerifyError>,
) -> Result<(), String> {
    let outcome = File::open(path).map_err(VerifyError::from).and_then(check);
    outcome.map_err(|err| {
        let _ = fs::remove_file(path);
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        format!("Verification of {name} failed, the download was deleted: {err}")
    })
}

#[cfg(test)]
mod tests;
