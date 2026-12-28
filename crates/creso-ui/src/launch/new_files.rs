//! Files a launch asks for that do not exist yet (`cresoedit notes.txt`).
//!
//! They open as empty tabs and are written by the first save. The windows that open them restore
//! their tabs like any other: these paths pass the checks that drop missing files from a restore,
//! until their tab is open.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use creso_core::{CoreError, Document, DocumentId};
use creso_kit::{App, Global};

/// The new files of launches whose tabs are not open yet.
#[derive(Default)]
struct NewFiles(HashSet<PathBuf>);

impl Global for NewFiles {}

/// Lets `paths` open as new files.
pub(super) fn remember(paths: &[PathBuf], cx: &mut App) {
    if paths.is_empty() {
        return;
    }
    cx.default_global::<NewFiles>()
        .0
        .extend(paths.iter().cloned());
}

/// The paths among `paths` that may open as new files. Empty, without a lookup per path, unless a
/// launch asked for a new file.
pub(crate) fn among<'a>(
    paths: impl IntoIterator<Item = &'a PathBuf>,
    cx: &App,
) -> HashSet<PathBuf> {
    match cx.try_global::<NewFiles>() {
        Some(NewFiles(new)) if !new.is_empty() => paths
            .into_iter()
            .filter(|path| new.contains(*path))
            .cloned()
            .collect(),
        _ => HashSet::new(),
    }
}

/// Forgets new files whose tab is open now.
pub(crate) fn forget(opened: &HashSet<PathBuf>, cx: &mut App) {
    if opened.is_empty() || !cx.has_global::<NewFiles>() {
        return;
    }
    cx.default_global::<NewFiles>()
        .0
        .retain(|path| !opened.contains(path));
}

/// Whether `path` can open as a tab: a file, one of the `new` files, or a file on an SSH host
/// (checked when it opens, once the host is connected).
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(crate) fn is_openable(path: &Path, new: &HashSet<PathBuf>) -> bool {
    new.contains(path) || creso_ssh::is_remote(path) || path.is_file()
}

/// Loads the tab for `path`: the file, or an empty document when it is one of the `new` files
/// and still does not exist.
pub(crate) fn load(path: PathBuf, new: &HashSet<PathBuf>) -> Result<Document, CoreError> {
    match Document::from_file(DocumentId::new(0), path.clone()) {
        Err(CoreError::Io(err)) if err.kind() == ErrorKind::NotFound && new.contains(&path) => {
            Ok(Document::new_at_path(DocumentId::new(0), path))
        }
        loaded => loaded,
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::disallowed_methods,
        reason = "tests set up throwaway folders synchronously"
    )]

    use std::collections::HashSet;
    use std::fs;

    use super::{is_openable, load};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn only_new_files_open_without_a_file() -> TestResult {
        let temp = tempfile::tempdir()?;
        let existing = temp.path().join("a.txt");
        fs::write(&existing, "text")?;
        let missing = temp.path().join("b.md");
        let new = HashSet::from([missing.clone()]);

        assert!(is_openable(&existing, &HashSet::new()));
        assert!(!is_openable(&missing, &HashSet::new()));
        assert!(is_openable(&missing, &new));
        assert!(!is_openable(temp.path(), &new));
        // Remote tabs are checked by the host once it is connected.
        let remote = creso_ssh::encode("devbox", "/srv/app/main.rs");
        assert!(is_openable(&remote, &HashSet::new()));

        assert_eq!(load(existing, &new)?.text(), "text");
        let created = load(missing.clone(), &new)?;
        assert_eq!(created.path(), Some(missing.as_path()));
        assert_eq!(created.text(), "");
        assert!(!missing.exists());
        assert!(load(temp.path().join("c.txt"), &new).is_err());
        Ok(())
    }

    #[test]
    fn a_new_file_that_appeared_meanwhile_opens_with_its_text() -> TestResult {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("late.txt");
        let new = HashSet::from([path.clone()]);
        fs::write(&path, "written by someone else")?;
        assert_eq!(load(path, &new)?.text(), "written by someone else");
        Ok(())
    }
}
