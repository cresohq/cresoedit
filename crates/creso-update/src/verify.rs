//! Downloads a package together with its checksum file (and, for the Windows setup program, its
//! signature) and keeps it only when they all agree.

use std::fs;
use std::path::Path;

use crate::UpdateError;
use crate::checksum::digest_for;
use crate::download;
use crate::release::Package;
use crate::signature::{MAX_SIGNATURE_BYTES, release_key, verify_file};

/// Upper bound for a checksum file.
const MAX_CHECKSUM_BYTES: u64 = 4 * 1024;

/// Downloads `package` to `dest`. `dest` only stays when it matches the release's checksum.
pub(crate) fn fetch_verified(package: &Package, dest: &Path) -> Result<(), UpdateError> {
    fetch_verified_with(&download::agent(), package, dest, release_key().as_deref())
}

/// [`fetch_verified`] with a given agent and release key. The checksum file and the signature
/// are read first: without a valid digest (and, for a signed package, a pinned key and a
/// signature) nothing is downloaded.
pub(crate) fn fetch_verified_with(
    agent: &ureq::Agent,
    package: &Package,
    dest: &Path,
    key: Option<&str>,
) -> Result<(), UpdateError> {
    // A signed package without a pinned key never touches the network.
    let key = match (&package.signature_url, key) {
        (Some(_), None) => {
            return Err(UpdateError::Signature(String::from(
                "no release key is pinned",
            )));
        }
        (_, key) => key,
    };
    let checksums = download::fetch_text(agent, &package.checksum_url, MAX_CHECKSUM_BYTES)?;
    let expected = digest_for(&checksums, &package.asset.name)
        .ok_or_else(|| UpdateError::Release(format!("no checksum for {}", package.asset.name)))?;
    let signature = match (&package.signature_url, key) {
        (Some(url), Some(key)) => {
            Some((key, download::fetch_text(agent, url, MAX_SIGNATURE_BYTES)?))
        }
        _ => None,
    };
    let actual = download::download(agent, &package.asset, dest)?;
    if actual != expected {
        let _ = fs::remove_file(dest);
        return Err(UpdateError::ChecksumMismatch);
    }
    if let Some((key, signature)) = signature
        && let Err(err) = verify_file(dest, &signature, key, &package.asset.name)
    {
        let _ = fs::remove_file(dest);
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
