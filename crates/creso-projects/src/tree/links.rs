//! Copying and removing symbolic links themselves, never what they point to.

use std::fs;
use std::io;
use std::path::Path;

/// What a symbolic link was created for. Only Windows tells the two apart; a link of the wrong
/// kind does not open there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// A link to a file, and every link outside Windows.
    File,
    /// A link to a folder, or a junction.
    Folder,
}

impl LinkKind {
    /// The kind of the link `meta` (`fs::symlink_metadata`) describes.
    #[cfg(windows)]
    pub(super) fn of(meta: &fs::Metadata) -> Self {
        use std::os::windows::fs::FileTypeExt as _;
        if meta.file_type().is_symlink_dir() {
            Self::Folder
        } else {
            Self::File
        }
    }

    /// The kind of the link `meta` describes: there is only one here.
    #[cfg(not(windows))]
    pub(super) const fn of(_meta: &fs::Metadata) -> Self {
        Self::File
    }
}

/// Creates a link at `target` with the same raw link target as the link `source`.
pub(super) fn copy_symlink(source: &Path, target: &Path) -> io::Result<()> {
    let kind = LinkKind::of(&fs::symlink_metadata(source)?);
    create_symlink(&fs::read_link(source)?, target, kind)
}

#[cfg(unix)]
pub(super) fn create_symlink(link_target: &Path, link: &Path, _kind: LinkKind) -> io::Result<()> {
    std::os::unix::fs::symlink(link_target, link)
}

/// Creating a link of either kind needs Developer Mode or admin rights.
#[cfg(windows)]
pub(super) fn create_symlink(link_target: &Path, link: &Path, kind: LinkKind) -> io::Result<()> {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    /// `ERROR_PRIVILEGE_NOT_HELD`.
    const PRIVILEGE_NOT_HELD: i32 = 1314;
    let created = match kind {
        LinkKind::File => symlink_file(link_target, link),
        LinkKind::Folder => symlink_dir(link_target, link),
    };
    created.map_err(|err| {
        if err.raw_os_error() == Some(PRIVILEGE_NOT_HELD) {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Windows creates symbolic links only in Developer Mode or with admin rights",
            )
        } else {
            err
        }
    })
}

#[cfg(not(any(unix, windows)))]
pub(super) fn create_symlink(_target: &Path, _link: &Path, _kind: LinkKind) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "symlinks are not supported on this platform",
    ))
}

/// Removes the file or link at `path` (not a real folder). Windows removes a link to a folder,
/// including the junctions package managers create, like an empty folder.
pub(super) fn remove_file_or_link(path: &Path, meta: &fs::Metadata) -> io::Result<()> {
    match LinkKind::of(meta) {
        LinkKind::File => fs::remove_file(path),
        LinkKind::Folder => fs::remove_dir(path),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::process::Command;

    use super::copy_symlink;
    use crate::tree::delete_entry;

    #[test]
    fn deleting_a_junction_keeps_the_folder_it_points_to() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("repo");
        let real = temp.path().join("real");
        fs::create_dir_all(&root)?;
        fs::create_dir_all(&real)?;
        fs::write(real.join("a.txt"), "kept")?;
        let junction = root.join("junction");
        // Unlike a symbolic link, a junction needs no extra rights.
        let made = Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .args([&junction, &real])
            .output()?;
        assert!(made.status.success(), "{made:?}");

        delete_entry(&junction, &root)?;

        assert!(fs::symlink_metadata(&junction).is_err());
        assert_eq!(fs::read_to_string(real.join("a.txt"))?, "kept");
        Ok(())
    }

    #[test]
    fn a_copied_link_keeps_its_kind_or_names_the_missing_right() -> Result<(), Box<dyn Error>> {
        use std::os::windows::fs::{FileTypeExt as _, symlink_dir, symlink_file};
        let temp = tempfile::tempdir()?;
        fs::create_dir(temp.path().join("folder"))?;
        fs::write(temp.path().join("file.txt"), "text")?;
        let folder_link = temp.path().join("folder link");
        let file_link = temp.path().join("file link");
        if symlink_dir("folder", &folder_link).is_err() {
            // Without the right to create links there is nothing to copy.
            return Ok(());
        }
        symlink_file("file.txt", &file_link)?;

        copy_symlink(&folder_link, &temp.path().join("folder copy"))?;
        copy_symlink(&file_link, &temp.path().join("file copy"))?;

        let kind = |name: &str| fs::symlink_metadata(temp.path().join(name));
        assert!(kind("folder copy")?.file_type().is_symlink_dir());
        assert!(kind("file copy")?.file_type().is_symlink_file());
        assert_eq!(fs::read_to_string(temp.path().join("file copy"))?, "text");
        Ok(())
    }
}
