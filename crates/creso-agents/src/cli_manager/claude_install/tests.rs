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
use super::is_direct_claude_cli;
use super::release::{CLAUDE_ACP_RELEASE_PAGE, CLAUDE_ACP_VERSION, release_asset};
#[cfg(unix)]
use crate::test_fixtures::{InstallDirs, dir_entry_names};

#[test]
fn maps_supported_targets_to_pinned_release_archives() {
    let name = |os, arch, musl| release_asset(os, arch, musl).map(|asset| asset.name);
    assert_eq!(
        name("macos", "aarch64", false),
        Some("claude-agent-acp-darwin-arm64.zip")
    );
    assert_eq!(
        name("macos", "x86_64", false),
        Some("claude-agent-acp-darwin-x64.zip")
    );
    assert_eq!(
        name("linux", "x86_64", false),
        Some("claude-agent-acp-linux-x64.tar.gz")
    );
    assert_eq!(
        name("linux", "x86_64", true),
        Some("claude-agent-acp-linux-x64-musl.tar.gz")
    );
    assert_eq!(
        name("linux", "aarch64", false),
        Some("claude-agent-acp-linux-arm64.tar.gz")
    );
    assert_eq!(
        name("linux", "aarch64", true),
        Some("claude-agent-acp-linux-arm64-musl.tar.gz")
    );
    assert_eq!(
        name("windows", "x86_64", false),
        Some("claude-agent-acp-windows-x64.zip")
    );
    assert_eq!(
        name("windows", "aarch64", false),
        Some("claude-agent-acp-windows-arm64.zip")
    );
    assert_eq!(name("freebsd", "x86_64", false), None);
}

#[test]
fn every_pinned_asset_has_a_distinct_sha256_and_a_versioned_url() -> Result<(), String> {
    let targets = [
        ("macos", "aarch64", false),
        ("macos", "x86_64", false),
        ("linux", "x86_64", false),
        ("linux", "x86_64", true),
        ("linux", "aarch64", false),
        ("linux", "aarch64", true),
        ("windows", "x86_64", false),
        ("windows", "aarch64", false),
    ];
    let mut hashes = std::collections::BTreeSet::new();
    for (os, arch, musl) in targets {
        let asset = release_asset(os, arch, musl)
            .ok_or_else(|| format!("no pinned asset for {os}/{arch}"))?;
        assert_eq!(asset.sha256.len(), 64, "{}", asset.name);
        assert!(
            asset
                .sha256
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "{}",
            asset.name
        );
        assert!(
            hashes.insert(asset.sha256),
            "duplicate hash for {}",
            asset.name
        );
        assert_eq!(
            asset.url(),
            format!(
                "https://github.com/agentclientprotocol/claude-agent-acp/releases/download/v{CLAUDE_ACP_VERSION}/{}",
                asset.name
            )
        );
        assert!(!asset.url().contains("latest"));
    }
    assert_eq!(
        CLAUDE_ACP_RELEASE_PAGE,
        format!(
            "https://github.com/agentclientprotocol/claude-agent-acp/releases/tag/v{CLAUDE_ACP_VERSION}"
        )
    );
    Ok(())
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

/// Installs `archive` into `dirs.share` with its link in `bin_dir`. The outer error is a failed test
/// setup. Its staging folder is gone afterwards, so checks also see what removing it breaks.
#[cfg(unix)]
fn install(
    dirs: &InstallDirs,
    archive: &Path,
    bin_dir: &Path,
) -> Result<Result<PathBuf, String>, Box<dyn Error>> {
    let staging = tempfile::tempdir_in(&dirs.share)?;
    Ok(install_from_archive(
        archive,
        "claude-agent-acp-linux-x64.tar.gz",
        &dirs.share,
        Some(bin_dir),
        staging.path(),
    ))
}

#[cfg(unix)]
#[test]
fn extracts_and_replaces_standalone_claude_acp_install() -> Result<(), Box<dyn Error>> {
    let dirs = InstallDirs::new()?;

    let archive_v1 = build_claude_archive(dirs.root(), "v1", "0.117.0", "claude-v1")?;
    let archive_v2 = build_claude_archive(dirs.root(), "v2", "0.118.0", "claude-v2")?;

    let installed = install(&dirs, &archive_v1, &dirs.bin)??;
    assert_eq!(installed, dirs.bin.join("claude-agent-acp"));
    assert!(installed.is_file());
    assert!(dirs.share.join("claude-agent-acp/claude").is_file());
    assert_eq!(run_script_stdout(&installed)?, "0.117.0");

    // Re-installing (updating) over an existing directory succeeds cleanly.
    let updated = install(&dirs, &archive_v2, &dirs.bin)??;
    assert_eq!(updated, installed);
    assert_eq!(
        fs::canonicalize(&updated)?,
        fs::canonicalize(dirs.share.join("claude-agent-acp/claude-agent-acp"))?
    );
    assert_eq!(run_script_stdout(&updated)?, "0.118.0");
    assert_eq!(dir_entry_names(&dirs.share)?, ["claude-agent-acp"]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn update_rolls_back_previous_claude_install_when_link_path_is_a_directory()
-> Result<(), Box<dyn Error>> {
    let dirs = InstallDirs::new()?;

    let archive_v1 = build_claude_archive(dirs.root(), "v1", "1.0.0", "claude-v1")?;
    let archive_v2 = build_claude_archive(dirs.root(), "v2", "2.0.0", "claude-v2")?;

    let installed = install(&dirs, &archive_v1, &dirs.bin)??;
    assert_eq!(run_script_stdout(&installed)?, "1.0.0");

    // Replace the final CLI link path with a directory to force link publication to fail without
    // relying on filesystem permissions.
    fs::remove_file(&installed)?;
    fs::create_dir(&installed)?;

    let outcome = install(&dirs, &archive_v2, &dirs.bin)?;

    assert!(outcome.is_err());
    let adapter_bin = dirs.share.join("claude-agent-acp/claude-agent-acp");
    let bundled_claude = dirs.share.join("claude-agent-acp/claude");
    assert_eq!(run_script_stdout(&adapter_bin)?, "1.0.0");
    assert_eq!(run_script_stdout(&bundled_claude)?, "claude-v1");
    assert_eq!(dir_entry_names(&dirs.share)?, ["claude-agent-acp"]);
    assert_eq!(dir_entry_names(&dirs.bin)?, ["claude-agent-acp"]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn update_preserves_previous_claude_install_when_link_staging_fails() -> Result<(), Box<dyn Error>>
{
    let dirs = InstallDirs::new()?;

    let archive_v1 = build_claude_archive(dirs.root(), "v1", "1.0.0", "claude-v1")?;
    let archive_v2 = build_claude_archive(dirs.root(), "v2", "2.0.0", "claude-v2")?;

    let installed = install(&dirs, &archive_v1, &dirs.bin)??;

    // Passing a regular file as `bin_dir` fails during link preparation before the existing
    // installation directory is touched.
    let blocked_bin = dirs.root().join("blocked-bin");
    fs::write(&blocked_bin, "not a directory")?;

    let outcome = install(&dirs, &archive_v2, &blocked_bin)?;

    assert!(outcome.is_err());
    assert_eq!(run_script_stdout(&installed)?, "1.0.0");
    assert_eq!(dir_entry_names(&dirs.share)?, ["claude-agent-acp"]);
    Ok(())
}

#[test]
fn only_the_claude_cli_itself_counts_as_the_direct_cli() {
    assert!(is_direct_claude_cli(std::path::Path::new(
        "/usr/local/bin/claude"
    )));
    assert!(!is_direct_claude_cli(std::path::Path::new(
        "/usr/local/bin/claude-agent-acp"
    )));
    assert_eq!(
        is_direct_claude_cli(std::path::Path::new(r"C:\tools\claude.exe")),
        cfg!(windows)
    );
    assert!(!is_direct_claude_cli(std::path::Path::new(
        r"C:\tools\claude-agent-acp.exe"
    )));
    assert!(!is_direct_claude_cli(std::path::Path::new(
        r"C:\tools\claude.cmd"
    )));
}

#[cfg(windows)]
mod windows;
