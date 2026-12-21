use std::io;
use std::path::{Component, Path, PathBuf};

#[cfg(unix)]
use rustix::fd::OwnedFd;
#[cfg(unix)]
use rustix::fs::{AtFlags, Mode, OFlags, mkdirat, open, openat, unlinkat};
#[cfg(unix)]
use rustix::io::Errno;

use crate::ProjectError;

/// Creates an empty file relative to `parent_dir`, creating missing parent folders.
///
/// Traversal from the canonical `project_root` does not follow directory symlinks,
/// matching the Explorer's directory listings.
///
/// # Errors
///
/// Returns [`ProjectError`] for an invalid path, a conflicting entry, or a filesystem error.
pub fn create_file(
    parent_dir: &Path,
    name: &str,
    project_root: &Path,
) -> Result<PathBuf, ProjectError> {
    if creso_ssh::is_remote(project_root) {
        return super::remote_ops::create_file(parent_dir, name, project_root);
    }
    let mut components = name.trim().split('/');
    let file_name = components.next_back().unwrap_or_default();
    if !valid_component(file_name) || !components.clone().all(valid_component) {
        return Err(ProjectError::InvalidEntryName(name.to_owned()));
    }

    create_local(parent_dir, project_root, components, file_name)
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(in crate::tree) use windows::allowed_name as allowed_windows_name;
#[cfg(windows)]
use windows::create_local;

#[cfg(unix)]
fn create_local<'a>(
    parent_dir: &Path,
    project_root: &Path,
    components: impl Iterator<Item = &'a str>,
    file_name: &str,
) -> Result<PathBuf, ProjectError> {
    let mut parent = open_parent(parent_dir, project_root)?;
    let mut target = parent_dir.to_path_buf();
    let mut created = Vec::new();
    let result = (|| {
        for component in components {
            target.push(component);
            let child = match openat(&parent, component, directory_flags(), Mode::empty()) {
                Err(Errno::NOENT) => {
                    let new = match mkdirat(&parent, component, Mode::from_raw_mode(0o777)) {
                        Ok(()) => true,
                        Err(Errno::EXIST) => false,
                        Err(err) => return Err(io::Error::from(err).into()),
                    };
                    let child = openat(&parent, component, directory_flags(), Mode::empty());
                    if new {
                        created.push((parent, component));
                    }
                    child
                }
                result => result,
            };
            parent = directory_result(child, &target)?;
        }

        target.push(file_name);
        let flags = OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC;
        match openat(&parent, file_name, flags, Mode::from_raw_mode(0o666)) {
            Ok(_) => Ok(target),
            Err(Errno::EXIST) => Err(ProjectError::AlreadyExists(target)),
            Err(err) => Err(io::Error::from(err).into()),
        }
    })();

    if result.is_err() {
        for (parent, name) in created.into_iter().rev() {
            // A concurrent writer may already have populated a folder. Only remove empty ones.
            let _ = unlinkat(&parent, name, AtFlags::REMOVEDIR);
        }
    }
    result
}

fn valid_component(name: &str) -> bool {
    #[cfg(windows)]
    if !windows::allowed_name(name) {
        return false;
    }
    !matches!(name, "" | "." | "..") && !name.contains('\0')
}

#[cfg(unix)]
fn open_parent(parent_dir: &Path, project_root: &Path) -> Result<OwnedFd, ProjectError> {
    let relative = parent_dir
        .strip_prefix(project_root)
        .map_err(|_| ProjectError::OutsideProjectRoot(parent_dir.to_path_buf()))?;
    let flags = directory_flags();
    let mut dir = directory_result(open(project_root, flags, Mode::empty()), project_root)?;
    let mut path = project_root.to_path_buf();
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return Err(ProjectError::OutsideProjectRoot(parent_dir.to_path_buf()));
        };
        path.push(name);
        dir = directory_result(openat(&dir, name, flags, Mode::empty()), &path)?;
    }
    Ok(dir)
}

#[cfg(unix)]
const fn directory_flags() -> OFlags {
    #[cfg(target_os = "linux")]
    let access = OFlags::PATH;
    #[cfg(not(target_os = "linux"))]
    let access = OFlags::RDONLY;
    access
        .union(OFlags::DIRECTORY)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::CLOEXEC)
}

#[cfg(unix)]
fn directory_result(
    result: rustix::io::Result<OwnedFd>,
    path: &Path,
) -> Result<OwnedFd, ProjectError> {
    match result {
        Ok(dir) => Ok(dir),
        Err(Errno::NOTDIR | Errno::LOOP) => Err(ProjectError::InvalidDirectory(path.to_path_buf())),
        Err(err) => Err(io::Error::from(err).into()),
    }
}

#[cfg(test)]
mod tests;
