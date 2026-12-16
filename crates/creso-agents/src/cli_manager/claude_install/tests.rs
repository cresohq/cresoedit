#[cfg(unix)]
use std::error::Error;
#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;

#[cfg(unix)]
use super::install_from_archive;
use super::release_asset_name;

#[test]
fn maps_supported_targets_to_release_archives() {
    assert_eq!(
        release_asset_name("macos", "aarch64", false),
        Some("claude-agent-acp-darwin-arm64.zip")
    );
    assert_eq!(
        release_asset_name("macos", "x86_64", false),
        Some("claude-agent-acp-darwin-x64.zip")
    );
    assert_eq!(
        release_asset_name("linux", "x86_64", false),
        Some("claude-agent-acp-linux-x64.tar.gz")
    );
    assert_eq!(
        release_asset_name("linux", "x86_64", true),
        Some("claude-agent-acp-linux-x64-musl.tar.gz")
    );
    assert_eq!(
        release_asset_name("linux", "aarch64", false),
        Some("claude-agent-acp-linux-arm64.tar.gz")
    );
    assert_eq!(release_asset_name("freebsd", "x86_64", false), None);
}

#[cfg(unix)]
fn build_claude_archive(
    root: &Path,
    tag: &str,
    adapter_version: &str,
    claude_label: &str,
) -> Result<PathBuf, Box<dyn Error>> {
    let src_dir = root.join(format!("src-{tag}"));
    fs::create_dir_all(&src_dir)?;
    fs::write(
        src_dir.join("claude-agent-acp"),
        format!("#!/bin/sh\necho {adapter_version}\n"),
    )?;
    fs::write(
        src_dir.join("claude"),
        format!("#!/bin/sh\necho {claude_label}\n"),
    )?;
    let archive = root.join(format!("claude-agent-acp-{tag}.tar.gz"));
    let status = Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(&src_dir)
        .args(["claude-agent-acp", "claude"])
        .status()?;
    assert!(status.success());
    Ok(archive)
}

#[cfg(unix)]
fn run_script_stdout(script: &Path) -> Result<String, Box<dyn Error>> {
    let output = Command::new(script).output()?;
    assert!(output.status.success());
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

#[cfg(unix)]
fn dir_entry_names(dir: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

#[cfg(unix)]
#[test]
fn extracts_and_replaces_standalone_claude_acp_install() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let share_parent = root.path().join("share");
    let bin_dir = root.path().join("bin");
    fs::create_dir_all(&share_parent)?;
    fs::create_dir_all(&bin_dir)?;

    let archive_v1 = build_claude_archive(root.path(), "v1", "0.117.0", "claude-v1")?;
    let archive_v2 = build_claude_archive(root.path(), "v2", "0.118.0", "claude-v2")?;

    let staging1 = tempfile::tempdir_in(&share_parent)?;
    let installed = install_from_archive(
        &archive_v1,
        "claude-agent-acp-linux-x64.tar.gz",
        &share_parent,
        &bin_dir,
        staging1.path(),
    )?;
    drop(staging1);
    assert_eq!(installed, bin_dir.join("claude-agent-acp"));
    assert!(installed.is_file());
    assert!(share_parent.join("claude-agent-acp/claude").is_file());
    assert_eq!(run_script_stdout(&installed)?, "0.117.0");

    // Re-installing (updating) over an existing directory succeeds cleanly.
    let staging2 = tempfile::tempdir_in(&share_parent)?;
    let updated = install_from_archive(
        &archive_v2,
        "claude-agent-acp-linux-x64.tar.gz",
        &share_parent,
        &bin_dir,
        staging2.path(),
    )?;
    drop(staging2);
    assert_eq!(updated, installed);
    assert_eq!(
        fs::canonicalize(&updated)?,
        fs::canonicalize(share_parent.join("claude-agent-acp/claude-agent-acp"))?
    );
    assert_eq!(run_script_stdout(&updated)?, "0.118.0");
    assert_eq!(dir_entry_names(&share_parent)?, ["claude-agent-acp"]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn update_rolls_back_previous_claude_install_when_link_path_is_a_directory()
-> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let share_parent = root.path().join("share");
    let bin_dir = root.path().join("bin");
    fs::create_dir_all(&share_parent)?;
    fs::create_dir_all(&bin_dir)?;

    let archive_v1 = build_claude_archive(root.path(), "v1", "1.0.0", "claude-v1")?;
    let archive_v2 = build_claude_archive(root.path(), "v2", "2.0.0", "claude-v2")?;

    let staging1 = tempfile::tempdir_in(&share_parent)?;
    let installed = install_from_archive(
        &archive_v1,
        "claude-agent-acp-linux-x64.tar.gz",
        &share_parent,
        &bin_dir,
        staging1.path(),
    )?;
    drop(staging1);
    assert_eq!(run_script_stdout(&installed)?, "1.0.0");

    // Replace the final CLI link path with a directory to force link publication to fail without
    // relying on filesystem permissions.
    fs::remove_file(&installed)?;
    fs::create_dir(&installed)?;

    let staging2 = tempfile::tempdir_in(&share_parent)?;
    let outcome = install_from_archive(
        &archive_v2,
        "claude-agent-acp-linux-x64.tar.gz",
        &share_parent,
        &bin_dir,
        staging2.path(),
    );
    // Explicitly drop staging before checking the install to verify TempDir cleanup does not
    // discard the previous working adapter.
    drop(staging2);

    assert!(outcome.is_err());
    let adapter_bin = share_parent.join("claude-agent-acp/claude-agent-acp");
    let bundled_claude = share_parent.join("claude-agent-acp/claude");
    assert_eq!(run_script_stdout(&adapter_bin)?, "1.0.0");
    assert_eq!(run_script_stdout(&bundled_claude)?, "claude-v1");
    assert_eq!(dir_entry_names(&share_parent)?, ["claude-agent-acp"]);
    assert_eq!(dir_entry_names(&bin_dir)?, ["claude-agent-acp"]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn update_preserves_previous_claude_install_when_link_staging_fails() -> Result<(), Box<dyn Error>>
{
    let root = tempfile::tempdir()?;
    let share_parent = root.path().join("share");
    let bin_dir = root.path().join("bin");
    fs::create_dir_all(&share_parent)?;
    fs::create_dir_all(&bin_dir)?;

    let archive_v1 = build_claude_archive(root.path(), "v1", "1.0.0", "claude-v1")?;
    let archive_v2 = build_claude_archive(root.path(), "v2", "2.0.0", "claude-v2")?;

    let staging1 = tempfile::tempdir_in(&share_parent)?;
    let installed = install_from_archive(
        &archive_v1,
        "claude-agent-acp-linux-x64.tar.gz",
        &share_parent,
        &bin_dir,
        staging1.path(),
    )?;
    drop(staging1);

    // Passing a regular file as `bin_dir` fails during link preparation before the existing
    // installation directory is touched.
    let blocked_bin = root.path().join("blocked-bin");
    fs::write(&blocked_bin, "not a directory")?;

    let staging2 = tempfile::tempdir_in(&share_parent)?;
    let outcome = install_from_archive(
        &archive_v2,
        "claude-agent-acp-linux-x64.tar.gz",
        &share_parent,
        &blocked_bin,
        staging2.path(),
    );
    drop(staging2);

    assert!(outcome.is_err());
    assert_eq!(run_script_stdout(&installed)?, "1.0.0");
    assert_eq!(dir_entry_names(&share_parent)?, ["claude-agent-acp"]);
    Ok(())
}
