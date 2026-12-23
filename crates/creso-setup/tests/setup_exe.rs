//! The real `cresoedit-setup.exe` with a small package appended: install, upgrade, a blocked
//! upgrade, and uninstall in a sandbox folder (registry file, Start menu, install folder inside).
#![cfg(windows)]

use std::error::Error;
use std::fs;
use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use zip::write::SimpleFileOptions;

type TestResult = Result<(), Box<dyn Error>>;

/// The setup program with a package of fake app files appended, as `package-windows.sh` builds it.
fn setup_exe(dir: &Path) -> Result<PathBuf, Box<dyn Error>> {
    setup_exe_with_app(dir, b"app")
}

/// Like [`setup_exe`], with `app` as the bytes of `CresoEdit/cresoedit.exe`.
fn setup_exe_with_app(dir: &Path, app: &[u8]) -> Result<PathBuf, Box<dyn Error>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in [
        ("CresoEdit/cresoedit.exe", app),
        ("CresoEdit/bin/cresoedit.exe", b"cli".as_slice()),
        ("CresoEdit/addons/creso.color-picker.zip", b"addon"),
        ("CresoEdit/LICENSE.txt", b"GPL"),
    ] {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(bytes)?;
    }
    let archive = zip.finish()?.into_inner();
    let program = fs::read(env!("CARGO_BIN_EXE_cresoedit-setup"))?;
    let path = dir.join("cresoedit-setup.exe");
    fs::write(&path, [program.as_slice(), &archive].concat())?;
    Ok(path)
}

/// Runs `exe` with `args`; returns the exit status and everything it printed.
fn run(exe: &Path, args: &[&str], sandbox: &Path) -> Result<(bool, String), Box<dyn Error>> {
    let output = Command::new(exe)
        .args(args)
        .arg("--sandbox")
        .arg(sandbox)
        .output()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok((output.status.success(), text))
}

fn wait_until_gone(path: &Path) -> bool {
    let start = Instant::now();
    while path.exists() && start.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(200));
    }
    !path.exists()
}

#[test]
fn install_upgrade_and_uninstall_in_a_sandbox() -> TestResult {
    let temp = tempfile::tempdir()?;
    let sandbox = temp.path().join("Sandbox Ü");
    let setup = setup_exe(temp.path())?;
    let dir = sandbox.join(r"LocalAppData\Programs\CresoEdit");

    let (ok, out) = run(&setup, &["install", "--quiet", "--path"], &sandbox)?;
    assert!(ok, "{out}");
    assert_eq!(fs::read_to_string(dir.join("bin/cresoedit.exe"))?, "cli");
    assert_eq!(
        fs::metadata(dir.join("uninstall.exe"))?.len(),
        fs::metadata(env!("CARGO_BIN_EXE_cresoedit-setup"))?.len(),
        "the uninstaller is the setup program without the package"
    );
    assert!(sandbox.join(r"StartMenu\CresoEdit.lnk").is_file());
    let registry = fs::read_to_string(sandbox.join("registry.json"))?;
    assert!(registry.contains(r"CresoEdit\\bin"), "{registry}");
    assert!(
        !registry.contains("classes"),
        "Explorer entries stay off: {registry}"
    );

    // Upgrade with a file the user added, and while a program file is held open.
    fs::write(dir.join("addons/mine.zip"), "user")?;
    let held = fs::File::open(dir.join("cresoedit.exe"))?;
    let (ok, out) = run(&setup, &["install", "--quiet"], &sandbox)?;
    assert!(!ok && out.contains("Close it and try again"), "{out}");
    drop(held);
    let (ok, out) = run(&setup, &["install", "--quiet"], &sandbox)?;
    assert!(ok, "{out}");
    assert_eq!(fs::read_to_string(dir.join("addons/mine.zip"))?, "user");
    assert_eq!(
        fs::read_dir(sandbox.join(r"LocalAppData\Programs"))?.count(),
        1
    );

    let (ok, out) = run(
        &dir.join("uninstall.exe"),
        &["uninstall", "--quiet"],
        &sandbox,
    )?;
    assert!(ok, "{out}");
    assert!(
        wait_until_gone(&dir.join("uninstall.exe")),
        "the uninstaller removes itself"
    );
    assert!(!dir.join("cresoedit.exe").exists() && !dir.join("install.json").exists());
    assert_eq!(fs::read_to_string(dir.join("addons/mine.zip"))?, "user");
    assert!(!sandbox.join(r"StartMenu\CresoEdit.lnk").exists());
    let registry = fs::read_to_string(sandbox.join("registry.json"))?;
    assert!(!registry.to_lowercase().contains("cresoedit"), "{registry}");
    Ok(())
}

#[test]
fn a_running_program_from_the_install_blocks_the_upgrade() -> TestResult {
    // A real running image: the package's app is Windows' own ping, started from the install.
    let system = std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?;
    let ping = fs::read(Path::new(&system).join(r"System32\PING.EXE"))?;
    let temp = tempfile::tempdir()?;
    let sandbox = temp.path().join("sandbox");
    let setup = setup_exe_with_app(temp.path(), &ping)?;
    let dir = sandbox.join(r"LocalAppData\Programs\CresoEdit");
    let (ok, out) = run(&setup, &["install", "--quiet"], &sandbox)?;
    assert!(ok, "{out}");
    let mut running = Command::new(dir.join("cresoedit.exe"))
        .args(["-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()?;
    let blocked = run(&setup, &["install", "--quiet"], &sandbox);
    let uninstall = run(
        &dir.join("uninstall.exe"),
        &["uninstall", "--quiet"],
        &sandbox,
    );
    running.kill()?;
    running.wait()?;
    let (ok, out) = blocked?;
    assert!(!ok && out.contains("is running"), "{out}");
    let (ok, out) = uninstall?;
    assert!(!ok && out.contains("is running"), "{out}");
    assert!(dir.join("install.json").is_file() && dir.join("cresoedit.exe").is_file());
    assert_eq!(
        fs::read_dir(sandbox.join(r"LocalAppData\Programs"))?.count(),
        1
    );
    let (ok, out) = run(&setup, &["install", "--quiet"], &sandbox)?;
    assert!(ok, "after the program exits the upgrade works: {out}");
    Ok(())
}

#[test]
fn an_update_waits_for_the_running_app_then_installs_restarts_and_reports() -> TestResult {
    // The package's app is Windows' own ping: a real program that runs for a few seconds from
    // the install, as CresoEdit does while it quits, and that the restart can start again.
    let system = std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?;
    let ping = fs::read(Path::new(&system).join(r"System32\PING.EXE"))?;
    let temp = tempfile::tempdir()?;
    let sandbox = temp.path().join("sandbox ü");
    let setup = setup_exe_with_app(temp.path(), &ping)?;
    let dir = sandbox.join(r"LocalAppData\Programs\CresoEdit");
    let result = temp.path().join(r"state ü\update-result.json");
    let result_arg = result.to_string_lossy().into_owned();

    // Update mode never installs fresh.
    let (ok, out) = run(
        &setup,
        &["install", "--update", "--result", &result_arg],
        &sandbox,
    )?;
    assert!(!ok, "{out}");
    assert!(!dir.exists());
    let report = fs::read_to_string(&result)?;
    assert!(
        report.contains(r#""ok":false"#) && report.contains("has not installed"),
        "{report}"
    );

    let (ok, out) = run(&setup, &["install", "--quiet"], &sandbox)?;
    assert!(ok, "{out}");
    let mut running = Command::new(dir.join("cresoedit.exe"))
        .args(["-n", "4", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()?;
    let started = Instant::now();
    let updated = run(
        &setup,
        &["install", "--update", "--restart", "--result", &result_arg],
        &sandbox,
    );
    let waited = started.elapsed();
    let _ = running.kill();
    running.wait()?;
    let (ok, out) = updated?;
    assert!(ok, "{out}");
    assert!(out.is_empty(), "update mode is quiet: {out}");
    assert!(
        waited >= Duration::from_secs(1),
        "it waited for the app: {waited:?}"
    );
    let report = fs::read_to_string(&result)?;
    assert!(
        report.contains(r#""ok":true"#) && report.contains(r#""restarted":true"#),
        "{report}"
    );
    assert!(dir.join("install.json").is_file());
    Ok(())
}

/// Without `--quiet` setup asks both questions, Enter says yes on a new install, and CresoEdit
/// starts from the sandbox. The package's app is `ping` (it exits at once without arguments), or
/// no program at all.
#[test]
fn enter_turns_both_integrations_on_and_starts_the_app() -> TestResult {
    let system = std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?;
    let ping = fs::read(Path::new(&system).join(r"System32\PING.EXE"))?;
    let temp = tempfile::tempdir()?;
    let setup = setup_exe_with_app(temp.path(), &ping)?;
    let answer = |setup: &Path, sandbox: &Path, text: &str| -> Result<_, Box<dyn Error>> {
        let mut child = Command::new(setup)
            .args(["install", "--sandbox"])
            .arg(sandbox)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes())?;
        }
        let output = child.wait_with_output()?;
        let text = [output.stdout, output.stderr].concat();
        Ok((
            output.status.success(),
            String::from_utf8_lossy(&text).into_owned(),
        ))
    };
    let choices = |sandbox: &Path| -> Result<(bool, bool), Box<dyn Error>> {
        let dir = sandbox.join(r"LocalAppData\Programs\CresoEdit");
        let record: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("install.json"))?)?;
        Ok((record["explorer"] == true, record["path"] == true))
    };

    let sandbox = temp.path().join("yes");
    let (ok, out) = answer(&setup, &sandbox, "\n\n")?;
    assert!(ok && out.matches("[Y/n]").count() == 2, "{out}");
    assert!(!out.contains("Could not start"), "{out}");
    assert_eq!(choices(&sandbox)?, (true, true));

    let sandbox = temp.path().join("no");
    let (ok, out) = answer(&setup, &sandbox, "n\nno\n")?;
    assert!(ok, "{out}");
    assert_eq!(choices(&sandbox)?, (false, false));
    let (ok, out) = answer(&setup, &sandbox, "\n\n")?;
    assert!(ok && out.matches("[y/N]").count() == 2, "{out}");
    assert_eq!(choices(&sandbox)?, (false, false));

    // A start that fails is a warning: the install itself worked.
    let broken = setup_exe_with_app(temp.path(), b"not a program")?;
    let (ok, out) = answer(&broken, &temp.path().join("broken"), "\n\n")?;
    assert!(ok && out.contains("Could not start"), "{out}");
    let quiet = run(&broken, &["install", "--quiet"], &temp.path().join("quiet"))?;
    assert_eq!(quiet, (true, String::new()), "--quiet starts nothing");
    let launched = run(
        &broken,
        &["install", "--quiet", "--launch"],
        &temp.path().join("launched"),
    )?;
    assert!(launched.0 && launched.1.contains("Could not start"));
    Ok(())
}

#[test]
fn a_setup_program_without_package_installs_nothing() -> TestResult {
    let temp = tempfile::tempdir()?;
    let sandbox = temp.path().join("sandbox");
    let (ok, out) = run(
        Path::new(env!("CARGO_BIN_EXE_cresoedit-setup")),
        &["install", "--quiet"],
        &sandbox,
    )?;
    assert!(!ok && out.contains("damaged"), "{out}");
    assert!(!sandbox.join(r"LocalAppData\Programs\CresoEdit").exists());
    Ok(())
}

/// Windows Settings starts `uninstall --pause`: the console waits for Enter after the removal,
/// and the uninstaller must still delete itself afterwards, or the leftover folder (without an
/// install record) blocks the next install.
#[test]
fn an_uninstall_that_waits_for_enter_still_removes_itself() -> TestResult {
    let temp = tempfile::tempdir()?;
    let sandbox = temp.path().join("Sandbox (paused) Ü");
    let setup = setup_exe(temp.path())?;
    let dir = sandbox.join(r"LocalAppData\Programs\CresoEdit");
    let (ok, out) = run(&setup, &["install", "--quiet"], &sandbox)?;
    assert!(ok, "{out}");

    let mut uninstall = Command::new(dir.join("uninstall.exe"))
        .args(["uninstall", "--pause", "--sandbox"])
        .arg(&sandbox)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    // Longer than any fixed delay a cleanup could have guessed.
    std::thread::sleep(Duration::from_secs(4));
    if let Some(stdin) = uninstall.stdin.as_mut() {
        stdin.write_all(b"\n")?;
    }
    assert!(uninstall.wait()?.success());
    assert!(
        wait_until_gone(&dir),
        "the uninstaller and its folder are removed after the pause"
    );

    let (ok, out) = run(&setup, &["install", "--quiet"], &sandbox)?;
    assert!(ok, "a new install after the uninstall: {out}");
    Ok(())
}
