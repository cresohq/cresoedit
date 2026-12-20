#[cfg(unix)]
use super::run_installer;
use std::error::Error;
use std::fs;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::time::Duration;

use super::{
    InstallCancel, InstallError, Installer, RunningInstall, find_program_in, install_output,
    install_spec, run_install,
};

/// Every tool `formatter_command` can run.
const TOOLS: [&str; 7] = [
    "biome",
    "prettier",
    "ruff",
    "shfmt",
    "clang-format",
    "rustfmt",
    "gofmt",
];

#[test]
fn every_formatter_tool_has_an_install_command_and_page() {
    for tool in TOOLS {
        let spec = install_spec(tool);
        assert!(spec.is_some(), "no install command for {tool}");
        if let Some(spec) = spec {
            assert_eq!(spec.tool, tool);
            assert!(spec.docs_url.starts_with("https://"), "{tool}");
            assert!(!spec.args.is_empty(), "{tool}");
        }
    }
    assert_eq!(install_spec("unknown-formatter"), None);
}

#[test]
fn install_commands_use_homebrew_except_rustfmt() {
    let command = |tool| install_spec(tool).map(super::InstallSpec::command_line);
    assert_eq!(command("biome").as_deref(), Some("brew install biome"));
    assert_eq!(
        command("prettier").as_deref(),
        Some("brew install prettier")
    );
    assert_eq!(command("ruff").as_deref(), Some("brew install ruff"));
    assert_eq!(command("shfmt").as_deref(), Some("brew install shfmt"));
    assert_eq!(
        command("clang-format").as_deref(),
        Some("brew install clang-format")
    );
    assert_eq!(
        command("rustfmt").as_deref(),
        Some("rustup component add rustfmt")
    );
    // gofmt ships with Go.
    assert_eq!(command("gofmt").as_deref(), Some("brew install go"));
    assert_eq!(install_spec("gofmt").map(|spec| spec.package), Some("Go"));
    assert_eq!(
        install_spec("rustfmt").map(|spec| spec.installer),
        Some(Installer::Rustup)
    );
}

#[test]
fn programs_are_found_only_as_files_in_the_search_dirs() -> Result<(), Box<dyn Error>> {
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    fs::write(second.path().join("brew"), "")?;
    fs::create_dir(first.path().join("rustup"))?;
    let dirs = [first.path().to_path_buf(), second.path().to_path_buf()];
    assert_eq!(
        find_program_in("brew", &dirs),
        Some(second.path().join("brew"))
    );
    assert_eq!(find_program_in("rustup", &dirs), None);
    assert_eq!(find_program_in("brew", &[]), None);
    Ok(())
}

#[test]
fn installer_output_keeps_the_end_of_stderr() {
    assert_eq!(install_output(b"progress\n", b""), "progress");
    assert_eq!(
        install_output(b"progress\n", b"\nError: no bottle\n"),
        "Error: no bottle"
    );
    let many = (1..=30)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let output = install_output(b"", many.as_bytes());
    assert_eq!(output.lines().count(), 12);
    assert!(output.starts_with("line 19") && output.ends_with("line 30"));
    let long = "x".repeat(5_000);
    let output = install_output(long.as_bytes(), b"");
    assert_eq!(output.chars().count(), 1_201);
    assert!(output.starts_with('…'));
    assert_eq!(install_output(b"", b""), "");
}

/// Writes an executable script without opening it for writing in this process.
///
/// Linux refuses to run a file that any process still has open for writing (`ETXTBSY`). A
/// child forked by another test while this one writes its script holds the write handle until
/// it execs. With `sh` as the writer, this process never has such a handle.
#[cfg(unix)]
fn script(dir: &Path, body: &str) -> Result<PathBuf, Box<dyn Error>> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let path = dir.join("fake-installer");
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod 755 "$1""#, "sh"])
        .arg(&path)
        .stdin(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = writer.stdin.take() {
        stdin.write_all(format!("#!/bin/sh\n{body}\n").as_bytes())?;
    }
    if !writer.wait()?.success() {
        return Err("could not write the fake installer".into());
    }
    Ok(path)
}

#[cfg(unix)]
#[test]
fn a_failing_installer_reports_its_error_output() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let spec = install_spec("biome").ok_or("biome")?;
    let installer = script(
        dir.path(),
        "echo working; echo 'Error: biome: no such formula' >&2; exit 1",
    )?;
    let result = run_installer(
        spec,
        &installer,
        None,
        Duration::from_secs(10),
        &InstallCancel::new(),
    );
    assert!(
        matches!(&result, Err(InstallError::Failed(output)) if output == "Error: biome: no such formula"),
        "{result:?}"
    );
    let installer = script(dir.path(), "exit 0")?;
    assert!(
        run_installer(
            spec,
            &installer,
            None,
            Duration::from_secs(10),
            &InstallCancel::new()
        )
        .is_ok()
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_hanging_installer_times_out() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let spec = install_spec("ruff").ok_or("ruff")?;
    let installer = script(dir.path(), "sleep 30")?;
    let result = run_installer(
        spec,
        &installer,
        None,
        Duration::from_millis(200),
        &InstallCancel::new(),
    );
    assert!(
        matches!(result, Err(InstallError::Timeout("Homebrew"))),
        "{result:?}"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn installers_run_in_the_document_folder() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let spec = install_spec("shfmt").ok_or("shfmt")?;
    let installer = script(dir.path(), "pwd >&2; exit 1")?;
    let project = tempfile::tempdir()?;
    let result = run_installer(
        spec,
        &installer,
        Some(project.path()),
        Duration::from_secs(10),
        &InstallCancel::new(),
    );
    let expected = project.path().canonicalize()?;
    let Err(InstallError::Failed(output)) = result else {
        return Err(format!("{result:?}").into());
    };
    assert_eq!(Path::new(&output).canonicalize()?, expected);
    Ok(())
}

#[cfg(unix)]
mod cancel;

#[test]
fn a_second_install_with_a_busy_installer_is_refused() -> Result<(), Box<dyn Error>> {
    let spec = install_spec("rustfmt").ok_or("rustfmt")?;
    let running = RunningInstall::start(Installer::Rustup).ok_or("rustup already marked")?;
    assert!(RunningInstall::start(Installer::Rustup).is_none());
    let result = run_install(
        spec,
        Path::new("/nonexistent/rustup"),
        None,
        Duration::from_secs(1),
        &InstallCancel::new(),
    );
    assert!(
        matches!(result, Err(InstallError::Busy("rustup"))),
        "{result:?}"
    );
    drop(running);
    assert!(RunningInstall::start(Installer::Rustup).is_some());
    Ok(())
}
