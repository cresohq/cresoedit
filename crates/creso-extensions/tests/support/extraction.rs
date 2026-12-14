//! Keeps the integration tests out of the user's cache: native extension executables of the test
//! process go to a directory under Cargo's per-target temp directory, one per test binary.

use std::path::{Path, PathBuf};

/// Where this test binary extracts native extension executables.
pub(crate) fn directory() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("extension-bin")
        .join(env!("CARGO_CRATE_NAME"))
}

/// Points executable extraction at [`directory`]. Call before the first extension starts.
pub(crate) fn isolate() -> Result<(), String> {
    let directory = directory();
    if creso_extensions::extract_executables_into(&directory) {
        Ok(())
    } else {
        Err(format!(
            "extension executables are not extracted into {}",
            directory.display()
        ))
    }
}
