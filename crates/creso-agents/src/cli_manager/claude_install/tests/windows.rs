use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::super::{install_from_archive, tar_program, windows_system_tar};

fn build_windows_archive(root: &Path, tag: &str) -> Result<PathBuf, Box<dyn Error>> {
    let src_dir = root.join(format!("src-{tag}"));
    fs::create_dir_all(&src_dir)?;
    fs::write(
        src_dir.join("claude-agent-acp.exe"),
        format!("adapter {tag}"),
    )?;
    fs::write(src_dir.join("claude.exe"), format!("claude {tag}"))?;
    let archive = root.join(format!("claude-agent-acp-{tag}.zip"));
    let status = Command::new("tar")
        .arg("-a")
        .arg("-cf")
        .arg(&archive)
        .arg("-C")
        .arg(&src_dir)
        .args(["claude-agent-acp.exe", "claude.exe"])
        .status()?;
    assert!(status.success());
    Ok(archive)
}

#[test]
fn installs_the_adapter_next_to_the_bundled_claude_without_a_link() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let share_parent = root.path().join("share");
    fs::create_dir_all(&share_parent)?;
    let install_dir = share_parent.join("claude-agent-acp");

    for tag in ["v1", "v2"] {
        let archive = build_windows_archive(root.path(), tag)?;
        let staging = tempfile::tempdir_in(&share_parent)?;
        let installed = install_from_archive(
            &archive,
            "claude-agent-acp-windows-x64.zip",
            &share_parent,
            None,
            staging.path(),
        )?;
        drop(staging);

        // The adapter only finds `claude.exe` in its own folder, so it must run from there.
        assert_eq!(installed, install_dir.join("claude-agent-acp.exe"));
        assert_eq!(fs::read_to_string(&installed)?, format!("adapter {tag}"));
        assert_eq!(
            fs::read_to_string(install_dir.join("claude.exe"))?,
            format!("claude {tag}")
        );
        let entries: Vec<_> = fs::read_dir(&share_parent)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<Result<_, _>>()?;
        assert_eq!(entries, ["claude-agent-acp"]);
    }
    Ok(())
}

#[test]
fn rejects_an_archive_without_the_bundled_claude() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let share_parent = root.path().join("share");
    fs::create_dir_all(&share_parent)?;
    // A Unix archive layout (no `.exe` names) is not a Windows install.
    let src_dir = root.path().join("unix");
    fs::create_dir_all(&src_dir)?;
    fs::write(src_dir.join("claude-agent-acp"), "")?;
    fs::write(src_dir.join("claude"), "")?;
    let unix_archive = root.path().join("unix.zip");
    let status = Command::new("tar")
        .args(["-a", "-cf"])
        .arg(&unix_archive)
        .arg("-C")
        .arg(&src_dir)
        .args(["claude-agent-acp", "claude"])
        .status()?;
    assert!(status.success());

    let staging = tempfile::tempdir_in(&share_parent)?;
    let outcome = install_from_archive(
        &unix_archive,
        "claude-agent-acp-windows-x64.zip",
        &share_parent,
        None,
        staging.path(),
    );
    drop(staging);
    assert!(outcome.is_err());
    assert!(!share_parent.join("claude-agent-acp").exists());
    Ok(())
}

/// Regression: with Git's or MSYS's GNU tar first in `PATH`, extraction failed with
/// "Cannot connect to C: resolve failed". The installer uses Windows' own tar by full path.
#[test]
fn extracts_with_the_system_tar_by_full_path() {
    let tar = tar_program();
    assert!(tar.is_absolute(), "{}", tar.display());
    assert!(tar.ends_with(r"System32\tar.exe"), "{}", tar.display());
    assert!(tar.is_file(), "{} is missing", tar.display());

    assert_eq!(
        windows_system_tar(Some(r"D:\Win".into())),
        Path::new(r"D:\Win\System32\tar.exe")
    );
    for unset in [None, Some("".into())] {
        assert_eq!(
            windows_system_tar(unset),
            Path::new(r"C:\Windows\System32\tar.exe")
        );
    }
}
