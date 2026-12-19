use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{
    StagedInstall, publish_staged_install, publish_staged_install_with, restore_backup_or_report,
};

fn stage_sample_adapter(staging_root: &Path, content: &str) -> Result<PathBuf, Box<dyn Error>> {
    let staged_dir = staging_root.join("staged");
    fs::create_dir_all(staged_dir.join("bin"))?;
    fs::write(staged_dir.join("bin").join("tool"), content)?;
    fs::write(staged_dir.join("marker.txt"), content)?;
    Ok(staged_dir)
}

fn dir_entry_names(dir: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

#[test]
fn preserves_recoverable_backup_outside_staging_when_rollback_fails() -> Result<(), Box<dyn Error>>
{
    let root = tempfile::tempdir()?;
    let share_parent = root.path().join("share");
    let bin_dir = root.path().join("bin");
    fs::create_dir_all(&share_parent)?;
    fs::create_dir_all(&bin_dir)?;

    let staging1 = tempfile::tempdir_in(&share_parent)?;
    let staged_v1 = stage_sample_adapter(staging1.path(), "v1\n")?;
    let entry_rel = Path::new("bin").join("tool");
    publish_staged_install(&StagedInstall {
        name: "adapter",
        staged_dir: &staged_v1,
        entry_rel: &entry_rel,
        share_parent: &share_parent,
        bin_dir: Some(&bin_dir),
        staging_root: staging1.path(),
    })?;
    drop(staging1);

    let staging2 = tempfile::tempdir_in(&share_parent)?;
    let staged_v2 = stage_sample_adapter(staging2.path(), "v2\n")?;
    let outcome = publish_staged_install_with(
        &StagedInstall {
            name: "adapter",
            staged_dir: &staged_v2,
            entry_rel: &entry_rel,
            share_parent: &share_parent,
            bin_dir: Some(&bin_dir),
            staging_root: staging2.path(),
        },
        |_, _| Err(io::Error::other("simulated link failure")),
        |_, _| Err(io::Error::other("simulated restore failure")),
    );
    drop(staging2);

    let Err(err) = outcome else {
        return Err("expected publish failure".into());
    };
    assert!(err.contains("simulated link failure"), "{err}");
    assert!(err.contains("simulated restore failure"), "{err}");
    assert!(err.contains("preserved at "), "{err}");

    let share_entries = dir_entry_names(&share_parent)?;
    let backup_name = share_entries
        .iter()
        .find(|name| name.starts_with("adapter.backup."))
        .ok_or("expected recoverable backup directory in share_parent")?;
    let backup_dir = share_parent.join(backup_name);
    let backup_text = backup_dir.display().to_string();
    assert!(err.contains(&backup_text), "{err}");
    assert_eq!(fs::read_to_string(backup_dir.join(&entry_rel))?, "v1\n");
    assert_eq!(fs::read_to_string(backup_dir.join("marker.txt"))?, "v1\n");

    let bin_entries = dir_entry_names(&bin_dir)?;
    assert_eq!(bin_entries, ["adapter"]);
    Ok(())
}

#[test]
fn preserves_recoverable_backup_when_real_restore_rename_fails() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let share_parent = root.path().join("share");
    let backup_dir = share_parent.join("adapter.backup.test");
    let install_dir = share_parent.join("adapter");
    fs::create_dir_all(&backup_dir)?;
    fs::create_dir_all(&install_dir)?;
    fs::write(backup_dir.join("tool"), "v1\n")?;
    // A non-empty destination directory causes `fs::rename` to fail on all platforms.
    fs::write(install_dir.join("occupied"), "blocker\n")?;

    let err =
        restore_backup_or_report(&backup_dir, &install_dir, "link failed", super::rename_path);
    let backup_text = backup_dir.display().to_string();
    assert!(err.contains("link failed"), "{err}");
    assert!(err.contains("failed to restore"), "{err}");
    assert!(err.contains(&backup_text), "{err}");
    assert_eq!(fs::read_to_string(backup_dir.join("tool"))?, "v1\n");
    Ok(())
}

#[test]
fn fresh_install_rolls_back_directory_when_link_path_is_a_directory() -> Result<(), Box<dyn Error>>
{
    let root = tempfile::tempdir()?;
    let share_parent = root.path().join("share");
    let bin_dir = root.path().join("bin");
    fs::create_dir_all(&share_parent)?;
    fs::create_dir_all(bin_dir.join("adapter"))?;

    let staging = tempfile::tempdir_in(&share_parent)?;
    let staged_v1 = stage_sample_adapter(staging.path(), "v1\n")?;
    let entry_rel = Path::new("bin").join("tool");
    let outcome = publish_staged_install(&StagedInstall {
        name: "adapter",
        staged_dir: &staged_v1,
        entry_rel: &entry_rel,
        share_parent: &share_parent,
        bin_dir: Some(&bin_dir),
        staging_root: staging.path(),
    });
    drop(staging);

    assert!(outcome.is_err());
    assert!(!share_parent.join("adapter").exists());
    assert_eq!(dir_entry_names(&share_parent)?, Vec::<String>::new());
    assert_eq!(dir_entry_names(&bin_dir)?, ["adapter"]);
    Ok(())
}
