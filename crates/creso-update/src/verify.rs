//! Downloads a package together with its checksum file and keeps it only when both agree.

use std::fs;
use std::path::Path;

use crate::UpdateError;
use crate::checksum::digest_for;
use crate::download;
use crate::release::Package;

/// Upper bound for a checksum file.
const MAX_CHECKSUM_BYTES: u64 = 4 * 1024;

/// Downloads `package` to `dest`. `dest` only stays when it matches the release's checksum.
pub(crate) fn fetch_verified(package: &Package, dest: &Path) -> Result<(), UpdateError> {
    fetch_verified_with(&download::agent(), package, dest)
}

/// [`fetch_verified`] with a given agent. The checksum file is read first: without a valid
/// digest for the package nothing is downloaded.
fn fetch_verified_with(
    agent: &ureq::Agent,
    package: &Package,
    dest: &Path,
) -> Result<(), UpdateError> {
    let checksums = download::fetch_text(agent, &package.checksum_url, MAX_CHECKSUM_BYTES)?;
    let expected = digest_for(&checksums, &package.asset.name)
        .ok_or_else(|| UpdateError::Release(format!("no checksum for {}", package.asset.name)))?;
    let actual = download::download(agent, &package.asset, dest)?;
    if actual != expected {
        let _ = fs::remove_file(dest);
        return Err(UpdateError::ChecksumMismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
