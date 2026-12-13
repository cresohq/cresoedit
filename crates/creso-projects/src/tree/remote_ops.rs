//! Explorer file operations for projects on an SSH host.
//!
//! The local versions work on file descriptors; these send the same changes to the host.
//! Every path must lie strictly inside the remote project root.

use std::io;
use std::path::{Component, Path, PathBuf};

use creso_ssh::ops::{RemoteEntryOp, apply_entry_op};

use super::{duplicate_path, validate_entry_name};
use crate::ProjectError;

/// How many copy names Duplicate tries on a host.
const MAX_REMOTE_DUPLICATE_ATTEMPTS: usize = 200;

/// Error for actions that need local file access and have no remote version yet.
pub(super) fn unsupported(action: &str) -> ProjectError {
    ProjectError::Io(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{action} is not available for projects on an SSH host yet"),
    ))
}

/// Checks that `path` is strictly inside the remote `root` without `..` segments.
fn inside_root(path: &Path, root: &Path) -> Result<(), ProjectError> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| ProjectError::OutsideProjectRoot(path.to_path_buf()))?;
    let escapes = relative
        .components()
        .any(|component| !matches!(component, Component::Normal(_)));
    if relative.as_os_str().is_empty() || escapes {
        return Err(ProjectError::OutsideProjectRoot(path.to_path_buf()));
    }
    Ok(())
}

/// Runs `op`, turning an existing destination into [`ProjectError::AlreadyExists`].
fn run(op: RemoteEntryOp<'_>, target: &Path) -> Result<(), ProjectError> {
    apply_entry_op(op).map_err(|err| {
        if err.kind() == io::ErrorKind::AlreadyExists {
            ProjectError::AlreadyExists(target.to_path_buf())
        } else {
            ProjectError::Io(err)
        }
    })
}

pub(super) fn create_directory(parent_dir: &Path, name: &str) -> Result<PathBuf, ProjectError> {
    let target = parent_dir.join(validate_entry_name(name)?);
    run(RemoteEntryOp::CreateDir(&target), &target)?;
    Ok(target)
}

pub(super) fn create_file(
    parent_dir: &Path,
    name: &str,
    project_root: &Path,
) -> Result<PathBuf, ProjectError> {
    let mut target = parent_dir.to_path_buf();
    for component in name.trim().split('/') {
        if matches!(component, "" | "." | "..") || component.contains('\0') {
            return Err(ProjectError::InvalidEntryName(name.to_owned()));
        }
        target.push(component);
    }
    inside_root(&target, project_root)?;
    run(RemoteEntryOp::CreateFile(&target), &target)?;
    Ok(target)
}

pub(super) fn rename_entry(from: &Path, new_name: &str) -> Result<PathBuf, ProjectError> {
    let parent = from
        .parent()
        .ok_or_else(|| ProjectError::InvalidDirectory(from.to_path_buf()))?;
    let target = parent.join(validate_entry_name(new_name)?);
    run(RemoteEntryOp::Rename { from, to: &target }, &target)?;
    Ok(target)
}

pub(super) fn delete_entry(target: &Path, project_root: &Path) -> Result<(), ProjectError> {
    inside_root(target, project_root)?;
    run(RemoteEntryOp::Remove(target), target)
}

pub(super) fn duplicate_entry(source: &Path, project_root: &Path) -> Result<PathBuf, ProjectError> {
    inside_root(source, project_root)?;
    let parent = source
        .parent()
        .ok_or_else(|| ProjectError::InvalidDirectory(source.to_path_buf()))?;
    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ProjectError::InvalidEntryName(source.display().to_string()))?;
    let siblings = creso_ssh::ops::list_dir(parent)?;
    let is_dir = siblings
        .iter()
        .any(|entry| entry.name == name && entry.kind == creso_ssh::fs::EntryKind::Dir);
    let target = (1..=MAX_REMOTE_DUPLICATE_ATTEMPTS)
        .map(|attempt| duplicate_path(parent, name, is_dir, attempt))
        .find(|candidate| {
            let candidate_name = candidate.file_name().and_then(|n| n.to_str());
            !siblings
                .iter()
                .any(|entry| Some(entry.name.as_str()) == candidate_name)
        })
        .ok_or_else(|| ProjectError::AlreadyExists(parent.join(name)))?;
    run(
        RemoteEntryOp::Copy {
            from: source,
            to: &target,
        },
        &target,
    )?;
    Ok(target)
}

pub(super) fn move_entry_into_dir(
    source: &Path,
    target_dir: &Path,
    project_root: &Path,
) -> Result<PathBuf, ProjectError> {
    inside_root(source, project_root)?;
    if target_dir != project_root {
        inside_root(target_dir, project_root)?;
    }
    if target_dir.starts_with(source) {
        return Err(ProjectError::InvalidDirectory(target_dir.to_path_buf()));
    }
    if source.parent() == Some(target_dir) {
        return Ok(source.to_path_buf());
    }
    let name = source
        .file_name()
        .ok_or_else(|| ProjectError::InvalidEntryName(source.display().to_string()))?;
    let target = target_dir.join(name);
    run(
        RemoteEntryOp::Rename {
            from: source,
            to: &target,
        },
        &target,
    )?;
    Ok(target)
}

pub(super) fn move_entry_exact(
    from: &Path,
    to: &Path,
    project_root: &Path,
) -> Result<(), ProjectError> {
    inside_root(from, project_root)?;
    inside_root(to, project_root)?;
    if to.starts_with(from) {
        return Err(ProjectError::InvalidDirectory(to.to_path_buf()));
    }
    run(RemoteEntryOp::Rename { from, to }, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_must_stay_inside_the_remote_root() {
        let root = creso_ssh::encode("devbox", "/srv/app");
        assert!(inside_root(&root.join("src/main.rs"), &root).is_ok());
        assert!(inside_root(&root, &root).is_err());
        assert!(inside_root(&root.join("../etc"), &root).is_err());
        assert!(inside_root(&creso_ssh::encode("other", "/srv/app/x"), &root).is_err());
    }

    #[test]
    fn invalid_names_and_escapes_fail_before_contacting_the_host() {
        let root = creso_ssh::encode("never-connected.invalid", "/srv/app");
        assert!(matches!(
            create_file(&root, "a/../../b", &root),
            Err(ProjectError::InvalidEntryName(_))
        ));
        assert!(matches!(
            delete_entry(&root, &root),
            Err(ProjectError::OutsideProjectRoot(_))
        ));
        assert!(matches!(
            move_entry_into_dir(&root.join("a"), &root.join("a/b"), &root),
            Err(ProjectError::InvalidDirectory(_))
        ));
    }

    #[test]
    fn a_disconnected_host_reports_not_connected() {
        let root = creso_ssh::encode("never-connected.invalid", "/srv/app");
        let err = create_directory(&root, "new");
        assert!(
            matches!(err, Err(ProjectError::Io(ref io)) if io.kind() == io::ErrorKind::NotConnected),
            "{err:?}"
        );
        // Unknown on a disconnected host: the operation itself reports the error.
        assert!(crate::entry_exists(&root.join("a.rs")));
        assert!(!crate::entry_exists(Path::new(
            "/definitely/not/here.creso"
        )));
    }
}
