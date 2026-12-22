use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::*;

fn args(list: &[&str]) -> Vec<OsString> {
    list.iter().map(OsString::from).collect()
}

#[test]
fn parses_lock_and_command() -> Result<(), Box<dyn Error>> {
    let (lock, command) = parse_args(args(&["/tmp/x.lock", "--", "make", "-j", "--", "a"]))?;
    assert_eq!(lock, Path::new("/tmp/x.lock"));
    assert_eq!(command, args(&["make", "-j", "--", "a"]));
    Ok(())
}

#[test]
fn rejects_missing_separator_or_command() {
    for bad in [
        &[][..],
        &["/tmp/x.lock"][..],
        &["/tmp/x.lock", "make"][..],
        &["/tmp/x.lock", "--"][..],
    ] {
        assert!(
            matches!(parse_args(args(bad)), Err(GateError::Usage)),
            "{bad:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn script_quotes_paths_with_spaces_and_quotes() {
    let text = script_text(
        Path::new("/Apps/Creso Edit.app/cresoedit"),
        Path::new("/Users/o'neil/Application Support/pilot/checks.lock"),
    );
    assert!(text.starts_with("#!/bin/sh\n"));
    assert!(text.contains(
        "exec '/Apps/Creso Edit.app/cresoedit' --pilot-gate '/Users/o'\\''neil/Application Support/pilot/checks.lock' -- \"$@\"\n"
    ));
}

#[test]
fn install_writes_an_executable_script_once() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let pilot = dir.path().join("pilot");
    let path = install_script(&pilot, Path::new("/bin/cresoedit"))?;
    assert_eq!(path, script_path(&pilot));
    assert_eq!(
        fs::read_to_string(&path)?,
        script_text(Path::new("/bin/cresoedit"), &lock_path(&pilot))
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o755);
    }
    let modified = fs::metadata(&path)?.modified()?;
    install_script(&pilot, Path::new("/bin/cresoedit"))?;
    assert_eq!(fs::metadata(&path)?.modified()?, modified);
    install_script(&pilot, Path::new("/opt/cresoedit"))?;
    #[cfg(windows)]
    {
        assert!(path.ends_with("creso-pilot-gate.cmd"));
        assert!(
            fs::read_to_string(&path)?
                .contains(r#""%CRESO_PILOT_EXE%" --pilot-gate "%~dp0checks.lock" -- %*"#)
        );
    }
    #[cfg(unix)]
    assert!(fs::read_to_string(&path)?.contains("'/opt/cresoedit'"));
    Ok(())
}

#[test]
fn gate_note_only_when_on() {
    assert_eq!(with_gate_note(String::from("Do it."), false), "Do it.");
    assert_eq!(with_gate_note(String::new(), true), "");
    let on = with_gate_note(String::from("Do it."), true);
    assert!(on.starts_with("Do it.\n\n"));
    #[cfg(windows)]
    assert!(on.contains("& $env:CRESO_PILOT_GATE"));
    #[cfg(unix)]
    assert!(on.contains("\"$CRESO_PILOT_GATE\""));
}

fn exit_command(code: &str) -> Vec<OsString> {
    if cfg!(windows) {
        args(&["cmd.exe", "/D", "/C", "exit", "/b", code])
    } else {
        args(&["sh", "-c", &format!("exit {code}")])
    }
}

#[test]
fn returns_the_command_exit_code() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let lock = dir.path().join("checks.lock");
    let mut waited = false;
    let code = run_gated(&lock, &exit_command("3"), false, |_| {
        waited = true;
    })?;
    assert_eq!(code, 3);
    assert!(!waited);
    let missing = run_gated(&lock, &args(&["/no/such/program"]), false, |_| {});
    assert!(matches!(missing, Err(GateError::Spawn { .. })));
    Ok(())
}

#[cfg(windows)]
#[test]
fn starts_batch_files_without_their_extension() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let tools = dir.path().join("my tools");
    fs::create_dir_all(&tools)?;
    fs::write(tools.join("build"), "#!/bin/sh\nexit 9\n")?;
    fs::write(
        tools.join("build.cmd"),
        "@echo off\r\nif not \"%~1\"==\"a b\" exit /b 1\r\nexit /b 5\r\n",
    )?;
    let command = [tools.join("build").into_os_string(), OsString::from("a b")];
    let code = run_gated(&dir.path().join("checks.lock"), &command, false, |_| {})?;
    assert_eq!(code, 5);
    Ok(())
}

#[test]
fn waits_while_another_holder_has_the_lock() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let lock = dir.path().join("checks.lock");
    let holder: File = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock)?;
    fs::write(&lock, "Pilot slot 2 (/work)")?;
    holder.lock()?;
    let (tx, rx) = mpsc::channel();
    let gated = thread::spawn(move || {
        run_gated(&lock, &exit_command("0"), false, |who| {
            let _ = tx.send(who.to_owned());
        })
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(30))?,
        if cfg!(windows) {
            ""
        } else {
            "Pilot slot 2 (/work)"
        }
    );
    assert!(!gated.is_finished());
    drop(holder);
    let code = gated.join().map_err(|_| "gate thread panicked")??;
    assert_eq!(code, 0);
    Ok(())
}

#[test]
fn held_gate_runs_without_waiting() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let lock = dir.path().join("checks.lock");
    let holder = File::create(&lock)?;
    holder.lock()?;
    let code = run_gated(&lock, &exit_command("0"), true, |_| {})?;
    assert_eq!(code, 0);
    Ok(())
}

#[test]
fn the_gate_prefers_the_console_copy_of_the_windows_package() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let app = dir.path().join("CresoEdit ü");
    fs::create_dir_all(app.join("bin"))?;
    let exe = app.join("cresoedit.exe");
    fs::write(&exe, b"")?;
    // Without the copy (a development build) the gate is the running binary.
    assert_eq!(console_exe(&exe), exe);

    fs::write(app.join("bin").join("cresoedit.exe"), b"")?;
    let expected = if cfg!(windows) {
        app.join("bin").join("cresoedit.exe")
    } else {
        exe.clone()
    };
    assert_eq!(console_exe(&exe), expected);
    Ok(())
}
