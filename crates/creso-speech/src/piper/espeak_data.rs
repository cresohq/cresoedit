//! Where espeak-ng's data comes from: only the folder next to the executable.
//!
//! The macOS bundle (`Contents/MacOS/espeak-ng-data`, a link into `Resources`), the
//! Linux packages (`lib/cresoedit/espeak-ng-data`), and a `cargo` build
//! (`target/<profile>/espeak-ng-data`) all put it there. The working directory is
//! never searched: a project folder with an `espeak-ng-data` directory would
//! otherwise feed untrusted phoneme tables to espeak-ng's C parser.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::download::SpeechError;

/// Name of espeak-ng's data folder.
const DATA_DIR_NAME: &str = "espeak-ng-data";

/// Initializes espeak-ng once with the bundled data (see the module docs).
///
/// Without a bundled folder, espeak-ng falls back to its own defaults
/// (`$ESPEAK_DATA_PATH`, `~/espeak-ng-data`, then the location it was built for),
/// none of which is the working directory.
pub(crate) fn ensure_espeak_initialized() -> Result<(), SpeechError> {
    static DATA_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    let data_dir = DATA_DIR.get_or_init(|| {
        let dir = std::env::current_exe()
            .ok()
            .and_then(|exe| bundled_data_parent(&exe));
        if dir.is_none() {
            tracing::warn!("no espeak-ng-data next to the executable; using espeak-ng's default");
        }
        dir
    });
    espeak_rs::init_with_data_dir(data_dir.as_deref())
        .map_err(|err| SpeechError::Synthesize(err.to_string()))
}

/// The folder that holds `espeak-ng-data` for the executable at `exe`: its own
/// directory, or that of the file it links to (a hand-made symlink to the binary
/// in the macOS bundle), when the data is there.
fn bundled_data_parent(exe: &Path) -> Option<PathBuf> {
    let has_data = |dir: &Path| dir.join(DATA_DIR_NAME).is_dir();
    if let Some(dir) = exe.parent().filter(|dir| has_data(dir)) {
        return Some(dir.to_path_buf());
    }
    let real = std::fs::canonicalize(exe).ok()?;
    real.parent()
        .filter(|dir| has_data(dir))
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use super::{DATA_DIR_NAME, bundled_data_parent};

    #[test]
    fn data_next_to_the_executable_is_used() -> Result<(), Box<dyn Error>> {
        let bin = tempfile::tempdir()?;
        fs::create_dir(bin.path().join(DATA_DIR_NAME))?;
        let exe = bin.path().join("cresoedit");
        assert_eq!(bundled_data_parent(&exe), Some(bin.path().to_path_buf()));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_executable_finds_the_data_next_to_its_target() -> Result<(), Box<dyn Error>> {
        let bundle = tempfile::tempdir()?;
        fs::create_dir(bundle.path().join(DATA_DIR_NAME))?;
        let exe = bundle.path().join("cresoedit");
        fs::write(&exe, b"")?;
        let bin = tempfile::tempdir()?;
        let link = bin.path().join("cresoedit");
        std::os::unix::fs::symlink(&exe, &link)?;
        let found = bundled_data_parent(&link);
        assert_eq!(found, Some(fs::canonicalize(bundle.path())?));
        Ok(())
    }

    #[test]
    fn nothing_is_found_without_data_next_to_the_executable() -> Result<(), Box<dyn Error>> {
        let bin = tempfile::tempdir()?;
        // A data folder elsewhere (the working directory of a cloned repository) is ignored.
        let project = tempfile::tempdir()?;
        fs::create_dir(project.path().join(DATA_DIR_NAME))?;
        assert_eq!(bundled_data_parent(&bin.path().join("cresoedit")), None);
        // A file with the folder's name is not data either.
        fs::write(bin.path().join(DATA_DIR_NAME), b"")?;
        assert_eq!(bundled_data_parent(&bin.path().join("cresoedit")), None);
        Ok(())
    }
}
