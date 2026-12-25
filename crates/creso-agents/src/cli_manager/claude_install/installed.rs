//! Records which `claude-agent-acp` release is installed.
//!
//! The adapter's own `--version` is not reliable: the 0.120.0 archives report 0.119.2, so an
//! update that worked looked like it had not and was offered again. The installer therefore
//! writes the release it installed next to the adapter.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// File name of the record inside the install folder.
const RECORD_FILE: &str = "cresoedit-release.json";

#[derive(Debug, Serialize, Deserialize)]
struct InstalledRelease {
    /// Release version without the leading `v`.
    version: String,
    /// Size of the adapter executable, to notice when something else replaced it.
    adapter_bytes: u64,
}

/// Records `version` for the adapter executable `adapter`, in the same folder.
pub(super) fn record(adapter: &Path, version: &str) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        let release = InstalledRelease {
            version: version.to_owned(),
            adapter_bytes: fs::metadata(adapter)?.len(),
        };
        fs::write(
            adapter.with_file_name(RECORD_FILE),
            serde_json::to_vec(&release)?,
        )
    };
    write().map_err(|err| format!("Failed to record the installed release: {err}"))
}

/// The release CresoEdit installed as `binary` (the adapter or a link to it), or `None` when it
/// was installed another way or replaced since.
pub(in crate::cli_manager) fn recorded_version(binary: &Path) -> Option<String> {
    let adapter = fs::canonicalize(binary).ok()?;
    let body = fs::read(adapter.with_file_name(RECORD_FILE)).ok()?;
    let release: InstalledRelease = serde_json::from_slice(&body).ok()?;
    let unchanged = fs::metadata(&adapter).ok()?.len() == release.adapter_bytes;
    (unchanged && !release.version.is_empty()).then_some(release.version)
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use super::{RECORD_FILE, record, recorded_version};

    #[test]
    fn reads_back_the_recorded_release_until_the_adapter_changes() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let adapter = dir.path().join("claude-agent-acp");
        fs::write(&adapter, "adapter")?;
        assert_eq!(recorded_version(&adapter), None);

        record(&adapter, "0.120.0")?;
        assert_eq!(recorded_version(&adapter).as_deref(), Some("0.120.0"));

        fs::write(&adapter, "another adapter")?;
        assert_eq!(recorded_version(&adapter), None);
        Ok(())
    }

    #[test]
    fn ignores_a_damaged_record() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let adapter = dir.path().join("claude-agent-acp");
        fs::write(&adapter, "adapter")?;
        fs::write(dir.path().join(RECORD_FILE), "{")?;
        assert_eq!(recorded_version(&adapter), None);
        Ok(())
    }
}
