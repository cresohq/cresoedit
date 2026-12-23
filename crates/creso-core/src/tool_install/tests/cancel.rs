//! Cancelling a running install stops the installer and the processes it started.

use std::error::Error;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::formatter::install::install_spec;

use super::super::{InstallCancel, InstallError, Installer, RunningInstall};
use super::{run_install, run_installer, script};

/// The cancel tests install with Homebrew through [`run_install`], which allows one Homebrew
/// install per process at a time; `cargo test` runs tests as threads of one process.
static HOMEBREW: Mutex<()> = Mutex::new(());

/// Whether process `pid` still exists (a zombie counts until it is reaped).
fn alive(pid: &str) -> Result<bool, Box<dyn Error>> {
    Ok(Command::new("/bin/sh")
        .args(["-c", r#"kill -0 "$1" 2>/dev/null"#, "sh", pid])
        .status()?
        .success())
}

/// Waits up to two seconds for process `pid` to be gone.
fn gone(pid: &str) -> Result<bool, Box<dyn Error>> {
    let deadline = Instant::now() + Duration::from_secs(2);
    while alive(pid)? {
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(true)
}

/// Waits up to five seconds for `path` to hold a line, the pid a fake installer wrote.
fn read_pid(path: &Path) -> Result<String, Box<dyn Error>> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && text.ends_with('\n')
        {
            return Ok(text.trim().to_owned());
        }
        if Instant::now() >= deadline {
            return Err(format!("no pid in {}", path.display()).into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// What [`cancel_running`] saw: the install's result, how long the cancel took, and the pid
/// of the helper the installer started.
struct Cancelled {
    result: Result<(), InstallError>,
    took: Duration,
    helper: String,
}

/// Starts a fake installer that leaves a helper in its process group and records the helper's
/// pid; cancels it once the helper runs.
fn cancel_running(body: &str, tool: &str) -> Result<Cancelled, Box<dyn Error>> {
    let _homebrew = HOMEBREW.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir()?;
    let pid_file = dir.path().join("helper.pid");
    let body = body.replace("PIDFILE", &pid_file.to_string_lossy());
    let installer = script(dir.path(), &body)?;
    let spec = install_spec(tool).ok_or("unknown tool")?;
    let cancel = InstallCancel::new();
    let worker = {
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            run_install(spec, &installer, None, Duration::from_secs(60), &cancel)
        })
    };
    let helper = read_pid(&pid_file);
    if helper.is_err() {
        // Do not leave the fake installer running.
        cancel.cancel();
    }
    let helper = helper?;
    assert!(alive(&helper)?, "the helper should run before the cancel");
    let start = Instant::now();
    cancel.cancel();
    let result = worker.join().map_err(|_| "install thread panicked")?;
    Ok(Cancelled {
        result,
        took: start.elapsed(),
        helper,
    })
}

#[test]
fn cancel_stops_the_installer_and_its_helpers_and_frees_the_installer() -> Result<(), Box<dyn Error>>
{
    let Cancelled {
        result,
        took,
        helper,
    } = cancel_running(
        "sleep 30 & echo $! > PIDFILE.tmp && mv PIDFILE.tmp PIDFILE; wait",
        "prettier",
    )?;
    assert!(matches!(result, Err(InstallError::Cancelled)), "{result:?}");
    assert!(took < Duration::from_secs(2), "cancel took {took:?}");
    assert!(gone(&helper)?, "the installer's helper kept running");
    // The installer is free again for the next install.
    assert!(RunningInstall::start(Installer::Homebrew).is_some());
    Ok(())
}

#[test]
fn an_installer_that_ignores_the_stop_request_is_killed() -> Result<(), Box<dyn Error>> {
    let Cancelled {
        result,
        took,
        helper,
    } = cancel_running(
        "trap '' TERM; sleep 30 & echo $! > PIDFILE.tmp && mv PIDFILE.tmp PIDFILE; \
         while :; do sleep 1; done",
        "clang-format",
    )?;
    assert!(matches!(result, Err(InstallError::Cancelled)), "{result:?}");
    assert!(took < Duration::from_secs(10), "cancel took {took:?}");
    assert!(gone(&helper)?, "the installer's helper kept running");
    Ok(())
}

#[test]
fn a_cancelled_install_does_not_start_the_installer() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let marker = dir.path().join("started");
    let installer = script(dir.path(), &format!("touch '{}'", marker.display()))?;
    let spec = install_spec("ruff").ok_or("ruff")?;
    let cancel = InstallCancel::new();
    cancel.cancel();
    let result = run_installer(spec, &installer, None, Duration::from_secs(10), &cancel);
    assert!(matches!(result, Err(InstallError::Cancelled)), "{result:?}");
    assert!(!marker.exists());
    Ok(())
}
