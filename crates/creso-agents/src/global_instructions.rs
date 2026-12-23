//! The user's global `AGENTS.md`: instructions every agent session gets, in every project.
//!
//! The session's own thread reads the file when the session starts, so nothing watches or caches
//! it, and a missing or empty file changes nothing. Oneshot turns (commit messages, inline edits)
//! do not get it: their answer has to follow one fixed format.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use tracing::warn;

use crate::SessionLaunchSpec;

/// Most bytes of the file an agent gets; the rest is cut off.
const MAX_BYTES: usize = 32 * 1024;

const HEADER: &str = "The user's global instructions for all projects (CresoEdit's global \
                      AGENTS.md). Follow them; where they conflict with the project's own \
                      instructions, the project's win.";

/// Puts the instructions in `path` in front of the system instructions of `spec`.
pub(crate) fn add_to(spec: &mut SessionLaunchSpec, path: &Path) {
    if spec.oneshot_text {
        return;
    }
    let text = match read(path) {
        Ok(Some(text)) => text,
        Ok(None) => return,
        Err(error) => {
            warn!(path = %path.display(), %error, "Could not read the global agent instructions");
            return;
        }
    };
    spec.system_instructions = Some(match spec.system_instructions.take() {
        Some(own) if !own.trim().is_empty() => format!("{HEADER}\n\n{text}\n\n{own}"),
        _ => format!("{HEADER}\n\n{text}"),
    });
}

/// The trimmed text of `path`, or `None` when the file is missing or blank.
fn read(path: &Path) -> io::Result<Option<String>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    let limit = u64::try_from(MAX_BYTES).unwrap_or(u64::MAX);
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        warn!(path = %path.display(), MAX_BYTES, "The global agent instructions are too long; the end is cut off");
        bytes.truncate(MAX_BYTES);
        // Not in the middle of a character.
        if let Err(error) = std::str::from_utf8(&bytes)
            && error.error_len().is_none()
        {
            bytes.truncate(error.valid_up_to());
        }
    }
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}').trim();
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

#[cfg(test)]
mod tests;
