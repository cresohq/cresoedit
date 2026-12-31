use std::error::Error;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process, test_kill_process};

use super::{collect_stdout_threaded, run_stdout_with_timeout};

struct HelperPidGuard {
    pid_file: PathBuf,
}

impl HelperPidGuard {
    const fn new(pid_file: PathBuf) -> Self {
        Self { pid_file }
    }

    fn helper_pids(&self) -> Vec<Pid> {
        let Ok(raw) = std::fs::read_to_string(&self.pid_file) else {
            return Vec::new();
        };
        raw.lines()
            .filter_map(|line| line.trim().parse::<i32>().ok().and_then(Pid::from_raw))
            .collect()
    }
}

impl Drop for HelperPidGuard {
    fn drop(&mut self) {
        for pid in self.helper_pids() {
            let _ = kill_process(pid, Signal::KILL);
        }
    }
}

#[test]
fn run_stdout_with_timeout_strips_appimage_vars() -> Result<(), Box<dyn Error>> {
    let script = "for v in ARGV0 APPIMAGE APPDIR OWD CRESO_KEEP; do \
                  eval \"val=\\${$v-__UNSET__}\"; \
                  printf '%s=%s\\n' \"$v\" \"$val\"; \
                  done";
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", script]);
    for var in creso_core::child_env::APPIMAGE_VARS {
        cmd.env(var, "/tmp/CresoEdit.AppImage");
    }
    cmd.env("CRESO_KEEP", "ok");

    let stdout =
        run_stdout_with_timeout(&mut cmd, Duration::from_secs(45)).ok_or("probe command failed")?;
    for var in creso_core::child_env::APPIMAGE_VARS {
        let expected = format!("{var}=__UNSET__");
        assert!(
            stdout.lines().any(|line| line == expected),
            "expected `{expected}` in probe output:\n{stdout}"
        );
    }
    assert!(stdout.lines().any(|line| line == "CRESO_KEEP=ok"));
    Ok(())
}

#[test]
fn run_stdout_with_timeout_returns_promptly_when_helper_inherits_stdout()
-> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let pid_file = dir.path().join("helper.pid");
    let helper_guard = HelperPidGuard::new(pid_file.clone());

    let mut cmd = Command::new("/bin/sh");
    cmd.args([
        "-c",
        "printf '{\"status\":\"ok\"}\\n'; sleep 60 & printf '%s\\n' \"$!\" > \"$HELPER_PID_FILE\"; exit 0",
    ]);
    cmd.env("HELPER_PID_FILE", &pid_file);

    let started = Instant::now();
    let stdout = run_stdout_with_timeout(&mut cmd, Duration::from_secs(45))
        .ok_or("expected stdout despite helper retaining pipe")?;

    assert_eq!(stdout.trim(), r#"{"status":"ok"}"#);
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "probe waited on inherited stdout helper: {:?}",
        started.elapsed()
    );
    let pids = helper_guard.helper_pids();
    assert_eq!(pids.len(), 1, "expected helper pid to be recorded");
    assert!(
        pids.first()
            .is_some_and(|&pid| test_kill_process(pid).is_ok()),
        "expected helper to still be alive when run_stdout_with_timeout returned"
    );
    Ok(())
}

#[test]
fn run_stdout_with_timeout_times_out_even_when_helper_inherits_stdout() -> Result<(), Box<dyn Error>>
{
    let dir = tempfile::tempdir()?;
    let pid_file = dir.path().join("helper.pid");
    let _helper_guard = HelperPidGuard::new(pid_file.clone());

    let mut cmd = Command::new("/bin/sh");
    cmd.args([
        "-c",
        "sleep 60 & printf '%s\\n' \"$!\" > \"$HELPER_PID_FILE\"; exec sleep 60",
    ]);
    cmd.env("HELPER_PID_FILE", &pid_file);

    let started = Instant::now();
    let stdout = run_stdout_with_timeout(&mut cmd, Duration::from_millis(200));

    assert!(
        stdout.is_none(),
        "expected timed-out command to return None"
    );
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "timeout was blocked by inherited stdout helper: {:?}",
        started.elapsed()
    );
    Ok(())
}

#[test]
fn run_stdout_with_timeout_nonzero_exit_does_not_wait_for_helper() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let pid_file = dir.path().join("helper.pid");
    let _helper_guard = HelperPidGuard::new(pid_file.clone());

    let mut cmd = Command::new("/bin/sh");
    cmd.args([
        "-c",
        "printf 'partial\\n'; sleep 60 & printf '%s\\n' \"$!\" > \"$HELPER_PID_FILE\"; exit 1",
    ]);
    cmd.env("HELPER_PID_FILE", &pid_file);

    let started = Instant::now();
    let stdout = run_stdout_with_timeout(&mut cmd, Duration::from_secs(45));

    assert!(stdout.is_none());
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "failed command waited on inherited stdout helper: {:?}",
        started.elapsed()
    );
    Ok(())
}

#[test]
fn collect_stdout_threaded_bounds_drain_when_helper_inherits_stdout() -> Result<(), Box<dyn Error>>
{
    let dir = tempfile::tempdir()?;
    let pid_file = dir.path().join("helper.pid");
    let helper_guard = HelperPidGuard::new(pid_file.clone());

    let mut cmd = Command::new("/bin/sh");
    cmd.args([
        "-c",
        "printf 'fallback-ok\\n'; sleep 60 & printf '%s\\n' \"$!\" > \"$HELPER_PID_FILE\"; exit 0",
    ])
    .env("HELPER_PID_FILE", &pid_file)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let mut child = cmd.spawn()?;
    let stdout = child.stdout.take().ok_or("missing child stdout")?;
    let started = Instant::now();
    let timeout = Duration::from_secs(45);
    let output = collect_stdout_threaded(&mut child, stdout, timeout, started + timeout)
        .ok_or("expected fallback collector to return stdout")?;

    assert_eq!(output.trim(), "fallback-ok");
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "fallback collector waited on inherited stdout helper: {:?}",
        started.elapsed()
    );
    let pids = helper_guard.helper_pids();
    assert_eq!(pids.len(), 1);
    assert!(
        pids.first()
            .is_some_and(|&pid| test_kill_process(pid).is_ok()),
        "expected helper to still be alive when fallback collector returned"
    );
    Ok(())
}

#[test]
fn run_stdout_with_timeout_reads_output_larger_than_pipe_buffer() -> Result<(), Box<dyn Error>> {
    let mut cmd = Command::new("/bin/sh");
    cmd.args([
        "-c",
        "awk 'BEGIN { for (i = 0; i < 6000; i++) printf \"line-%05d-0123456789abcdef\\n\", i }'",
    ]);

    let started = Instant::now();
    let output = run_stdout_with_timeout(&mut cmd, Duration::from_secs(45))
        .ok_or("expected large output command to succeed")?;

    assert!(
        started.elapsed() < Duration::from_secs(30),
        "large output command took {:?}",
        started.elapsed()
    );
    assert_eq!(output.lines().count(), 6000);
    assert_eq!(output.lines().last(), Some("line-05999-0123456789abcdef"));
    Ok(())
}
