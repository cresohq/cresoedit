//! Logins without a master process. Every test points `ssh` at a closed local port, so no
//! command ever reaches a host.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::{Prompts, login, login_detail};
use crate::askpass::{ASKPASS_SOCKET_ENV, AskpassServer};
use crate::connection::Connection;
use crate::control::TEST_CONFIG;
use crate::error::SshError;

/// A configuration whose `fixture` host is a closed port on this machine.
fn closed_port_config(dir: &Path) -> std::io::Result<PathBuf> {
    let path = dir.join("config");
    std::fs::write(
        &path,
        "Host fixture\n  HostName 127.0.0.1\n  Port 1\n  ConnectTimeout 5\n",
    )?;
    Ok(path)
}

fn with_config<T>(config: &Path, run: impl FnOnce() -> T) -> T {
    TEST_CONFIG.with_borrow_mut(|slot| *slot = Some(config.to_path_buf()));
    let result = run();
    TEST_CONFIG.with_borrow_mut(|slot| *slot = None);
    result
}

#[test]
fn commands_log_in_on_their_own_without_prompts() {
    let connection = Connection::new("fixture", None, None);
    let args: Vec<String> = connection
        .ssh_base(false)
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(
        !args
            .iter()
            .any(|arg| arg.starts_with("ControlPath") || arg.starts_with("ControlMaster")),
        "{args:?}"
    );
    for option in ["BatchMode=yes", "ConnectTimeout=20"] {
        assert!(args.iter().any(|arg| arg == option), "{args:?}");
    }
    assert!(args.ends_with(&["-T".to_owned(), "--".to_owned(), "fixture".to_owned()]));
    assert!(connection.is_alive());
    connection.close();
    assert!(!connection.is_alive());
}

#[test]
fn a_refused_login_fails_and_registers_nothing() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let config = closed_port_config(dir.path())?;
    let cancel = AtomicBool::new(false);
    match with_config(&config, || Connection::connect("fixture", None, &cancel)) {
        Err(SshError::ConnectFailed { host, detail }) => {
            assert_eq!(host, "fixture");
            assert!(detail.to_ascii_lowercase().contains("refused"), "{detail}");
        }
        other => return Err(format!("expected a failed login, got {other:?}").into()),
    }
    assert!(crate::registry::get("fixture").is_none());
    Ok(())
}

#[test]
fn reconnecting_after_a_lost_connection_logs_in_again() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let config = dir.path().join("config");
    std::fs::write(
        &config,
        "Host lost-fixture\n  HostName 127.0.0.1\n  Port 1\n  ConnectTimeout 5\n",
    )?;
    let connect = || {
        with_config(&config, || {
            Connection::connect("lost-fixture", None, &AtomicBool::new(false))
        })
    };
    let first = Arc::new(Connection::new("lost-fixture", None, None));
    crate::registry::insert(Arc::clone(&first));
    assert!(Arc::ptr_eq(&connect()?, &first), "a working one is shared");

    first.session_permit().note_exit(Some(255));
    let again = connect();
    assert!(
        matches!(again, Err(SshError::ConnectFailed { .. })),
        "{again:?}"
    );
    first.close();
    Ok(())
}

#[test]
fn a_cancelled_login_stops_ssh() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let config = closed_port_config(dir.path())?;
    let connection = Connection::new("fixture", None, None);
    let cancel = AtomicBool::new(true);
    let result = with_config(&config, || {
        login(&connection, &cancel, &|| false, Duration::from_secs(30))
    });
    assert!(matches!(result, Err(SshError::Cancelled)), "{result:?}");
    connection.close();
    Ok(())
}

#[test]
fn logins_without_prompts_say_what_windows_needs() {
    assert!(login_detail("me@x: Permission denied (publickey).").contains("ssh-agent"));
    assert!(login_detail("Host key verification failed.").contains("known_hosts"));
    let refused = "ssh: connect to host x port 22: Connection refused";
    assert_eq!(login_detail(refused), refused);
}

#[test]
fn a_cancelled_prompt_stops_the_login() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let config = closed_port_config(dir.path())?;
    let connection = Connection::new("fixture", None, None);
    let cancel = AtomicBool::new(false);
    let result = with_config(&config, || {
        login(&connection, &cancel, &|| true, Duration::from_secs(30))
    });
    assert!(matches!(result, Err(SshError::Cancelled)), "{result:?}");
    connection.close();
    Ok(())
}

/// The options and channel variable an `ssh` gets from a connection whose prompt channel is for a
/// first login, for later ones, or not there.
fn options(first_login: Option<bool>, tty: bool) -> Result<(Vec<String>, bool), Box<dyn Error>> {
    let mut connection = Connection::new("fixture", None, None);
    if let Some(first_login) = first_login {
        let server = AskpassServer::start(Path::new(""), "fixture", Arc::new(|_| None))?;
        let prompts = Prompts {
            server,
            first_login,
        };
        super::set_prompts(&mut connection, Some(prompts));
    }
    let mut command = std::process::Command::new("ssh");
    connection.prompt_options(&mut command, tty);
    let args = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let channel = command
        .get_envs()
        .any(|(key, value)| key == ASKPASS_SOCKET_ENV && value.is_some());
    Ok((args, channel))
}

#[test]
fn logins_ask_through_the_channel_and_terminals_ask_themselves() -> Result<(), Box<dyn Error>> {
    let batch = vec!["-o".to_owned(), "BatchMode=yes".to_owned()];
    let one_try = vec!["-o".to_owned(), "NumberOfPasswordPrompts=1".to_owned()];
    assert_eq!(options(None, false)?, (batch, false));
    // The first login may retry a mistyped password; later logins get one try.
    assert_eq!(options(Some(true), false)?, (Vec::new(), true));
    assert_eq!(options(Some(false), false)?, (one_try, true));
    // A terminal asks in itself, without batch mode or the channel.
    assert_eq!(options(Some(false), true)?, (Vec::new(), false));
    assert_eq!(options(None, true)?, (Vec::new(), false));
    Ok(())
}

#[test]
fn closing_ends_the_prompt_channel() -> Result<(), Box<dyn Error>> {
    let mut connection = Connection::new("fixture", None, None);
    let server = AskpassServer::start(Path::new(""), "fixture", Arc::new(|_| None))?;
    super::set_prompts(
        &mut connection,
        Some(Prompts {
            server,
            first_login: false,
        }),
    );
    let has_channel = |connection: &Connection| {
        connection
            .ssh_base(false)
            .get_envs()
            .any(|(key, value)| key == ASKPASS_SOCKET_ENV && value.is_some())
    };
    assert!(has_channel(&connection));
    // Remembered answers go with the connection: later commands run in batch mode.
    connection.close();
    assert!(!has_channel(&connection));
    Ok(())
}
