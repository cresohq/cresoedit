use std::ffi::OsStr;
use std::time::{Duration, Instant};

use super::*;
#[cfg(windows)]
mod windows;
use crate::CommandSpec;

/// Longest wait for a shell or command in these tests. They return as soon as the output
/// arrives; the margin only matters on a heavily loaded machine (parallel builds and tests),
/// where a login shell can take many seconds to start.
const LOAD_TOLERANT_WAIT: Duration = Duration::from_secs(30);

const HISTORY: usize = creso_core::config::TerminalSettings::DEFAULT_SCROLLBACK;

/// Runs `spec` with the shell and history a user without settings has.
fn spawn_command(
    cwd: Option<&Path>,
    rows: u16,
    cols: u16,
    spec: &CommandSpec,
) -> Result<TerminalSession, TerminalError> {
    TerminalSession::spawn_task_in_shell(cwd, rows, cols, spec, "", HISTORY)
}

#[test]
fn live_pty_session_smoke_test() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = std::env::temp_dir();
    let session = match TerminalSession::spawn(Some(&temp_dir), 24, 80) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            // Restricted CI sandboxes may disallow PTY device creation; skip gracefully.
            debug!(%reason, "skipping live PTY smoke test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };

    assert!(session.revision() >= 1);
    assert_eq!(session.cwd(), Some(temp_dir.as_path()));
    assert!(format!("{session:?}").contains("TerminalSession"));

    session.resize(28, 90)?;
    let resized = session.snapshot();
    assert_eq!(resized.num_rows, 28);
    assert_eq!(resized.num_cols, 90);

    #[cfg(windows)]
    session.write_str("echo CRESO_PTY_OK\r")?;
    #[cfg(unix)]
    session.write_str("printf 'CRESO_PTY_OK\\n'\r")?;

    let deadline = Instant::now() + LOAD_TOLERANT_WAIT;
    let mut saw_marker = false;
    while Instant::now() < deadline {
        let snap = session.snapshot();
        let full_text: String = snap
            .rows
            .iter()
            .flat_map(|row| row.spans.iter().map(|span| span.text.as_str()))
            .collect();
        if full_text.contains("CRESO_PTY_OK") {
            saw_marker = true;
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }

    assert!(saw_marker, "expected PTY output to contain CRESO_PTY_OK");

    session.scroll_by(5);
    session.scroll_to_bottom();
    assert_eq!(session.snapshot().scrollback_offset, 0);

    session.clear();
    drop(session);
    Ok(())
}

#[test]
fn dropping_a_live_session_does_not_wait_for_the_shell() -> Result<(), Box<dyn std::error::Error>> {
    let session = match TerminalSession::spawn(None, 24, 80) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            debug!(%reason, "skipping PTY drop test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };
    let started = Instant::now();
    drop(session);
    // An inline `portable-pty` kill sleeps at least 50 ms before re-checking the child.
    assert!(started.elapsed() < Duration::from_millis(40));
    Ok(())
}

fn snapshot_text(session: &TerminalSession) -> String {
    session
        .snapshot()
        .rows
        .iter()
        .map(crate::TerminalRow::plain_text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn wait_until_ended(session: &TerminalSession) -> bool {
    let deadline = Instant::now() + LOAD_TOLERANT_WAIT;
    while Instant::now() < deadline {
        if !session.is_alive() {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    false
}

#[test]
fn command_session_reports_exit_code_env_and_footer() -> Result<(), Box<dyn std::error::Error>> {
    let temp_dir = std::env::temp_dir();
    let spec = CommandSpec {
        #[cfg(windows)]
        command: "echo VALUE=%CRESO_TASK_VAR% & exit /b 3".to_owned(),
        #[cfg(unix)]
        command: "printf 'VALUE=%s\\n' \"$CRESO_TASK_VAR\"; exit 3".to_owned(),
        env: vec![("CRESO_TASK_VAR".to_owned(), "from-task".to_owned())],
    };
    let session = match spawn_command(Some(&temp_dir), 24, 80, &spec) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            debug!(%reason, "skipping command PTY test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };
    assert!(wait_until_ended(&session), "command session did not end");
    let exit = session.exit_status().ok_or("missing exit status")?;
    assert_eq!(exit.code, 3);
    assert!(!exit.success());
    let text = snapshot_text(&session);
    assert!(text.contains("VALUE=from-task"), "output: {text}");
    assert!(text.contains("[Task exited with code 3]"), "output: {text}");
    // Stopping an ended task is a no-op.
    session.interrupt();
    Ok(())
}

#[test]
fn interrupt_stops_a_running_command() -> Result<(), Box<dyn std::error::Error>> {
    let spec = CommandSpec {
        // Longer than both waits below: a command that ends by itself would pass for a stopped one
        // when Ctrl+C does not arrive (agent and CI process trees can ignore it), and only the
        // escalated stop may end it then. PING by full path: cmd only searches the first 8191
        // characters of a long PATH.
        #[cfg(windows)]
        command: r"%SystemRoot%\System32\PING.EXE -n 121 127.0.0.1 >nul".to_owned(),
        #[cfg(unix)]
        command: "sleep 120".to_owned(),
        env: Vec::new(),
    };
    let session = match spawn_command(None, 24, 80, &spec) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            debug!(%reason, "skipping interrupt PTY test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };
    thread::sleep(Duration::from_millis(300));
    assert!(session.is_alive());
    session.interrupt();
    if !wait_until_ended(&session) {
        // A shell that ignores SIGINT is stopped by the escalated second request.
        session.interrupt();
        assert!(wait_until_ended(&session), "command did not stop");
    }
    let exit = session.exit_status().ok_or("missing exit status")?;
    assert!(!exit.success());
    Ok(())
}

#[test]
fn interactive_shell_has_no_exit_status() -> Result<(), Box<dyn std::error::Error>> {
    let session = match TerminalSession::spawn(None, 24, 80) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            debug!(%reason, "skipping shell PTY test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };
    assert!(session.exit_status().is_none());
    Ok(())
}

#[test]
fn command_session_refuses_missing_working_directory() {
    let missing = std::env::temp_dir().join("creso-task-cwd-that-does-not-exist");
    let spec = CommandSpec {
        command: "true".to_owned(),
        env: Vec::new(),
    };
    let result = spawn_command(Some(&missing), 24, 80, &spec);
    let refused = match &result {
        Err(TerminalError::SpawnShell(reason)) => reason.contains("working directory not found"),
        // Restricted sandboxes may fail earlier, when opening the PTY.
        Err(TerminalError::PtyOpen(_)) => true,
        _ => false,
    };
    assert!(
        refused,
        "expected a missing-directory error, got {result:?}"
    );
}

#[test]
fn command_ends_when_process_exits_even_if_a_descendant_keeps_the_pty()
-> Result<(), Box<dyn std::error::Error>> {
    let spec = CommandSpec {
        #[cfg(windows)]
        command: "start /b ping -n 4 127.0.0.1 >nul & exit /b 4".to_owned(),
        #[cfg(unix)]
        command: "(sleep 20 &); exit 4".to_owned(),
        env: Vec::new(),
    };
    let session = match spawn_command(None, 24, 80, &spec) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            debug!(%reason, "skipping descendant PTY test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };
    assert!(
        wait_until_ended(&session),
        "session waited for the background descendant"
    );
    assert_eq!(session.exit_status().map(|exit| exit.code), Some(4));
    Ok(())
}

#[test]
fn terminate_stops_a_running_command_at_once() -> Result<(), Box<dyn std::error::Error>> {
    let spec = CommandSpec {
        #[cfg(windows)]
        command: "ping -n 31 127.0.0.1 >nul".to_owned(),
        #[cfg(unix)]
        command: "trap '' INT; sleep 30".to_owned(),
        env: Vec::new(),
    };
    let session = match spawn_command(None, 24, 80, &spec) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            debug!(%reason, "skipping terminate PTY test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };
    thread::sleep(Duration::from_millis(300));
    session.terminate();
    assert!(
        wait_until_ended(&session),
        "terminate did not stop the command"
    );
    Ok(())
}

fn screen_text(session: &TerminalSession) -> String {
    session
        .snapshot()
        .rows
        .iter()
        .map(crate::snapshot::TerminalRow::plain_text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + LOAD_TOLERANT_WAIT;
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    false
}

#[cfg(unix)]
#[test]
fn program_session_follows_a_file_and_hangs_up() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join(format!("creso-follow-{}.output", std::process::id()));
    std::fs::write(&file, "first line\n")?;
    let result = follow_file(&file);
    let _ = std::fs::remove_file(&file);
    result
}

#[cfg(unix)]
fn follow_file(file: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let args = [
        std::ffi::OsString::from("-n"),
        "+1".into(),
        "-F".into(),
        file.as_os_str().to_owned(),
    ];
    let session = match TerminalSession::spawn_program("tail", &args, 24, 80, HISTORY) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            debug!(%reason, "skipping live PTY follow test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };
    assert!(wait_until(|| screen_text(&session).contains("first line")));

    let mut appended = std::fs::OpenOptions::new().append(true).open(file)?;
    appended.write_all(b"second line\n")?;
    assert!(wait_until(|| screen_text(&session).contains("second line")));

    session.hang_up();
    assert!(wait_until(|| !session.is_alive()));
    assert_eq!(session.exit_status(), None);
    session.append_output(b"\r\n[ended]\r\n");
    let text = screen_text(&session);
    assert!(text.contains("[ended]"), "{text}");
    assert!(!text.contains("^C"), "{text}");
    Ok(())
}

#[cfg(unix)]
#[test]
fn selected_shell_and_history_limit_apply_to_the_new_session()
-> Result<(), Box<dyn std::error::Error>> {
    let session = match TerminalSession::spawn_shell(None, 4, 80, &[], "/bin/sh", 2) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason)) => {
            debug!(%reason, "skipping shell settings test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };
    session.write_str("printf '%s\\n' a b c d e f g h; printf 'shell=%s\\n' \"$0\"\r")?;
    assert!(wait_until(
        || screen_text(&session).contains("shell=/bin/sh")
    ));
    assert_eq!(session.snapshot().scrollback_len, 2);
    session.terminate();
    Ok(())
}

#[cfg(unix)]
#[test]
fn paste_wraps_text_while_the_program_has_bracketed_paste_on()
-> Result<(), Box<dyn std::error::Error>> {
    let script = "printf '\\033[?2004h'; exec cat -v";
    let session = match TerminalSession::spawn_program("sh", &["-c", script], 6, 60, HISTORY) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            debug!(%reason, "skipping live PTY paste test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };
    assert!(
        wait_until(|| lock_unpoisoned(&session.emulator).bracketed_paste()),
        "program never turned on bracketed paste"
    );
    session.paste("echo pasted\n")?;
    assert!(
        wait_until(|| screen_text(&session).contains("^[[200~echo pasted")),
        "paste markers missing: {}",
        screen_text(&session)
    );
    session.terminate();
    Ok(())
}

#[cfg(unix)]
#[test]
fn program_receives_the_cursor_position_it_asks_for() -> Result<(), Box<dyn std::error::Error>> {
    // Raw mode without echo, like a prompt library: the reply arrives on stdin unseen, and the
    // program prints it back visibly once it has read all six bytes of `ESC [ 1 ; 4 R`.
    let script = "stty raw -echo; printf 'abc\\033[6n'; \
                  reply=$(dd bs=1 count=6 2>/dev/null); stty sane; \
                  printf 'REPLY:%s\\n' \"$reply\" | cat -v; sleep 5";
    let session = match TerminalSession::spawn_program("sh", &["-c", script], 6, 60, HISTORY) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            debug!(%reason, "skipping live PTY cursor query test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };
    assert!(
        wait_until(|| screen_text(&session).contains("REPLY:^[[1;4R")),
        "program did not receive the cursor position: {}",
        screen_text(&session)
    );
    session.terminate();
    Ok(())
}

#[cfg(unix)]
#[test]
fn flooding_queries_in_raw_mode_does_not_stall_reader() -> Result<(), Box<dyn std::error::Error>> {
    // Emit ~120 KiB of CSI 6n replies (exceeding both macOS and Linux PTY input queues) without
    // ever reading stdin. The reader thread must keep draining output and reach the final marker
    // instead of deadlocking.
    let script = "stty raw -echo; \
                  q=$(printf '\\033[6n\\033[6n\\033[6n\\033[6n\\033[6n\\033[6n\\033[6n\\033[6n\\033[6n\\033[6n'); \
                  q=\"$q$q$q$q$q$q$q$q$q$q\"; \
                  i=0; while [ $i -lt 200 ]; do printf '%s' \"$q\"; i=$((i+1)); done; \
                  printf 'FLOOD_DONE\\r\\n'; sleep 5";
    let session = match TerminalSession::spawn_program("sh", &["-c", script], 6, 60, HISTORY) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            debug!(%reason, "skipping live PTY flood test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };
    assert!(
        wait_until(|| screen_text(&session).contains("FLOOD_DONE")),
        "reader stalled during raw-mode query flood: {}",
        screen_text(&session)
    );
    // Use `hang_up` (SIGHUP) rather than `terminate` (which writes Ctrl+C) since the child
    // never read stdin and its input queue may still be full.
    session.hang_up();
    Ok(())
}

#[test]
fn configure_pty_command_strips_appimage_vars() {
    let mut cmd = CommandBuilder::new("sh");
    for var in creso_core::child_env::APPIMAGE_VARS {
        cmd.env(var, "/tmp/CresoEdit.AppImage");
    }
    cmd.env("CRESO_KEEP", "yes");

    configure_pty_command(&mut cmd);

    for var in creso_core::child_env::APPIMAGE_VARS {
        assert_eq!(cmd.get_env(var), None, "{var} should be stripped");
    }
    assert_eq!(cmd.get_env("CRESO_KEEP"), Some(OsStr::new("yes")));
    assert_eq!(cmd.get_env("TERM"), Some(OsStr::new("xterm-256color")));
    assert_eq!(cmd.get_env("COLORTERM"), Some(OsStr::new("truecolor")));
}

#[cfg(unix)]
#[test]
fn pty_session_strips_appimage_vars_from_child_env() -> Result<(), Box<dyn std::error::Error>> {
    let script = "for v in ARGV0 APPIMAGE APPDIR OWD CRESO_KEEP; do \
                  eval \"val=\\${$v-__UNSET__}\"; \
                  printf '%s=%s\\n' \"$v\" \"$val\"; \
                  done";
    let mut cmd = CommandBuilder::new("/bin/sh");
    cmd.args(["-c", script]);
    for var in creso_core::child_env::APPIMAGE_VARS {
        cmd.env(var, "/tmp/CresoEdit.AppImage");
    }
    cmd.env("CRESO_KEEP", "preserved");

    let session = match TerminalSession::spawn_with(cmd, None, 24, 80, true, 5_000) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            debug!(%reason, "skipping AppImage env PTY test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };

    assert!(wait_until_ended(&session), "PTY env probe did not end");
    let text = snapshot_text(&session);
    for var in creso_core::child_env::APPIMAGE_VARS {
        let expected = format!("{var}=__UNSET__");
        assert!(
            text.contains(&expected),
            "expected `{expected}` in PTY output:\n{text}"
        );
    }
    assert!(
        text.contains("CRESO_KEEP=preserved"),
        "expected CRESO_KEEP to be preserved in PTY output:\n{text}"
    );
    Ok(())
}

#[test]
fn shell_sees_extra_environment_variables() -> Result<(), Box<dyn std::error::Error>> {
    let env = vec![("CRESO_ENV_PROBE".to_owned(), "staging-42".to_owned())];
    let session = match TerminalSession::spawn_with_env(None, 24, 80, &env) {
        Ok(session) => session,
        Err(TerminalError::PtyOpen(reason) | TerminalError::SpawnShell(reason)) => {
            debug!(%reason, "skipping PTY env test in restricted sandbox");
            return Ok(());
        }
        Err(err) => return Err(Box::new(err)),
    };
    #[cfg(windows)]
    session.write_str("echo probe=$env:CRESO_ENV_PROBE\r")?;
    #[cfg(unix)]
    session.write_str("printf 'probe=%s\\n' \"$CRESO_ENV_PROBE\"\r")?;
    let deadline = Instant::now() + LOAD_TOLERANT_WAIT;
    while Instant::now() < deadline && !snapshot_text(&session).contains("probe=staging-42") {
        thread::sleep(Duration::from_millis(25));
    }
    assert!(snapshot_text(&session).contains("probe=staging-42"));
    Ok(())
}
