//! Signatures of the Windows setup program: minisign (Ed25519 over a `BLAKE2b` hash of the file)
//! with a pinned public key. The signed trusted comment names the file, so a validly signed
//! older or other setup program cannot stand in for the one the release names.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use minisign_verify::{PublicKey, Signature};

use crate::UpdateError;

/// The public key that signs Windows releases, as the base64 line of a minisign `.pub` file.
///
/// The secret half stays on the maintainer's Mac (`scripts/windows-release-key.sh`). Installed
/// copies trust only this key, so replacing it cuts them off from updates. With `None` Windows
/// looks for no updates and installs none.
pub const WINDOWS_RELEASE_KEY: Option<&str> =
    Some("RWTFgG9+FQko0jrBdmaVwZd57ZRRSrpPp4T0hLJGSpoY6jg0WUGCG+Jf");

/// Suffix of the signature file next to a release asset.
pub const SIGNATURE_SUFFIX: &str = ".minisig";

/// Upper bound for a signature file.
pub(crate) const MAX_SIGNATURE_BYTES: u64 = 4 * 1024;

/// Whether Windows installs look for and install updates: only with a pinned release key (or,
/// in a debug build's rehearsal, a throwaway one).
#[must_use]
pub fn windows_updates_enabled() -> bool {
    release_key().is_some()
}

/// The key Windows updates must be signed with: [`WINDOWS_RELEASE_KEY`], or the throwaway key of
/// an offline rehearsal in a debug build ([`crate::rehearsal`]).
pub(crate) fn release_key() -> Option<String> {
    crate::rehearsal::current()
        .key
        .or_else(|| WINDOWS_RELEASE_KEY.map(str::to_owned))
}

/// The trusted comment a release signs together with `asset_name`.
#[must_use]
pub fn trusted_comment(asset_name: &str) -> String {
    format!("cresoedit-update file:{asset_name}")
}

/// Checks that `signature` (the text of a `.minisig` file) signs the file at `path` with `key`
/// (the base64 line of a minisign public key) and names `asset_name` in its trusted comment.
///
/// # Errors
///
/// [`UpdateError::Signature`] when the key or signature cannot be read, the signature was made
/// with another key, does not match the file, or names another file; [`UpdateError::Io`] when
/// the file cannot be read.
pub fn verify_file(
    path: &Path,
    signature: &str,
    key: &str,
    asset_name: &str,
) -> Result<(), UpdateError> {
    let key = PublicKey::from_base64(key.trim())
        .map_err(|err| UpdateError::Signature(format!("the release key is not valid: {err}")))?;
    let signature = Signature::decode(signature)
        .map_err(|err| UpdateError::Signature(format!("the signature is not valid: {err}")))?;
    let mut verifier = key
        .verify_stream(&signature)
        .map_err(|err| UpdateError::Signature(err.to_string()))?;
    let mut file = File::open(path)?;
    let mut buffer = vec![0; 256 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        let Some(chunk) = buffer.get(..read).filter(|chunk| !chunk.is_empty()) else {
            break;
        };
        verifier.update(chunk);
    }
    verifier
        .finalize()
        .map_err(|err| UpdateError::Signature(err.to_string()))?;
    // Checked after the signature: only then is the comment known to come from the key.
    if signature.trusted_comment() != trusted_comment(asset_name) {
        return Err(UpdateError::Signature(format!(
            "the signature is for another file ({})",
            signature.trusted_comment()
        )));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
