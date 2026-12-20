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
