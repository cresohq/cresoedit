//! Finds the program file of a gated command on Windows.
//!
//! Windows itself only adds `.exe` to a name without an extension. Tools installed as batch
//! files (`npm`, `pnpm`, `gradlew`) start by their short name in every shell, so an agent also
//! writes them that way behind the gate.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Extensions of programs that can be started, in the order Windows shells try them.
const EXTENSIONS: [&str; 4] = ["com", "exe", "bat", "cmd"];

/// The file `program` names, looked up in `dirs` when it is a bare name and next to its folder
/// when it is a path. `None` leaves the name to the operating system: it already has a program
/// extension, or no such file exists.
pub(super) fn resolve(program: &OsStr, dirs: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let path = Path::new(program);
    let has_extension = path.extension().is_some_and(|extension| {
        EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    });
    if has_extension || path.file_name().is_none() {
        return None;
    }
    if path.components().count() > 1 {
        return with_extension(path);
    }
    dirs.into_iter()
        .filter(|dir| dir.is_absolute())
        .find_map(|dir| with_extension(&dir.join(path)))
}

/// The first existing file named `path` plus a program extension.
fn with_extension(path: &Path) -> Option<PathBuf> {
    EXTENSIONS.iter().find_map(|extension| {
        let mut name = OsString::from(path);
        name.push(".");
        name.push(extension);
        let file = PathBuf::from(name);
        file.is_file().then_some(file)
    })
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use super::*;

    #[test]
    fn finds_batch_files_by_their_short_name() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let first = dir.path().join("first");
        let second = dir.path().join("second dir");
        fs::create_dir_all(&first)?;
        fs::create_dir_all(&second)?;
        // Node installs a shell script without an extension next to the batch file.
        for name in ["npm", "npm.cmd", "cargo.exe", "cargo.cmd", "python3.11.exe"] {
            fs::write(second.join(name), "")?;
        }
        let dirs = || [PathBuf::from("relative"), first.clone(), second.clone()];
        let find = |name: &str| resolve(OsStr::new(name), dirs());

        assert_eq!(find("npm"), Some(second.join("npm.cmd")));
        assert_eq!(find("cargo"), Some(second.join("cargo.exe")));
        assert_eq!(find("python3.11"), Some(second.join("python3.11.exe")));
        assert_eq!(find("npm.cmd"), None);
        assert_eq!(find("missing"), None);
        assert_eq!(find(""), None);

        // The first folder wins, as in a shell.
        fs::write(first.join("npm.bat"), "")?;
        assert_eq!(find("npm"), Some(first.join("npm.bat")));
        Ok(())
    }

    #[test]
    fn finds_batch_files_by_path() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("gradlew"), "")?;
        fs::write(dir.path().join("gradlew.bat"), "")?;
        fs::write(dir.path().join("check.sh"), "")?;
        let find = |name: &str| resolve(dir.path().join(name).as_os_str(), []);
        assert_eq!(find("gradlew"), Some(dir.path().join("gradlew.bat")));
        assert_eq!(find("check.sh"), None);
        Ok(())
    }
}
