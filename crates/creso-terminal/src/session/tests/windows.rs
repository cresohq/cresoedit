use super::{CommandSpec, TerminalSession, screen_text, wait_until, wait_until_ended};
use std::error::Error;

#[test]
fn native_shells_run_tasks_in_verbatim_directories() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let cwd = dir.path().join("café data");
    std::fs::create_dir(&cwd)?;
    let cwd = cwd.canonicalize()?;
    for (shell, command) in [
        (
            "cmd.exe",
            r#"echo "%PROBE%" > "task result.txt" && exit /b 7"#,
        ),
        (
            "powershell.exe",
            r#"Set-Content -LiteralPath "task result.txt" -Value "$env:PROBE"; exit 7"#,
        ),
    ] {
        let spec = CommandSpec {
            command: command.into(),
            env: vec![("PROBE".into(), "two words".into())],
        };
        let session = TerminalSession::spawn_task_in_shell(Some(&cwd), 24, 100, &spec, shell, 200)?;
        assert!(wait_until_ended(&session));
        assert_eq!(
            session.exit_status().map(|s| s.code),
            Some(7),
            "{shell}: {}",
            screen_text(&session)
        );
        let result = cwd.join("task result.txt");
        assert_eq!(
            std::fs::read_to_string(&result)?.trim().trim_matches('"'),
            "two words"
        );
        std::fs::remove_file(result)?;
        assert!(screen_text(&session).contains("[Task exited with code 7]"));
        session.resize(20, 60)?;
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(screen_text(&session).contains("[Task exited with code 7]"));
    }
    Ok(())
}

#[test]
fn interactive_shells_expand_environment() -> Result<(), Box<dyn Error>> {
    for (shell, command) in [
        ("cmd.exe", "echo result=%PROBE%\r"),
        ("powershell.exe", "echo result=$env:PROBE\r"),
    ] {
        let session = TerminalSession::spawn_shell(
            None,
            24,
            100,
            &[("PROBE".into(), "ready".into())],
            shell,
            200,
        )?;
        session.write_str(command)?;
        assert!(
            wait_until(|| screen_text(&session).contains("result=ready")),
            "{shell}: {}",
            screen_text(&session)
        );
    }
    Ok(())
}

#[test]
fn cmd_refuses_a_share_instead_of_running_in_windows() -> Result<(), Box<dyn Error>> {
    let share = std::path::Path::new(r"\\server\share\project");
    let cmd = portable_pty::CommandBuilder::new(r"C:\Windows\System32\CMD.EXE");
    assert!(super::windows_working_directory(&cmd, share).is_err());
    let ps = portable_pty::CommandBuilder::new("powershell.exe");
    assert_eq!(super::windows_working_directory(&ps, share)?, share);
    Ok(())
}

/// Whether the process `pid` still runs (asked through `tasklist`).
fn process_runs(pid: u32) -> Result<bool, Box<dyn Error>> {
    let out = std::process::Command::new("tasklist")
        .args(["/NH", "/FO", "CSV", "/FI", &format!("PID eq {pid}")])
        .output()?;
    Ok(String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\"")))
}

#[test]
fn unicode_text_reaches_the_screen_from_tasks_and_typed_input() -> Result<(), Box<dyn Error>> {
    for (shell, command) in [
        ("cmd.exe", "echo grüße 日本 ✓"),
        ("powershell.exe", "Write-Output 'grüße 日本 ✓'"),
    ] {
        let spec = CommandSpec {
            command: command.into(),
            env: Vec::new(),
        };
        let session = TerminalSession::spawn_task_in_shell(None, 24, 100, &spec, shell, 200)?;
        assert!(wait_until_ended(&session));
        assert!(
            screen_text(&session).contains("grüße 日本 ✓"),
            "{shell}: {}",
            screen_text(&session)
        );
    }
    let session = TerminalSession::spawn_shell(None, 24, 100, &[], "cmd.exe", 200)?;
    session.write_str("echo getippt=äöü日本\r")?;
    assert!(
        wait_until(|| screen_text(&session).contains("getippt=äöü日本\n")
            || screen_text(&session)
                .lines()
                .filter(|l| l.contains("getippt=äöü日本"))
                .count()
                >= 2),
        "{}",
        screen_text(&session)
    );
    Ok(())
}

#[test]
fn a_shell_path_with_spaces_starts_and_a_missing_one_is_named() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let folder = dir.path().join("Shell Ordner ü");
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let made = std::process::Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(&folder)
        .arg(std::path::Path::new(&system).join("System32"))
        .output()?;
    assert!(made.status.success(), "{made:?}");
    let shell = folder.join("cmd.exe");
    let spec = CommandSpec {
        command: r#"echo "zwei Wörter" & exit /b 4"#.into(),
        env: Vec::new(),
    };
    let shell_text = shell.to_string_lossy();
    let session = TerminalSession::spawn_task_in_shell(None, 24, 100, &spec, &shell_text, 200)?;
    assert!(wait_until_ended(&session));
    assert_eq!(session.exit_status().map(|s| s.code), Some(4));
    assert!(
        screen_text(&session).contains("\"zwei Wörter\""),
        "{}",
        screen_text(&session)
    );
    drop(session);
    std::fs::remove_dir(&folder)?;

    let missing = dir.path().join("fehlt nicht da.exe");
    let missing_text = missing.to_string_lossy();
    let err = TerminalSession::spawn_shell(None, 24, 100, &[], &missing_text, 200)
        .err()
        .ok_or("a missing shell started")?;
    assert_eq!(
        err.to_string(),
        format!(
            "failed to spawn shell: could not start {missing_text}: The system cannot find the \
             file specified. (os error 2)"
        )
    );
    Ok(())
}

#[test]
#[ignore = "needs a parent that does not ignore Ctrl+C (agent and CI process trees can pass that \
            flag down); passes when started from Explorer or a normal console"]
fn ctrl_c_stops_the_running_program_but_keeps_the_shell() -> Result<(), Box<dyn Error>> {
    let session = TerminalSession::spawn_shell(None, 24, 100, &[], "cmd.exe", 200)?;
    session.write_str("ping -t 127.0.0.1\r")?;
    assert!(wait_until(|| screen_text(&session)
        .contains("Reply from 127.0.0.1")
        || screen_text(&session).contains("127.0.0.1:")));
    session.write_bytes(b"\x03")?;
    session.write_str("echo nach=strg-c\r")?;
    assert!(
        wait_until(|| screen_text(&session).contains("nach=strg-c\n")
            || screen_text(&session).matches("nach=strg-c").count() >= 2),
        "{}",
        screen_text(&session)
    );
    assert!(session.is_alive());
    Ok(())
}

#[test]
fn the_screen_follows_a_resize() -> Result<(), Box<dyn Error>> {
    let session = TerminalSession::spawn_shell(None, 24, 100, &[], "powershell.exe", 200)?;
    session.resize(30, 123)?;
    session.write_str("Write-Output \"cols=$($Host.UI.RawUI.WindowSize.Width)\"\r")?;
    assert!(
        wait_until(|| screen_text(&session).contains("cols=123")),
        "{}",
        screen_text(&session)
    );
    Ok(())
}

#[test]
fn closing_a_terminal_stops_the_program_it_started() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let pid_file = dir.path().join("pid.txt");
    let session = TerminalSession::spawn_shell(Some(dir.path()), 24, 120, &[], "cmd.exe", 200)?;
    session.write_str(
        "powershell -NoProfile -Command \"$PID | Set-Content pid.txt; Start-Sleep 120\"\r",
    )?;
    assert!(
        wait_until(|| std::fs::read_to_string(&pid_file).is_ok_and(|t| !t.trim().is_empty())),
        "{}",
        screen_text(&session)
    );
    let pid: u32 = std::fs::read_to_string(&pid_file)?.trim().parse()?;
    assert!(process_runs(pid)?);
    drop(session);
    let mut stopped = false;
    for _ in 0..40 {
        if !process_runs(pid)? {
            stopped = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    if !stopped {
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output();
    }
    assert!(
        stopped,
        "the program started in the closed terminal still runs"
    );
    Ok(())
}

#[test]
fn start_failures_keep_only_the_reason() {
    let raw = "CreateProcessW `\"\\\"C:\\\\x y.exe\\\"\\0\"` in cwd `Some(\"C:\\\\\\0\")` failed: Access is denied. (os error 5)";
    assert_eq!(
        super::spawn_failure(r"C:\x y.exe", raw),
        r"could not start C:\x y.exe: Access is denied. (os error 5)"
    );
    assert_eq!(super::spawn_failure("sh", "other error"), "other error");
}
