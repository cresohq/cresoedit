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

/// Whether Windows can create an entry with this name: no characters it forbids in names, no
/// trailing dot or space (Windows drops them silently), and no device name such as `nul` or
/// `com1`, which would open the device instead of a file, also with an extension (`nul.txt`).
pub(in crate::tree) fn allowed_name(name: &str) -> bool {
    const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "conin$", "conout$"];
    const NUMBERED: [&str; 2] = ["com", "lpt"];
    if name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
        || name.chars().any(char::is_control)
        || name.ends_with([' ', '.'])
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_lowercase();
    let numbered = NUMBERED.iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|digit| {
            matches!(
                digit,
                "1" | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | "\u{b9}"
                    | "\u{b2}"
                    | "\u{b3}"
            )
        })
    });
    !numbered && !DEVICES.contains(&stem.as_str())
}

/// `parent` relative to `root`, also when one of them is spelled differently (`\\?\C:\…` and
/// `C:\…`, another case, an 8.3 short name): the walk then starts at the resolved root. A
/// parent that only reaches into the project through a link stays outside.
fn relative_to_root(parent: &Path, root: &Path) -> Option<(PathBuf, PathBuf)> {
    if let Ok(relative) = parent.strip_prefix(root) {
        return Some((root.to_owned(), relative.to_owned()));
    }
    let root = root.canonicalize().ok()?;
    let relative = parent
        .canonicalize()
        .ok()?
        .strip_prefix(&root)
        .ok()?
        .to_owned();
    Some((root, relative))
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
    let (root, relative) = relative_to_root(parent, root).ok_or_else(outside)?;
    let mut target = root.clone();
    let mut handles = vec![pin(&root)?];
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Err(outside());
        };
        target.push(name);
        handles.push(pin(&target)?);
    }
    let mut created = Vec::new();
    let result = (|| {
        let mut added = PathBuf::new();
        for part in components {
            target.push(part);
            added.push(part);
            match fs::create_dir(&target) {
                Ok(()) => created.push((handles.len(), target.clone())),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e.into()),
            }
            handles.push(pin(&target)?);
        }
        target.push(file);
        added.push(file);
        match File::create_new(&target) {
            // Report the file as the caller spells its folder, like the entries around it.
            Ok(_) => Ok(parent.join(added)),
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
