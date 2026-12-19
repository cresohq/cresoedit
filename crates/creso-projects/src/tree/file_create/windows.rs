use super::{Component, Path, PathBuf, ProjectError, io};
use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};

fn pin(path: &Path) -> Result<File, ProjectError> {
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const REPARSE_POINT: u32 = 0x400;
    const SHARE_READ: u32 = 1;
    // Keep each ancestor open without write/delete sharing until creation finishes.
    let handle = OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .custom_flags(OPEN_REPARSE_POINT | BACKUP_SEMANTICS)
        .open(path)?;
    let meta = handle.metadata()?;
    if !meta.is_dir() || meta.file_attributes() & REPARSE_POINT != 0 {
        return Err(ProjectError::InvalidDirectory(path.to_owned()));
    }
    Ok(handle)
}

pub(super) fn create_local<'a>(
    parent: &Path,
    root: &Path,
    components: impl Iterator<Item = &'a str>,
    file: &str,
) -> Result<PathBuf, ProjectError> {
    let outside = || ProjectError::OutsideProjectRoot(parent.to_owned());
    if creso_ssh::is_remote(parent) || !root.is_absolute() {
        return Err(outside());
    }
    let relative = parent.strip_prefix(root).map_err(|_| outside())?;
    let mut target = root.to_owned();
    let mut handles = vec![pin(root)?];
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Err(outside());
        };
        target.push(name);
        handles.push(pin(&target)?);
    }
    let mut created = Vec::new();
    let result = (|| {
        for part in components {
            target.push(part);
            match fs::create_dir(&target) {
                Ok(()) => created.push((handles.len(), target.clone())),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e.into()),
            }
            handles.push(pin(&target)?);
        }
        target.push(file);
        match File::create_new(&target) {
            Ok(_) => Ok(target),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                Err(ProjectError::AlreadyExists(target))
            }
            Err(e) => Err(e.into()),
        }
    })();
    if result.is_err() {
        for (depth, dir) in created.into_iter().rev() {
            // Release the child but keep all its ancestors pinned during rollback.
            handles.truncate(depth);
            let _ = fs::remove_dir(dir);
        }
    }
    result
}
