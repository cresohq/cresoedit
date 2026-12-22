//! Exercise the real pre-UI gate entry point with local commands only.
#![cfg(windows)]

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};

use creso_pilot::{PilotSettings, gate};

const APP: &str = env!("CARGO_BIN_EXE_cresoedit");
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn installed_gate_preserves_arguments_output_and_exit_status() -> TestResult {
    let dir = tempfile::Builder::new().prefix("Pilot checks ").tempdir()?;
    let script = gate::install_script(dir.path(), Path::new(APP))?;
    let vars = PilotSettings::default().run_env_with_gate("project", 2, &script);
    assert!(
        vars.iter()
            .any(|(key, value)| key == "CRESO_PILOT_EXE" && !value.is_empty())
    );
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command",
            r"& $env:CRESO_PILOT_GATE cmd.exe /D /C echo 'two words'; & $env:CRESO_PILOT_GATE cmd.exe /D /C exit /b 17; exit $LASTEXITCODE"])
        .envs(vars)
        .env("CRESO_PILOT_EXE", APP)
        .env_remove("CRESO_PILOT_GATE_HELD")
        .current_dir(dir.path())
        .output()?;
    assert_eq!(output.status.code(), Some(17), "{output:?}");
    assert!(String::from_utf8(output.stdout)?.contains("two words"));
    assert!(gate::lock_path(dir.path()).is_file());
    Ok(())
}

#[test]
fn cancelling_a_waiter_never_runs_its_check() -> TestResult {
    let dir = tempfile::tempdir()?;
    let lock = gate::lock_path(dir.path());
    let holder = std::fs::File::create(&lock)?;
    holder.lock()?;
    let mut command = Command::new(APP);
    command
        .arg(gate::GATE_CLI_ARG)
        .arg(&lock)
        .args(["--", "cmd.exe", "/D", "/C", "mkdir", "started"])
        .env_remove("CRESO_PILOT_GATE_HELD")
        .current_dir(dir.path())
        .stderr(Stdio::piped());
    let mut waiter = command.spawn()?;
    let mut message = String::new();
    BufReader::new(waiter.stderr.take().ok_or("missing gate stderr")?).read_line(&mut message)?;
    waiter.kill()?;
    waiter.wait()?;
    drop(holder);
    assert!(message.contains("waiting for the checks"));
    assert!(!dir.path().join("started").exists());
    assert!(command.status()?.success());
    assert!(dir.path().join("started").is_dir());
    Ok(())
}
