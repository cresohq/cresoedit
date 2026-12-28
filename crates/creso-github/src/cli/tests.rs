use super::{CancelToken, GhCli, GhStatus, detect_gh_at, gh_install_command, parse_auth_account};
use crate::GhError;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

#[test]
fn detects_legacy_gh_that_reports_sign_in_on_stderr() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    #[cfg(windows)]
    let binary = dir.path().join("gh.cmd");
    #[cfg(windows)]
    fs::write(
        &binary,
        r#"@echo off
if "%1"=="--version" (echo gh version 2.23.0& exit /b 0)
if "%3"=="--active" (echo unknown flag: --active>&2& exit /b 1)
echo Logged in to github.com as hubot >&2
"#,
    )?;
    #[cfg(unix)]
    let binary = dir.path().join("gh");
    #[cfg(unix)]
    fs::write(
        &binary,
        r#"#!/bin/sh
case "$*" in
    '--version') printf '%s\n' 'gh version 2.23.0' ;;
    'auth status --active')
        printf '%s\n' 'unknown flag: --active' '' 'Usage: gh auth status [flags]' >&2
        exit 1 ;;
    'auth status')
        printf '%s\n' 'github.com' '  ✓ Logged in to github.com as hubot (oauth_token)' >&2 ;;
    *) exit 2 ;;
esac
"#,
    )?;
    #[cfg(unix)]
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;

    assert_eq!(
        detect_gh_at(binary.clone()),
        GhStatus::Ready {
            binary,
            version: Some(String::from("gh version 2.23.0")),
            account: Some(String::from("hubot")),
        },
    );
    Ok(())
}

#[test]
fn parses_current_and_legacy_auth_status_lines() {
    let current = "github.com\n  ✓ Logged in to github.com account octo-cat (keyring)\n";
    assert_eq!(parse_auth_account(current).as_deref(), Some("octo-cat"));
    let legacy = "github.com\n  ✓ Logged in to github.com as hubot (oauth_token)\n";
    assert_eq!(parse_auth_account(legacy).as_deref(), Some("hubot"));
    assert_eq!(parse_auth_account("You are not logged in"), None);
}

#[test]
fn status_reports_ready_binary_only_when_signed_in() {
    let binary = PathBuf::from("/usr/bin/gh");
    let ready = GhStatus::Ready {
        binary: binary.clone(),
        version: None,
        account: Some(String::from("octo")),
    };
    assert_eq!(ready.ready_binary(), Some(binary.as_path()));
    assert_eq!(ready.describe(), "Signed in as octo.");
    let signed_out = GhStatus::SignedOut {
        binary,
        version: None,
    };
    assert!(signed_out.ready_binary().is_none());
    assert!(!GhStatus::Missing.is_ready());
}

#[test]
fn install_command_needs_homebrew() {
    assert_eq!(gh_install_command(true), Some("brew install gh"));
    assert_eq!(gh_install_command(false), None);
}

#[test]
fn searches_for_native_executable() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let dirs = [dir.path().to_owned()];
    assert_eq!(super::find_gh(&dirs), None);
    let binary = dir.path().join(if cfg!(windows) { "gh.exe" } else { "gh" });
    fs::write(&binary, "")?;
    assert_eq!(super::find_gh(&dirs), Some(binary));
    Ok(())
}

#[test]
fn signed_out_probe_disables_prompts() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    #[cfg(windows)]
    let binary = dir.path().join("gh.cmd");
    #[cfg(windows)]
    fs::write(
        &binary,
        r#"@echo off
if not "%GH_PROMPT_DISABLED%"=="1" exit /b 0
if not "%GIT_TERMINAL_PROMPT%"=="0" exit /b 0
if "%1"=="--version" (echo gh version 2& exit /b 0)
echo You are not logged into any GitHub hosts. >&2
exit /b 1
"#,
    )?;
    #[cfg(unix)]
    let binary = dir.path().join("gh");
    #[cfg(unix)]
    {
        fs::write(
            &binary,
            r#"#!/bin/sh
[ "$GH_PROMPT_DISABLED:$GIT_TERMINAL_PROMPT" = "1:0" ] || exit 0
if [ "$1" = "--version" ]; then echo 'gh version 2'; exit 0; fi
echo 'You are not logged into any GitHub hosts.' >&2
exit 1
"#,
        )?;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;
    }
    assert_eq!(
        detect_gh_at(binary.clone()),
        GhStatus::SignedOut {
            binary,
            version: Some("gh version 2".into())
        }
    );
    Ok(())
}

#[test]
fn cancelling_stops_a_command_that_hangs() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    #[cfg(windows)]
    let binary = dir.path().join("gh hängt.cmd");
    #[cfg(windows)]
    fs::write(
        &binary,
        "@echo off\r\n\"%SystemRoot%\\System32\\PING.EXE\" -n 30 127.0.0.1 >nul\r\nexit /b 0\r\n",
    )?;
    #[cfg(unix)]
    let binary = dir.path().join("gh hängt");
    #[cfg(unix)]
    {
        fs::write(&binary, "#!/bin/sh\nsleep 30\n")?;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;
    }
    let token = CancelToken::new();
    let cli = GhCli::new(binary, Some(dir.path().to_path_buf())).with_cancel(token.clone());
    let late_token = token.clone();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        late_token.cancel();
    });
    let started = std::time::Instant::now();
    let result = cli.run(&["pr", "list"]);
    let _ = canceller.join();
    assert!(matches!(result, Err(GhError::Cancelled(_))), "{result:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    // A cancelled token refuses new commands without starting `gh`, which would fail here.
    let missing = GhCli::new(dir.path().join("missing"), None).with_cancel(token);
    let result = missing.run(&["pr", "list"]);
    assert!(matches!(result, Err(GhError::Cancelled(_))), "{result:?}");
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_command_that_hangs_times_out() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let binary = dir.path().join("gh");
    fs::write(&binary, "#!/bin/sh\nsleep 30\n")?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;
    let started = std::time::Instant::now();
    let timeout = std::time::Duration::from_millis(200);
    let result = GhCli::new(binary, None).run_with_timeout(&["pr", "list"], None, timeout);
    assert!(
        matches!(&result, Err(GhError::Timeout(command)) if command == "pr list"),
        "{result:?}"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    Ok(())
}

/// A `gh` that cannot run says nothing about the account, so it is not reported as signed out.
#[test]
fn a_gh_that_does_not_answer_is_not_signed_out() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let binary = dir.path().join("gh-that-does-not-exist");
    assert_eq!(
        detect_gh_at(binary.clone()),
        GhStatus::Ready {
            binary,
            version: None,
            account: None,
        }
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn pr_details_say_why_inline_comments_are_missing() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let binary = dir.path().join("gh");
    fs::write(
        &binary,
        r#"#!/bin/sh
if [ "$1" = "pr" ]; then echo '{"number":9}'; exit 0; fi
echo 'HTTP 502: Bad Gateway' >&2
exit 1
"#,
    )?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))?;
    let detail = GhCli::new(binary, None).pr_detail(9)?;
    assert_eq!(detail.summary.number, 9);
    let reason = detail.inline_comments_error.ok_or("no reason")?;
    assert!(reason.contains("HTTP 502"), "{reason}");
    Ok(())
}
