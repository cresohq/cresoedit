#[cfg(unix)]
use super::run_installer;
use std::error::Error;
use std::fs;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::time::Duration;

use crate::formatter::install::install_spec;

use super::{
    InstallCancel, InstallError, Installer, RunningInstall, find_program_in, install_output,
    missing_tool_in, run_install,
};

#[test]
fn programs_are_found_only_as_files_in_the_search_dirs() -> Result<(), Box<dyn Error>> {
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    let file = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
    fs::write(second.path().join(file("brew")), "")?;
    fs::create_dir(first.path().join(file("rustup")))?;
    let dirs = [first.path().to_path_buf(), second.path().to_path_buf()];
    assert_eq!(
        find_program_in("brew", &dirs),
        Some(second.path().join(file("brew")))
    );
    assert_eq!(find_program_in("rustup", &dirs), None);
    assert_eq!(find_program_in("brew", &[]), None);
    Ok(())
}

#[test]
fn every_tool_of_a_package_has_to_be_there() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let dirs = [dir.path().to_path_buf()];
    let file = |name: &str| {
        dir.path()
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    };
    let tools = ["ffmpeg", "ffprobe"];
    assert_eq!(missing_tool_in(&tools, &dirs), Some("ffmpeg"));
    fs::write(file("ffmpeg"), "")?;
    assert_eq!(missing_tool_in(&tools, &dirs), Some("ffprobe"));
    fs::write(file("ffprobe"), "")?;
    assert_eq!(missing_tool_in(&tools, &dirs), None);
    Ok(())
}

#[test]
fn installer_output_drops_overwritten_progress() {
    let output = b"  - \r  \\ \r    \r\r\nDownloading\r 10%\r 100%\r\nNo package found\r\n";
    assert_eq!(install_output(output, b""), " 100%\nNo package found");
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
