use std::sync::Mutex;
use std::time::Duration;

use super::*;

/// The channel a server hands to `ssh`.
fn channel(server: &AskpassServer) -> io::Result<PathBuf> {
    server
        .env()
        .into_iter()
        .find(|(key, _)| key == ASKPASS_SOCKET_ENV)
        .map(|(_, value)| PathBuf::from(value))
        .ok_or_else(|| io::Error::other("socket env missing"))
}

#[test]
fn classifies_prompts() {
    let confirm = AskpassRequest::new(
        "devbox",
        "The authenticity of host 'devbox' can't be established.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ",
    );
    assert_eq!(confirm.kind, PromptKind::Confirm);
    let secret = AskpassRequest::new("devbox", "me@devbox's password: ");
    assert_eq!(secret.kind, PromptKind::Secret);
    assert_eq!(secret.prompt, "me@devbox's password:");
}

#[test]
fn replies_carry_the_answer_or_a_cancel() {
    assert_eq!(parse_reply("1\nhunter 2"), Some("hunter 2".to_owned()));
    assert_eq!(parse_reply("1\n"), Some(String::new()));
    assert_eq!(parse_reply("0\n"), None);
    assert_eq!(parse_reply(""), None);
}

#[test]
fn forwards_prompts_and_answers() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_by_handler = Arc::clone(&seen);
    let handler: AskpassHandler = Arc::new(move |request: AskpassRequest| {
        if let Ok(mut seen) = seen_by_handler.lock() {
            seen.push(request.prompt.clone());
        }
        (request.kind == PromptKind::Secret).then(|| "s3cret äö".to_owned())
    });
    let server = AskpassServer::start(dir.path(), "devbox", handler)?;
    let socket = channel(&server)?;
    assert_eq!(ask(&socket, "Password: ")?, Some("s3cret äö".to_owned()));
    assert_eq!(ask(&socket, "continue connecting (yes/no)? ")?, None);
    drop(server);
    assert!(ask(&socket, "Password: ").is_err(), "channel closed");
    assert_eq!(seen.lock().map_or(0, |s| s.len()), 2);
    Ok(())
}

#[test]
fn cancelled_secret_signals_abort_and_waits_for_shutdown() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let abort = Arc::new((Mutex::new(false), Condvar::new()));
    let handler: AskpassHandler = Arc::new(|_| None);
    let server =
        AskpassServer::start_for_connect(dir.path(), "devbox", handler, Arc::clone(&abort))?;
    let socket = channel(&server)?;
    // Refusing a host key confirmation returns immediately without aborting.
    assert_eq!(ask(&socket, "continue connecting (yes/no)? ")?, None);
    assert!(!*abort.0.lock().unwrap_or_else(PoisonError::into_inner));
    // Cancelling a secret prompt signals abort and releases once the server drops.
    let client = thread::spawn(move || ask(&socket, "Password: "));
    let guard = abort.0.lock().unwrap_or_else(PoisonError::into_inner);
    let (guard, timeout) = abort
        .1
        .wait_timeout_while(guard, Duration::from_secs(60), |flag| !*flag)
        .unwrap_or_else(PoisonError::into_inner);
    assert!(!timeout.timed_out());
    assert!(*guard);
    drop(guard);
    drop(server);
    assert_eq!(
        client
            .join()
            .map_err(|_| io::Error::other("client panicked"))??,
        None
    );
    Ok(())
}

#[cfg(windows)]
#[test]
fn windows_only_sends_prompts_to_creso_pipes() {
    for name in [
        r"\\.\pipe\cresoedit-launch-1",
        r"\\remote\pipe\cresoedit-askpass-1-ab",
        r"\\.\pipe\cresoedit-askpass-",
        r"\\.\pipe\cresoedit-askpass-1\..\x",
        "prompt",
    ] {
        let error = ask(Path::new(name), "Password: ").err();
        assert_eq!(
            error.map(|e| e.kind()),
            Some(io::ErrorKind::InvalidInput),
            "{name}"
        );
    }
}

#[cfg(windows)]
#[test]
fn windows_serves_prompts_one_after_another() -> io::Result<()> {
    let handler: AskpassHandler = Arc::new(|request: AskpassRequest| Some(request.prompt));
    let server = AskpassServer::start(Path::new(""), "devbox", handler)?;
    let socket = channel(&server)?;
    let clients: Vec<_> = (0..4)
        .map(|n| {
            let socket = socket.clone();
            thread::spawn(move || ask(&socket, &format!("prompt {n}")))
        })
        .collect();
    for (n, client) in clients.into_iter().enumerate() {
        let answer = client
            .join()
            .map_err(|_| io::Error::other("client panicked"))??;
        assert_eq!(answer, Some(format!("prompt {n}")));
    }
    Ok(())
}

#[test]
fn a_server_that_never_answered_stops() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let server = AskpassServer::start(dir.path(), "devbox", Arc::new(|_| None))?;
    drop(server);
    Ok(())
}

#[cfg(windows)]
#[test]
fn windows_asks_through_the_windowless_program() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let bin = dir.path().join("BIN");
    std::fs::create_dir_all(&bin)?;
    let console = bin.join("cresoedit.exe");
    std::fs::write(&console, "")?;
    // No windowless copy next to `bin`: the console program asks itself.
    assert_eq!(windows::windowless_program(console.clone()), console);
    std::fs::write(dir.path().join("cresoedit.exe"), "")?;
    assert_eq!(
        windows::windowless_program(console),
        dir.path().join("cresoedit.exe")
    );
    // Outside a `bin` folder the program stays as it is.
    let other = dir.path().join("tools").join("cresoedit.exe");
    assert_eq!(windows::windowless_program(other.clone()), other);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_client_that_never_sends_is_dropped_and_later_prompts_work() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let handler: AskpassHandler = Arc::new(|request: AskpassRequest| Some(request.prompt));
    let server = AskpassServer::start(dir.path(), "devbox", handler)?;
    let socket = channel(&server)?;
    let mut silent = UnixStream::connect(&socket)?;
    // The server gives up on the silent client: its read ends instead of waiting forever.
    silent.set_read_timeout(Some(Duration::from_secs(20)))?;
    let mut byte = [0_u8; 1];
    assert_eq!(silent.read(&mut byte)?, 0);
    // The next prompt is answered as usual, and closing does not wait.
    assert_eq!(ask(&socket, "Password:")?, Some(String::from("Password:")));
    let started = std::time::Instant::now();
    drop(server);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    Ok(())
}

#[cfg(windows)]
#[test]
fn windows_a_client_that_never_sends_is_dropped_and_later_prompts_work() -> io::Result<()> {
    use interprocess::os::windows::named_pipe::{DuplexPipeStream, pipe_mode::Bytes};
    let handler: AskpassHandler = Arc::new(|request: AskpassRequest| Some(request.prompt));
    let server = AskpassServer::start(Path::new(""), "devbox", handler)?;
    let socket = channel(&server)?;
    let name = socket
        .to_str()
        .ok_or_else(|| io::Error::other("pipe name"))?;
    let mut silent = DuplexPipeStream::<Bytes>::connect_by_path(name)?;
    // The server gives up on the silent client: its read ends instead of waiting forever.
    let (sender, closed) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut byte = [0_u8; 1];
        let _ = sender.send(std::io::Read::read(&mut silent, &mut byte));
    });
    let result = closed
        .recv_timeout(Duration::from_secs(20))
        .map_err(io::Error::other)?;
    assert!(matches!(result, Ok(0) | Err(_)), "{result:?}");
    // The next prompt is answered as usual, and closing does not wait.
    assert_eq!(ask(&socket, "Password:")?, Some(String::from("Password:")));
    let started = std::time::Instant::now();
    drop(server);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    Ok(())
}

#[cfg(windows)]
#[test]
fn windows_waits_for_the_user_as_long_as_it_takes() -> io::Result<()> {
    // Longer than the wait for the prompt itself: only a silent client is cut off.
    let handler: AskpassHandler = Arc::new(|request: AskpassRequest| {
        thread::sleep(Duration::from_secs(7));
        Some(format!("typed after {}", request.prompt))
    });
    let server = AskpassServer::start(Path::new(""), "devbox", handler)?;
    let socket = channel(&server)?;
    assert_eq!(
        ask(&socket, "Password:")?,
        Some(String::from("typed after Password:"))
    );
    drop(server);
    Ok(())
}
