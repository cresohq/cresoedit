//! Transactional directory swap and CLI link publication for standalone adapter installers.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

/// Inputs for publishing a staged standalone adapter directory and its CLI entrypoint link.
#[derive(Debug)]
pub(crate) struct StagedInstall<'a> {
    /// Directory and CLI link name (for example, `claude-agent-acp` or `pi-acp`).
    pub(crate) name: &'a str,
    /// Newly extracted and validated directory inside `staging_root`.
    pub(crate) staged_dir: &'a Path,
    /// Relative path to the executable entry inside `staged_dir` and the final install directory.
    pub(crate) entry_rel: &'a Path,
    /// Parent directory holding the installed adapter directory (for example, `~/.local/share`).
    pub(crate) share_parent: &'a Path,
    /// Directory where the user-facing CLI link is published (for example, `~/.local/bin`), or
    /// `None` to publish no link: the entry is then started from the installed directory.
    pub(crate) bin_dir: Option<&'a Path>,
    /// Temporary staging root whose cleanup may remove failed new files on error.
    pub(crate) staging_root: &'a Path,
}

/// Marks `path` executable (`0o755`) on Unix systems.
#[cfg_attr(
    not(unix),
    expect(
        clippy::unnecessary_wraps,
        clippy::missing_const_for_fn,
        reason = "only Unix can fail to set the execute bit"
    )
)]
pub(crate) fn set_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))
            .map_err(|err| format!("Failed to mark {} executable: {err}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// Atomically replaces `share_parent/<name>` with `staged_dir` and publishes `bin_dir/<name>`
/// pointing to `share_parent/<name>/<entry_rel>`. Without a `bin_dir`, returns the entry inside
/// the installed directory instead.
///
/// The CLI link is staged in `bin_dir` before moving any previous installation so a non-writable
/// `bin_dir` fails without disturbing the working adapter. If publishing the staged link fails
/// after the directory swap, the new directory is removed and the previous installation is
/// restored. If rollback itself fails, the previous installation remains in a sibling backup
/// directory under `share_parent` (outside `staging_root`) so staging cleanup cannot discard it.
pub(crate) fn publish_staged_install(spec: &StagedInstall<'_>) -> Result<PathBuf, String> {
    publish_staged_install_with(spec, rename_path, rename_path)
}

fn rename_path(from: &Path, to: &Path) -> io::Result<()> {
    creso_core::sharing::rename(from, to)
}

fn publish_staged_install_with<P, R>(
    spec: &StagedInstall<'_>,
    publish_link: P,
    restore_rename: R,
) -> Result<PathBuf, String>
where
    P: FnOnce(&Path, &Path) -> io::Result<()>,
    R: FnOnce(&Path, &Path) -> io::Result<()>,
{
    let install_dir = spec.share_parent.join(spec.name);
    let target_bin = install_dir.join(spec.entry_rel);
    let staged_binary = spec.staged_dir.join(spec.entry_rel);
    let link_path = spec.bin_dir.map(|bin_dir| bin_dir.join(spec.name));

    // Prepare the link inside `bin_dir` before touching the existing install so an unwritable
    // `bin_dir` fails cleanly while the previous installation and symlink stay intact.
    let staged_link = link_path
        .as_deref()
        .map(|link_path| StagedLink::prepare(spec.name, &staged_binary, &target_bin, link_path))
        .transpose()?;

    let had_previous = match fs::symlink_metadata(&install_dir) {
        Ok(_) => true,
        Err(err) if err.kind() == io::ErrorKind::NotFound => false,
        Err(err) => {
            return Err(format!(
                "Failed to inspect existing installation at {}: {err}",
                install_dir.display()
            ));
        }
    };

    // Keep the backup directly under `share_parent` (outside `staging_root`) so caller-owned
    // `TempDir` cleanup cannot destroy it if rollback fails.
    let backup_dir = if had_previous {
        let backup = unique_sibling_path(spec.share_parent, &format!("{}.backup", spec.name))?;
        rename_path(&install_dir, &backup).map_err(|err| {
            format!(
                "Failed to move previous installation at {}: {err}",
                install_dir.display()
            )
        })?;
        Some(backup)
    } else {
        None
    };

    if let Err(err) = rename_path(spec.staged_dir, &install_dir) {
        let primary = format!(
            "Failed to install {} into {}: {err}",
            spec.name,
            install_dir.display()
        );
        return Err(match backup_dir.as_deref() {
            Some(backup) => {
                restore_backup_or_report(backup, &install_dir, &primary, restore_rename)
            }
            None => primary,
        });
    }

    if let (Some(staged_link), Some(link_path)) = (staged_link, link_path.as_deref())
        && let Err(link_err) = staged_link.publish(&target_bin, link_path, publish_link)
    {
        return Err(rollback_after_link_failure(
            &install_dir,
            backup_dir.as_deref(),
            spec.staging_root,
            &link_err,
            restore_rename,
        ));
    }

    if let Some(backup) = backup_dir
        && let Err(err) = remove_path_any(&backup)
    {
        tracing::warn!(
            path = %backup.display(),
            error = %err,
            "Failed to remove previous adapter backup after successful update"
        );
    }
    Ok(link_path.unwrap_or(target_bin))
}

struct StagedLink {
    tmp_path: PathBuf,
    published: bool,
}

impl StagedLink {
    fn prepare(
        name: &str,
        staged_binary: &Path,
        final_target: &Path,
        link_path: &Path,
    ) -> Result<Self, String> {
        let parent = link_path
            .parent()
            .ok_or_else(|| format!("Invalid link path: {}", link_path.display()))?;
        let tmp_path = unique_sibling_path(parent, &format!(".{name}.tmp"))?;

        #[cfg(unix)]
        {
            let _ = staged_binary;
            std::os::unix::fs::symlink(final_target, &tmp_path)
                .map_err(|err| format!("Failed to create symlink {}: {err}", tmp_path.display()))?;
        }
        #[cfg(not(unix))]
        {
            let _ = final_target;
            fs::copy(staged_binary, &tmp_path)
                .map_err(|err| format!("Failed to stage {}: {err}", tmp_path.display()))?;
        }

        Ok(Self {
            tmp_path,
            published: false,
        })
    }

    fn publish(
        mut self,
        final_target: &Path,
        link_path: &Path,
        rename_link: impl FnOnce(&Path, &Path) -> io::Result<()>,
    ) -> Result<(), String> {
        rename_link(&self.tmp_path, link_path).map_err(|err| {
            #[cfg(unix)]
            {
                format!(
                    "Failed to link {} -> {}: {err}",
                    link_path.display(),
                    final_target.display()
                )
            }
            #[cfg(not(unix))]
            {
                let _ = final_target;
                format!("Failed to publish binary to {}: {err}", link_path.display())
            }
        })?;
        self.published = true;
        Ok(())
    }
}

impl Drop for StagedLink {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_file(&self.tmp_path);
        }
    }
}

fn rollback_after_link_failure<R>(
    install_dir: &Path,
    backup_dir: Option<&Path>,
    staging_root: &Path,
    primary_err: &str,
    restore_rename: R,
) -> String
where
    R: FnOnce(&Path, &Path) -> io::Result<()>,
{
    if let Err(clear_err) = clear_failed_install(install_dir, staging_root) {
        return backup_dir.map_or_else(
            || {
                format!(
                    "{primary_err}; failed to clean up new installation at {} ({clear_err})",
                    install_dir.display()
                )
            },
            |backup| {
                format!(
                    "{primary_err}; failed to roll back new installation ({clear_err}); \
                     previous installation preserved at {}",
                    backup.display()
                )
            },
        );
    }

    backup_dir.map_or_else(
        || primary_err.to_owned(),
        |backup| restore_backup_or_report(backup, install_dir, primary_err, restore_rename),
    )
}

fn clear_failed_install(install_dir: &Path, staging_root: &Path) -> Result<(), String> {
    let move_err = match unique_sibling_path(staging_root, "failed") {
        Ok(failed_dir) => match rename_path(install_dir, &failed_dir) {
            Ok(()) => return Ok(()),
            Err(err) => err.to_string(),
        },
        Err(err) => err,
    };
    remove_path_any(install_dir).map_err(|rm_err| format!("{move_err}; remove failed: {rm_err}"))
}

fn restore_backup_or_report<R>(
    backup_dir: &Path,
    install_dir: &Path,
    primary_err: &str,
    restore_rename: R,
) -> String
where
    R: FnOnce(&Path, &Path) -> io::Result<()>,
{
    match restore_rename(backup_dir, install_dir) {
        Ok(()) => primary_err.to_owned(),
        Err(restore_err) => format!(
            "{primary_err}; failed to restore previous installation ({restore_err}); \
             previous installation preserved at {}",
            backup_dir.display()
        ),
    }
}

fn unique_sibling_path(parent: &Path, prefix: &str) -> Result<PathBuf, String> {
    let pid = std::process::id();
    for _ in 0..1024 {
        let seq = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!("{prefix}.{pid}.{seq}"));
        match fs::symlink_metadata(&candidate) {
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(candidate),
            Err(err) => {
                return Err(format!(
                    "Failed to check temporary path {}: {err}",
                    candidate.display()
                ));
            }
        }
    }
    Err(format!(
        "Could not allocate unique temporary path under {}",
        parent.display()
    ))
}

fn remove_path_any(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests;
