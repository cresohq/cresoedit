//! HTTPS requests for the release description and the packages.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use crate::UpdateError;
use crate::checksum::{Hasher, Sha256Digest};
use crate::release::Asset;

/// Timeout for small requests.
const BASE_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest a package download may wait for the server without receiving anything. A slow
/// download that keeps receiving data is never aborted; only a stalled one is.
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
/// No package is anywhere near this size; a larger one is a mistake in the release.
const MAX_PACKAGE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;

pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        // An offline rehearsal in a debug build talks to a loopback server over plain HTTP.
        .https_only(crate::rehearsal::current().feed.is_none())
        .timeout_global(Some(BASE_TIMEOUT))
        .build()
        .into()
}

/// Fetches a small text, at most `limit` bytes.
pub(crate) fn fetch_text(
    agent: &ureq::Agent,
    url: &str,
    limit: u64,
) -> Result<String, UpdateError> {
    let mut response = agent
        .get(url)
        .header("User-Agent", "CresoEdit")
        .header("Accept", "application/vnd.github+json, text/plain, */*")
        .call()
        .map_err(Box::new)?;
    let mut text = String::new();
    response
        .body_mut()
        .as_reader()
        .take(limit)
        .read_to_string(&mut text)?;
    Ok(text)
}

/// Downloads `asset` to `dest` and returns its SHA-256. `dest` is removed when anything fails,
/// including a size other than the release states.
pub(crate) fn download(
    agent: &ureq::Agent,
    asset: &Asset,
    dest: &Path,
) -> Result<Sha256Digest, UpdateError> {
    download_with_stall_timeout(agent, asset, dest, STALL_TIMEOUT)
}

fn download_with_stall_timeout(
    agent: &ureq::Agent,
    asset: &Asset,
    dest: &Path,
    stall: Duration,
) -> Result<Sha256Digest, UpdateError> {
    if asset.size == 0 || asset.size > MAX_PACKAGE_BYTES {
        return Err(UpdateError::SizeMismatch);
    }
    let result = download_to(agent, asset, dest, stall);
    if result.is_err() {
        let _ = fs::remove_file(dest);
    }
    result
}

/// Downloads with stall timeouts instead of a total deadline: every phase up to the response
/// headers and every read of the body may take at most `stall`, however long the whole
/// download takes.
fn download_to(
    agent: &ureq::Agent,
    asset: &Asset,
    dest: &Path,
    stall: Duration,
) -> Result<Sha256Digest, UpdateError> {
    let mut response = agent
        .get(&asset.url)
        .config()
        .timeout_global(None)
        .timeout_resolve(Some(stall))
        .timeout_connect(Some(stall))
        .timeout_send_request(Some(stall))
        .timeout_recv_response(Some(stall))
        .timeout_per_read(Some(stall))
        .build()
        .header("User-Agent", "CresoEdit")
        .call()
        .map_err(Box::new)?;
    let mut file = File::create(dest)?;
    let digest = copy_hashed(response.body_mut().as_reader(), &mut file, asset.size)?;
    file.sync_all()?;
    Ok(digest)
}

/// Copies exactly `expected` bytes from `reader` to `writer` and returns their SHA-256.
pub(crate) fn copy_hashed(
    mut reader: impl Read,
    mut writer: impl Write,
    expected: u64,
) -> Result<Sha256Digest, UpdateError> {
    let mut hasher = Hasher::default();
    let mut buffer = vec![0_u8; CHUNK].into_boxed_slice();
    let mut written = 0_u64;
    loop {
        let read = reader.read(&mut buffer)?;
        let Some(chunk) = buffer.get(..read).filter(|chunk| !chunk.is_empty()) else {
            break;
        };
        written = written.saturating_add(read as u64);
        if written > expected {
            return Err(UpdateError::SizeMismatch);
        }
        hasher.update(chunk);
        writer.write_all(chunk)?;
    }
    if written != expected {
        return Err(UpdateError::SizeMismatch);
    }
    Ok(hasher.finish())
}

#[cfg(test)]
mod tests;
