//! Real named pipe round trips: authentication, limits, timeouts, disconnects, and shutdown.

use std::error::Error;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use interprocess::ConnectWaitMode;
use interprocess::os::windows::named_pipe::pipe_mode::Bytes;
use interprocess::os::windows::named_pipe::{DuplexPipeStream, PipeListenerOptions};
use serde_json::json;

use super::super::pipe_identity::pipe_name;
use super::super::{
    BUSY_TEXT, BridgeConfig, INVALID_REQUEST_TEXT, MAX_CONCURRENT_IPC_CONNECTIONS,
    MAX_IPC_REQUEST_BYTES, SOCKET_IO_TIMEOUT, decode_response, encode_request,
};
use super::{McpSocketServer, call_socket, call_socket_waiting, current_user_sid, random_nonce};
use crate::creso_mcp::delegation::TOOL_DELEGATE_TASK;
use crate::creso_mcp::model::CallerIdentity;
use crate::creso_mcp::protocol::ToolCallOutcome;
use crate::creso_mcp::setup::{TOOL_GET_SETTINGS, TOOL_OPEN_SETTINGS, TOOL_PROPOSE_CHANGES};
use crate::creso_mcp::transport::{TokenStore, ToolHandler};
use crate::creso_mcp::{TOOL_GET_EDITOR_STATE, TOOL_LIST_ACTIVE_AGENTS, ToolAccess};

type TestResult = Result<(), Box<dyn Error>>;

fn caller(chat_id: &str) -> CallerIdentity {
    CallerIdentity {
        chat_id: chat_id.to_owned(),
        project_root: PathBuf::from(r"C:\repo"),
        cwd: PathBuf::from(r"C:\repo"),
        access: ToolAccess::INSPECT,
    }
}

fn echo() -> ToolHandler {
    Arc::new(|caller, tool, _| ToolCallOutcome::Ok(format!("{}:{tool}", caller.chat_id)))
}

/// A handler that blocks every call until [`Gate::open`], counting calls that entered.
#[derive(Default)]
struct Gate {
    /// `(open, entered)`.
    state: Mutex<(bool, usize)>,
    changed: Condvar,
}

impl Gate {
    fn handler(self: &Arc<Self>) -> ToolHandler {
        let gate = Arc::clone(self);
        Arc::new(move |caller, tool, _| {
            let mut state = gate.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.1 += 1;
            gate.changed.notify_all();
            let _state = gate
                .changed
                .wait_while(state, |state| !state.0)
                .unwrap_or_else(PoisonError::into_inner);
            ToolCallOutcome::Ok(format!("{}:{tool}", caller.chat_id))
        })
    }

    fn open(&self) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).0 = true;
        self.changed.notify_all();
    }

    fn wait_entered(&self, count: usize) -> TestResult {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let (_state, waited) = self
            .changed
            .wait_timeout_while(state, Duration::from_secs(10), |state| state.1 < count)
            .unwrap_or_else(PoisonError::into_inner);
        if waited.timed_out() {
            return Err("handlers did not start in time".into());
        }
        Ok(())
    }
}

fn start(handler: ToolHandler) -> Result<(McpSocketServer, String), Box<dyn Error>> {
    let tokens = Arc::new(TokenStore::new(true));
    let token = tokens.register(caller("claude-1"))?;
    let server = McpSocketServer::start_default(tokens, handler)?;
    Ok((server, token))
}

/// Longest any blocking step of a test may take, so a regression fails instead of hanging.
const DEADLINE: Duration = Duration::from_secs(15);

type RawPipe = DuplexPipeStream<Bytes>;

/// Runs a blocking step on a helper thread and fails the test when it outlives [`DEADLINE`].
fn bounded<T: Send + 'static>(
    what: &str,
    step: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Box<dyn Error>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(step());
    });
    rx.recv_timeout(DEADLINE)
        .map_err(|_| format!("{what} did not finish within {DEADLINE:?}").into())
}

/// Connects without the bridge's checks, waiting for a free pipe instance like the bridge does.
fn open_raw(path: &Path) -> Result<RawPipe, Box<dyn Error>> {
    let path = path.to_path_buf();
    Ok(bounded("raw connect", move || {
        RawPipe::connect_by_path_with_wait_mode(
            path.as_path(),
            ConnectWaitMode::Timeout(SOCKET_IO_TIMEOUT),
        )
    })??)
}

/// Sends `bytes` on a new raw connection and reads the reply line.
fn raw_exchange(path: &Path, bytes: &[u8]) -> Result<ToolCallOutcome, Box<dyn Error>> {
    let mut pipe = open_raw(path)?;
    pipe.write_all(bytes)?;
    read_reply(pipe)
}

fn read_reply(pipe: RawPipe) -> Result<ToolCallOutcome, Box<dyn Error>> {
    let line = bounded("reading the reply", move || {
        let mut line = String::new();
        BufReader::new(pipe).read_line(&mut line).map(|_| line)
    })??;
    Ok(decode_response(&line))
}

#[test]
fn current_user_sid_is_a_user_sid() -> TestResult {
    let sid = current_user_sid()?;
    assert!(sid.starts_with("S-1-5-"), "{sid}");
    assert_eq!(current_user_sid()?, sid, "cached for later restarts");
    Ok(())
}

#[test]
fn call_succeeds_with_the_callers_identity_and_tool() -> TestResult {
    let (mut server, token) = start(echo())?;
    let path = server.socket_path().to_path_buf();
    assert!(path.to_string_lossy().starts_with(r"\\.\pipe\creso-mcp-"));
    for tool in [TOOL_LIST_ACTIVE_AGENTS, TOOL_GET_EDITOR_STATE] {
        let outcome = call_socket(&path, &token, tool, &json!({}));
        assert_eq!(outcome, ToolCallOutcome::Ok(format!("claude-1:{tool}")));
    }
    server.stop();
    Ok(())
}

#[test]
fn denied_tools_and_invalid_or_expired_tokens_are_refused() -> TestResult {
    let tokens = Arc::new(TokenStore::new(true));
    let token = tokens.register(caller("claude-1"))?;
    let mut server = McpSocketServer::start_default(Arc::clone(&tokens), echo())?;
    let path = server.socket_path().to_path_buf();

    let denied = call_socket(&path, &token, TOOL_DELEGATE_TASK, &json!({ "task": "x" }));
    assert!(denied.text().contains("not available"), "{denied:?}");
    let invalid = call_socket(&path, &"f".repeat(64), TOOL_LIST_ACTIVE_AGENTS, &json!({}));
    assert!(invalid.text().contains("Invalid or expired"), "{invalid:?}");

    tokens.revoke_chat(Path::new(r"C:\repo"), "claude-1");
    let expired = call_socket(&path, &token, TOOL_LIST_ACTIVE_AGENTS, &json!({}));
    assert!(expired.text().contains("Invalid or expired"), "{expired:?}");
    server.stop();
    Ok(())
}

#[test]
fn malformed_and_oversized_requests_get_an_error_reply() -> TestResult {
    let (mut server, _token) = start(echo())?;
    let path = server.socket_path().to_path_buf();

    let started = Instant::now();
    assert_eq!(
        raw_exchange(&path, b"{\"token\": 42}\n")?,
        ToolCallOutcome::Err(String::from("Malformed IPC request."))
    );
    // Just over the limit without a newline; the rest fits in the pipe's buffer, so the write
    // completes and the reply comes without waiting for a timeout.
    let over_limit = usize::try_from(MAX_IPC_REQUEST_BYTES)? + 100;
    assert_eq!(
        raw_exchange(&path, &vec![b'a'; over_limit])?,
        ToolCallOutcome::Err(String::from(INVALID_REQUEST_TEXT))
    );
    assert!(raw_exchange(&path, b"\xff\xfe\n")?.is_error());
    assert!(started.elapsed() < Duration::from_secs(3));
    server.stop();
    Ok(())
}

#[test]
fn disconnects_and_silent_clients_do_not_block_other_calls() -> TestResult {
    let gate = Arc::new(Gate::default());
    let (mut server, token) = start(gate.handler())?;
    let path = server.socket_path().to_path_buf();

    // Connects and leaves without a request.
    drop(open_raw(&path)?);
    // Sends a request and leaves before the reply.
    let mut leaver = open_raw(&path)?;
    let request = encode_request(&token, TOOL_LIST_ACTIVE_AGENTS, &json!({})).ok_or("encode")?;
    leaver.write_all(request.as_bytes())?;
    gate.wait_entered(1)?;
    drop(leaver);
    // Connects and stays silent: the server answers it after its read timeout.
    let silent = open_raw(&path)?;
    let silent_started = Instant::now();

    gate.open();
    let outcome = call_socket(&path, &token, TOOL_LIST_ACTIVE_AGENTS, &json!({}));
    assert_eq!(
        outcome,
        ToolCallOutcome::Ok(format!("claude-1:{TOOL_LIST_ACTIVE_AGENTS}"))
    );
    assert!(silent_started.elapsed() < Duration::from_secs(2));

    assert_eq!(
        read_reply(silent)?,
        ToolCallOutcome::Err(String::from(INVALID_REQUEST_TEXT))
    );
    assert!(silent_started.elapsed() >= Duration::from_secs(4));
    server.stop();
    Ok(())
}

#[test]
fn concurrent_calls_run_in_parallel_up_to_the_limit() -> TestResult {
    let gate = Arc::new(Gate::default());
    let (mut server, token) = start(gate.handler())?;
    let path = server.socket_path().to_path_buf();

    let (done_tx, done_rx) = mpsc::channel();
    for _ in 0..MAX_CONCURRENT_IPC_CONNECTIONS {
        let (path, token, done_tx) = (path.clone(), token.clone(), done_tx.clone());
        thread::spawn(move || {
            let outcome = call_socket(&path, &token, TOOL_LIST_ACTIVE_AGENTS, &json!({}));
            let _ = done_tx.send(outcome);
        });
    }
    gate.wait_entered(MAX_CONCURRENT_IPC_CONNECTIONS)?;

    let busy = call_socket(&path, &token, TOOL_LIST_ACTIVE_AGENTS, &json!({}));
    assert_eq!(busy, ToolCallOutcome::Err(String::from(BUSY_TEXT)));

    gate.open();
    for _ in 0..MAX_CONCURRENT_IPC_CONNECTIONS {
        let outcome = done_rx.recv_timeout(Duration::from_secs(10))?;
        assert_eq!(
            outcome,
            ToolCallOutcome::Ok(format!("claude-1:{TOOL_LIST_ACTIVE_AGENTS}"))
        );
    }
    // A freed slot serves the next call.
    let after = call_socket(&path, &token, TOOL_LIST_ACTIVE_AGENTS, &json!({}));
    assert!(!after.is_error(), "{after:?}");
    server.stop();
    Ok(())
}

#[test]
fn the_bridge_stops_waiting_after_its_reply_timeout() -> TestResult {
    let gate = Arc::new(Gate::default());
    let (mut server, token) = start(gate.handler())?;
    let path = server.socket_path().to_path_buf();
    let started = Instant::now();
    let outcome = call_socket_waiting(
        &path,
        &token,
        TOOL_LIST_ACTIVE_AGENTS,
        &json!({}),
        Duration::from_millis(300),
    );
    assert!(outcome.text().contains("Timed out"), "{outcome:?}");
    assert!(started.elapsed() < Duration::from_secs(3));
    gate.open();
    server.stop();
    Ok(())
}

#[test]
fn stop_ends_in_flight_calls_and_restart_issues_a_new_endpoint() -> TestResult {
    let gate = Arc::new(Gate::default());
    let (mut server, token) = start(gate.handler())?;
    let path = server.socket_path().to_path_buf();

    let (path_in, token_in) = (path.clone(), token.clone());
    let (ended_tx, ended_rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = ended_tx.send(call_socket_waiting(
            &path_in,
            &token_in,
            TOOL_LIST_ACTIVE_AGENTS,
            &json!({}),
            Duration::from_secs(60),
        ));
    });
    gate.wait_entered(1)?;
    let stopping = Instant::now();
    server.stop();
    assert!(stopping.elapsed() < Duration::from_secs(2));
    // The client learns at once that the connection closed, not after its 60 s reply timeout.
    let ended = ended_rx.recv_timeout(Duration::from_secs(3))?;
    assert!(ended.is_error(), "{ended:?}");
    gate.open();

    let after_stop = call_socket(&path, &token, TOOL_LIST_ACTIVE_AGENTS, &json!({}));
    assert!(after_stop.text().contains("disabled"), "{after_stop:?}");

    let (mut restarted, new_token) = start(echo())?;
    let new_path = restarted.socket_path().to_path_buf();
    assert_ne!(new_path, path);
    let stale = call_socket(&new_path, &token, TOOL_LIST_ACTIVE_AGENTS, &json!({}));
    assert!(stale.text().contains("Invalid or expired"), "{stale:?}");
    let fresh = call_socket(&new_path, &new_token, TOOL_LIST_ACTIVE_AGENTS, &json!({}));
    assert!(!fresh.is_error(), "{fresh:?}");
    restarted.stop();
    restarted.stop();
    Ok(())
}

#[test]
fn foreign_endpoints_never_receive_the_token() -> TestResult {
    let not_creso = call_socket(Path::new(r"\\.\pipe\other"), "tok", "x", &json!({}));
    assert!(
        not_creso.text().contains("not a CresoEdit pipe"),
        "{not_creso:?}"
    );

    // A pipe whose name claims another server process (a squatter in this test).
    let name = pipe_name(std::process::id().wrapping_add(1), 1, &random_nonce()?);
    let listener = PipeListenerOptions::new()
        .path(name.as_str())
        .create_duplex::<Bytes>()?;
    let (received_tx, received_rx) = mpsc::channel();
    thread::spawn(move || {
        let received = listener.accept().map(|mut stream| {
            let mut bytes = Vec::new();
            let _ = stream.read_to_end(&mut bytes);
            bytes
        });
        let _ = received_tx.send(received);
    });
    let refused = call_socket(Path::new(&name), "secret-token", "x", &json!({}));
    assert!(refused.text().contains("token was not sent"), "{refused:?}");
    // When the client hung up before the squatter called `accept`, the listener drops that
    // connection and waits for the next one; empty probe connections end that wait.
    let started = Instant::now();
    let bytes = loop {
        match received_rx.recv_timeout(Duration::from_millis(100)) {
            Ok(received) => break received?,
            Err(mpsc::RecvTimeoutError::Timeout) if started.elapsed() < DEADLINE => {
                drop(
                    std::fs::OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&name),
                );
            }
            Err(error) => return Err(error.into()),
        }
    };
    assert!(
        bytes.is_empty(),
        "the squatter received {} bytes",
        bytes.len()
    );
    Ok(())
}

#[test]
fn the_stdio_bridge_forwards_tool_calls_to_the_pipe() -> TestResult {
    let (mut server, token) = start(echo())?;
    let bridge = BridgeConfig {
        socket: Some(server.socket_path().to_path_buf()),
        token: Some(token),
        access: ToolAccess::INSPECT,
        delegate_wait: Duration::from_secs(5),
    };
    let line = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": { "name": TOOL_LIST_ACTIVE_AGENTS, "arguments": {} },
    })
    .to_string();
    let reply = bridge.handle(&line).ok_or("no reply")?;
    assert_eq!(
        reply.pointer("/result/isError"),
        Some(&json!(false)),
        "{reply}"
    );
    assert_eq!(
        reply.pointer("/result/content/0/text"),
        Some(&json!(format!("claude-1:{TOOL_LIST_ACTIVE_AGENTS}")))
    );
    server.stop();
    Ok(())
}

#[test]
fn setup_tools_follow_the_tokens_tool_groups() -> TestResult {
    let tokens = Arc::new(TokenStore::new(true));
    let inspect = tokens.register(caller("claude-1"))?;
    let proposer = tokens.register(CallerIdentity {
        access: ToolAccess {
            inspect: false,
            delegate: false,
            propose: true,
            propose_mcp: false,
            live: false,
        },
        ..caller("codex-1")
    })?;
    let mut server = McpSocketServer::start_default(Arc::clone(&tokens), echo())?;
    let path = server.socket_path().to_path_buf();

    for tool in [TOOL_GET_SETTINGS, TOOL_OPEN_SETTINGS] {
        let outcome = call_socket(&path, &inspect, tool, &json!({}));
        assert_eq!(outcome, ToolCallOutcome::Ok(format!("claude-1:{tool}")));
        let refused = call_socket(&path, &proposer, tool, &json!({}));
        assert!(refused.text().contains("not available"), "{refused:?}");
    }
    let refused = call_socket(&path, &inspect, TOOL_PROPOSE_CHANGES, &json!({}));
    assert!(refused.text().contains("not available"), "{refused:?}");
    let allowed = call_socket(&path, &proposer, TOOL_PROPOSE_CHANGES, &json!({}));
    assert_eq!(
        allowed,
        ToolCallOutcome::Ok(format!("codex-1:{TOOL_PROPOSE_CHANGES}"))
    );
    server.stop();
    Ok(())
}

#[test]
fn a_proposal_may_outlast_the_io_timeout_while_the_user_decides() -> TestResult {
    let tokens = Arc::new(TokenStore::new(true));
    let token = tokens.register(CallerIdentity {
        access: ToolAccess {
            inspect: false,
            delegate: false,
            propose: true,
            propose_mcp: false,
            live: false,
        },
        ..caller("claude-1")
    })?;
    let decide_after = SOCKET_IO_TIMEOUT + Duration::from_secs(1);
    let handler: ToolHandler = Arc::new(move |_, _, _| {
        thread::sleep(decide_after);
        ToolCallOutcome::Ok(String::from("approved"))
    });
    let mut server = McpSocketServer::start_default(tokens, handler)?;
    let bridge = BridgeConfig {
        socket: Some(server.socket_path().to_path_buf()),
        token: Some(token),
        access: ToolAccess {
            inspect: false,
            delegate: false,
            propose: true,
            propose_mcp: false,
            live: false,
        },
        delegate_wait: Duration::from_secs(1),
    };
    let line = json!({
        "jsonrpc": "2.0",
        "id": 9,
        "method": "tools/call",
        "params": { "name": TOOL_PROPOSE_CHANGES, "arguments": { "changes": [] } },
    })
    .to_string();
    let reply = bounded("the proposal", move || bridge.handle(&line))?.ok_or("no reply")?;
    assert_eq!(
        reply.pointer("/result/isError"),
        Some(&json!(false)),
        "{reply}"
    );
    assert_eq!(
        reply.pointer("/result/content/0/text"),
        Some(&json!("approved"))
    );
    server.stop();
    Ok(())
}
