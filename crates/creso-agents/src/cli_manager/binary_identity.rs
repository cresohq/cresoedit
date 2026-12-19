//! Tells a provider's own binary apart from same-named binaries of other tools.
//!
//! Two clashes exist: the community `superagent-ai/grok-cli` also installs `grok`, and the
//! Grok Build installer links an `agent` executable into `~/.grok/bin`, the name Cursor uses.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use crate::ProviderId;

/// Detail shown when the only `grok` found belongs to the community CLI.
pub(super) const FOREIGN_GROK_DETAIL: &str =
    "Found a different grok binary (superagent-ai/grok-cli), not xAI Grok Build";

/// Detail shown when the only candidate belongs to the Grok Build install folder.
const GROK_BUILD_LINK_DETAIL: &str = "Found an executable from xAI Grok Build, not this CLI";

/// Markers of the community grok CLI in install paths or version output.
const COMMUNITY_GROK_MARKERS: [&str; 3] = ["grok-cli", "@vibe-kit", "superagent"];

/// Result of searching directories for a provider binary.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct BinarySearch {
    /// First candidate that belongs to the provider.
    pub(super) path: Option<PathBuf>,
    /// Why the first rejected candidate was skipped, if any was.
    pub(super) skipped: Option<&'static str>,
}

/// Searches `dirs` in order for the provider's binary, skipping other tools' same-named files.
pub(super) fn search_dirs(
    provider: ProviderId,
    dirs: impl IntoIterator<Item = impl AsRef<Path>>,
    is_executable: impl Fn(&Path) -> bool,
) -> BinarySearch {
    let mut search = BinarySearch::default();
    for dir in dirs {
        #[cfg(windows)]
        if provider == ProviderId::Codex {
            if let Some(path) = super::windows_codex::in_dir(dir.as_ref(), &is_executable) {
                search.path = Some(path);
                break;
            }
            continue;
        }
        for name in provider.binary_names() {
            let candidate = dir.as_ref().join(executable_name(name).as_ref());
            if !is_executable(&candidate) {
                continue;
            }
            let resolved = candidate
                .canonicalize()
                .unwrap_or_else(|_| candidate.clone());
            if let Some(detail) = foreign_path_detail(provider, &resolved) {
                search.skipped.get_or_insert(detail);
            } else {
                search.path = Some(candidate);
                return search;
            }
        }
    }
    search
}

/// The file name of the executable `name` on this platform.
pub(super) fn executable_name(name: &str) -> Cow<'_, str> {
    executable_name_for(name, cfg!(windows))
}

/// Windows starts only `.exe` files directly: the extensionless file next to an npm shim is a
/// shell script, and `.cmd`/`.ps1` shims need a shell that would interpret their arguments.
fn executable_name_for(name: &str, windows: bool) -> Cow<'_, str> {
    if windows {
        Cow::Owned(format!("{name}.exe"))
    } else {
        Cow::Borrowed(name)
    }
}

/// Returns why the binary at `resolved` (symlinks followed) belongs to a different tool.
pub(super) fn foreign_path_detail(provider: ProviderId, resolved: &Path) -> Option<&'static str> {
    match provider {
        ProviderId::Grok => {
            has_community_grok_marker(&resolved.to_string_lossy().to_ascii_lowercase())
                .then_some(FOREIGN_GROK_DETAIL)
        }
        _ => resolved
            .ancestors()
            .skip(1)
            .any(|dir| {
                dir.file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case(".grok"))
            })
            .then_some(GROK_BUILD_LINK_DETAIL),
    }
}

/// Returns why a `--version` reply comes from a different tool than `provider`.
pub(super) fn foreign_version_detail(
    provider: ProviderId,
    version_output: &str,
) -> Option<&'static str> {
    (provider == ProviderId::Grok
        && has_community_grok_marker(&version_output.to_ascii_lowercase()))
    .then_some(FOREIGN_GROK_DETAIL)
}

fn has_community_grok_marker(lowercase: &str) -> bool {
    COMMUNITY_GROK_MARKERS
        .iter()
        .any(|marker| lowercase.contains(marker))
}

#[cfg(test)]
mod tests;
