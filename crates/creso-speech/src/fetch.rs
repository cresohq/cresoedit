//! Streams one model file over HTTPS into place, verified, without leaving partial files behind.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

use sha2::{Digest as _, Sha256};

use crate::download::SpeechError;

/// Longest a download may wait for the server without receiving anything. A slow download
/// that keeps receiving data is never aborted, however long it takes; only a stalled one is.
const STALL_TIMEOUT: Duration = Duration::from_secs(30);
const CHUNK: usize = 64 * 1024;

/// What a downloaded or installed file must look like.
#[derive(Debug)]
pub(crate) struct Expected<'a> {
    /// Exact size in bytes.
    pub bytes: u64,
    /// Lowercase hex SHA-256.
    pub sha256: &'a str,
    /// Check of the first four bytes, for formats with a file magic.
    pub magic: Option<fn([u8; 4]) -> bool>,
}

/// HTTPS-only agent for model downloads. Timeouts are set per request (see [`fetch_verified`]).
pub(crate) fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .build()
        .into()
}

/// Downloads `url` to `dest`, verifying size, magic, and SHA-256 before moving it into place.
///
/// The bytes go to a temporary file with a unique name next to `dest`, so two downloads of
/// the same file never write into one file, and every failure removes it.
pub(crate) fn fetch_verified(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    expected: &Expected<'_>,
) -> Result<(), SpeechError> {
    fetch_with_stall_timeout(agent, url, dest, expected, STALL_TIMEOUT)
}

/// [`fetch_verified`] with stall timeouts instead of a total deadline: every phase up to the
/// response headers and every read of the body may take at most `stall`.
fn fetch_with_stall_timeout(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    expected: &Expected<'_>,
    stall: Duration,
) -> Result<(), SpeechError> {
    let dir = dest
        .parent()
        .ok_or(SpeechError::Invalid("download target has no directory"))?;
    let mut response = agent
        .get(url)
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

    // Dropping `tmp` on any early return deletes the file.
    let mut tmp = tempfile::Builder::new()
        .prefix(".download-")
        .suffix(".partial")
        .tempfile_in(dir)?;
    copy_verified(response.body_mut().as_reader(), tmp.as_file_mut(), expected)?;
    tmp.as_file().sync_all()?;
    tmp.persist(dest).map_err(|err| err.error)?;
    Ok(())
}

/// Whether `path` exists and matches `expected` (size, magic, and SHA-256).
///
/// # Errors
/// Returns [`SpeechError::Io`] when an existing file cannot be read.
pub(crate) fn file_matches(path: &Path, expected: &Expected<'_>) -> Result<bool, SpeechError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.into()),
    };
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() != expected.bytes {
        return Ok(false);
    }
    match copy_verified(file, io::sink(), expected) {
        Ok(()) => Ok(true),
        Err(SpeechError::Invalid(_)) => Ok(false),
        Err(err) => Err(err),
    }
}

/// Copies `reader` to `writer`, failing as soon as the data cannot match `expected`.
fn copy_verified(
    mut reader: impl Read,
    mut writer: impl Write,
    expected: &Expected<'_>,
) -> Result<(), SpeechError> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; CHUNK].into_boxed_slice();
    let mut written = 0_u64;
    let mut head = Vec::with_capacity(4);
    loop {
        let read = reader.read(&mut buf)?;
        let Some(chunk) = buf.get(..read).filter(|chunk| !chunk.is_empty()) else {
            break;
        };
        written = written.saturating_add(read as u64);
        if written > expected.bytes {
            return Err(SpeechError::Invalid("download larger than expected"));
        }
        if let Some(magic_ok) = expected.magic
            && head.len() < 4
        {
            head.extend(chunk.iter().take(4 - head.len()));
            if let Ok(magic) = <[u8; 4]>::try_from(head.as_slice())
                && !magic_ok(magic)
            {
                return Err(SpeechError::Invalid(
                    "file is not the expected model format",
                ));
            }
        }
        hasher.update(chunk);
        writer.write_all(chunk)?;
    }
    if written != expected.bytes {
        return Err(SpeechError::Invalid("download size mismatch"));
    }
    if expected.magic.is_some() && head.len() < 4 {
        return Err(SpeechError::Invalid(
            "file is not the expected model format",
        ));
    }
    if format!("{:x}", hasher.finalize()) != expected.sha256 {
        return Err(SpeechError::Invalid("SHA-256 checksum mismatch"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
