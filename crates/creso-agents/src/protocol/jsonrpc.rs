//! Pure-Rust newline-delimited JSON-RPC 2.0 transport over subprocess `stdin`/`stdout`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use serde_json::{Value, json};
use tracing::{debug, trace, warn};

use crate::AgentError;
use crate::cli_manager::enriched_path_env;

/// Incoming server-initiated JSON-RPC messages and process lifecycle events.
#[derive(Debug, Clone)]
pub(crate) enum IncomingRpc {
    /// Server notification (no `id`, expects no response).
    Notification {
        /// RPC method name.
        method: String,
        /// JSON parameter payload.
        params: Value,
    },
    /// Server-initiated request (has `id`, expects a JSON-RPC response — e.g. approval prompt).
    ServerRequest {
        /// Original JSON-RPC request ID to echo back.
        id: Value,
        /// RPC method name.
        method: String,
        /// JSON parameter payload.
        params: Value,
    },
    /// Diagnostic line emitted on the child's `stderr`.
    StderrLine(String),
    /// The child process stdout closed and the process terminated.
    Exited(Option<i32>),
}

type PendingMap = Arc<Mutex<HashMap<u64, mpsc::SyncSender<Result<Value, AgentError>>>>>;

/// A request already written to the child process, with its response still pending.
pub(super) struct PendingCall {
    id: u64,
    method: String,
    receiver: mpsc::Receiver<Result<Value, AgentError>>,
    pending: PendingMap,
}

impl PendingCall {
    pub(super) fn wait(self, timeout: Duration) -> Result<Value, AgentError> {
        match self.receiver.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(AgentError::Timeout(self.method.clone())),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(AgentError::ProcessExited(format!(
                "while calling {}",
                self.method
            ))),
        }
    }
}

impl Drop for PendingCall {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(&self.id);
        }
    }
}

/// Thread-safe handle to a running JSON-RPC 2.0 child process.
#[derive(Debug, Clone)]
pub(crate) struct JsonRpcProcess {
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    child: Arc<Mutex<Option<Child>>>,
    pending: PendingMap,
    next_id: Arc<AtomicU64>,
}

impl JsonRpcProcess {
    /// Spawns a JSON-RPC 2.0 subprocess with piped stdio and background reader threads.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError::Io`] if launching the binary or acquiring stdio pipes fails.
    pub(crate) fn spawn(
        binary: &Path,
        args: &[&str],
        cwd: &Path,
        env_overrides: &[(String, String)],
    ) -> Result<(Self, Receiver<IncomingRpc>), AgentError> {
        let mut cmd = Command::new(binary);
        cmd.args(args)
            .current_dir(cwd)
            .env("PATH", enriched_path_env())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in env_overrides {
            cmd.env(key, value);
        }

        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take();
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| AgentError::Protocol(String::from("subprocess stdout unavailable")))?;
        let stderr = child.stderr.take();

        let child_arc = Arc::new(Mutex::new(Some(child)));
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let (incoming_tx, incoming_rx) = async_channel::unbounded();

        if let Some(stderr_pipe) = stderr {
            let tx_err = incoming_tx.clone();
            let _ = thread::Builder::new()
                .name(String::from("creso-rpc-stderr"))
                .spawn(move || {
                    for line in BufReader::new(stderr_pipe).lines().map_while(Result::ok) {
                        trace!(stderr = %line, "agent stderr");
                        let _ = tx_err.send_blocking(IncomingRpc::StderrLine(line));
                    }
                });
        }

        let pending_reader = Arc::clone(&pending);
        let child_reader = Arc::clone(&child_arc);
        let _ = thread::Builder::new()
            .name(String::from("creso-rpc-stdout"))
            .spawn(move || {
                read_stdout_loop(stdout, &pending_reader, &incoming_tx);
                let exit_code = wait_child_exit(&child_reader);
                fail_all_pending(&pending_reader, exit_code);
                let _ = incoming_tx.send_blocking(IncomingRpc::Exited(exit_code));
            });

        Ok((
            Self {
                stdin: Arc::new(Mutex::new(stdin)),
                child: child_arc,
                pending,
                next_id: Arc::new(AtomicU64::new(1)),
            },
            incoming_rx,
        ))
    }

    /// Sends a JSON-RPC request and blocks until a matching response arrives or `timeout` elapses.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError`] on I/O failure, timeout, or JSON-RPC error response.
    pub(crate) fn call(
        &self,
        method: &str,
        params: &Value,
        timeout: Duration,
    ) -> Result<Value, AgentError> {
        self.begin_call(method, params)?.wait(timeout)
    }

    pub(super) fn begin_call(
        &self,
        method: &str,
        params: &Value,
    ) -> Result<PendingCall, AgentError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut guard = self
                .pending
                .lock()
                .map_err(|_| AgentError::Protocol(String::from("pending RPC lock poisoned")))?;
            guard.insert(id, tx);
        }

        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let call = PendingCall {
            id,
            method: method.to_owned(),
            receiver: rx,
            pending: Arc::clone(&self.pending),
        };
        self.write_message(&payload)?;
        Ok(call)
    }

    /// Sends a JSON-RPC notification (no response expected).
    ///
    /// # Errors
    ///
    /// Returns [`AgentError`] if writing to subprocess `stdin` fails.
    pub(crate) fn notify(&self, method: &str, params: &Value) -> Result<(), AgentError> {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        self.write_message(&payload)
    }

    /// Sends a successful JSON-RPC response to a server-initiated request.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError`] if writing to subprocess `stdin` fails.
    pub(crate) fn respond_ok(&self, id: &Value, result: &Value) -> Result<(), AgentError> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result,
        });
        self.write_message(&payload)
    }

    /// Sends an error JSON-RPC response to a server-initiated request.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError`] if writing to subprocess `stdin` fails.
    pub(crate) fn respond_error(
        &self,
        id: &Value,
        code: i64,
        message: &str,
    ) -> Result<(), AgentError> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": code,
                "message": message,
            }
        });
        self.write_message(&payload)
    }

    /// Terminates the underlying subprocess cleanly.
    pub(crate) fn shutdown(&self) {
        if let Ok(mut stdin_guard) = self.stdin.lock() {
            let _ = stdin_guard.take();
        }
        if let Ok(mut child_guard) = self.child.lock()
            && let Some(mut child) = child_guard.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn write_message(&self, value: &Value) -> Result<(), AgentError> {
        let line = serde_json::to_string(value)?;
        trace!(rpc_out = %line, "-> agent");
        let mut guard = self
            .stdin
            .lock()
            .map_err(|_| AgentError::Protocol(String::from("stdin lock poisoned")))?;
        let Some(stdin) = guard.as_mut() else {
            return Err(AgentError::ProcessExited(String::from("stdin closed")));
        };
        stdin.write_all(line.as_bytes())?;
        stdin.write_all(b"\n")?;
        stdin.flush()?;
        Ok(())
    }
}

fn read_stdout_loop<R: std::io::Read>(
    stdout: R,
    pending: &PendingMap,
    incoming_tx: &Sender<IncomingRpc>,
) {
    for raw_line in BufReader::new(stdout).lines().map_while(Result::ok) {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        trace!(rpc_in = %trimmed, "<- agent");
        let parsed: Value = match serde_json::from_str(trimmed) {
            Ok(val) => val,
            Err(err) => {
                debug!(line = %trimmed, error = %err, "Ignoring non-JSON line on agent stdout");
                continue;
            }
        };

        let has_method = parsed.get("method").and_then(Value::as_str);
        let id = parsed.get("id").cloned();

        match (has_method, id) {
            (Some(method), Some(req_id)) => {
                let params = parsed.get("params").cloned().unwrap_or(Value::Null);
                let _ = incoming_tx.send_blocking(IncomingRpc::ServerRequest {
                    id: req_id,
                    method: method.to_owned(),
                    params,
                });
            }
            (Some(method), None) => {
                let params = parsed.get("params").cloned().unwrap_or(Value::Null);
                let _ = incoming_tx.send_blocking(IncomingRpc::Notification {
                    method: method.to_owned(),
                    params,
                });
            }
            (None, Some(resp_id)) => {
                if let Some(numeric_id) = resp_id
                    .as_u64()
                    .or_else(|| resp_id.as_str().and_then(|s| s.parse::<u64>().ok()))
                {
                    let outcome = parsed.get("error").map_or_else(
                        || Ok(parsed.get("result").cloned().unwrap_or(Value::Null)),
                        |err_obj| {
                            let code = err_obj
                                .get("code")
                                .and_then(Value::as_i64)
                                .unwrap_or(-32000);
                            let msg = err_obj
                                .get("message")
                                .and_then(Value::as_str)
                                .unwrap_or("unknown JSON-RPC error");
                            Err(AgentError::Protocol(format!("[{code}] {msg}")))
                        },
                    );

                    if let Ok(mut guard) = pending.lock()
                        && let Some(waiter) = guard.remove(&numeric_id)
                    {
                        let _ = waiter.send(outcome);
                    }
                }
            }
            (None, None) => {
                warn!(payload = %trimmed, "Unrecognized JSON-RPC frame");
            }
        }
    }
}

fn wait_child_exit(child_arc: &Arc<Mutex<Option<Child>>>) -> Option<i32> {
    let mut guard = child_arc.lock().ok()?;
    let mut child = guard.take()?;
    child.wait().ok().and_then(|status| status.code())
}

fn fail_all_pending(pending: &PendingMap, exit_code: Option<i32>) {
    let detail = exit_code.map_or_else(
        || String::from("terminated"),
        |code| format!("exit code {code}"),
    );
    if let Ok(mut guard) = pending.lock() {
        for (_, waiter) in guard.drain() {
            let _ = waiter.send(Err(AgentError::ProcessExited(detail.clone())));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    fn pending_call(
        pending: &PendingMap,
        id: u64,
        method: &str,
    ) -> Result<PendingCall, AgentError> {
        let (sender, receiver) = mpsc::sync_channel(1);
        pending
            .lock()
            .map_err(|_| AgentError::Protocol("test pending lock poisoned".into()))?
            .insert(id, sender);
        Ok(PendingCall {
            id,
            method: method.into(),
            receiver,
            pending: Arc::clone(pending),
        })
    }

    #[test]
    fn buffers_split_frames_and_skips_malformed_or_truncated_lines() -> Result<(), AgentError> {
        let pending = PendingMap::default();
        let call = pending_call(&pending, 7, "status")?;
        let (tx, rx) = async_channel::unbounded();
        let first = b"\nstartup log\n{\"id\":7,\n{\"method\":\"up".as_slice();
        let second = concat!(
            "date\",\"params\":{\"text\":\"one\\ntwo\"}}\r\n",
            "{\"method\":\"approve\",\"id\":\"server-1\"}\n",
            "{\"id\":7,\"result\":\"ready\"}\n",
            "{\"method\":\"truncated",
        );
        read_stdout_loop(first.chain(second.as_bytes()), &pending, &tx);

        assert!(matches!(
            rx.try_recv(),
            Ok(IncomingRpc::Notification { method, params })
                if method == "update" && params == json!({"text": "one\ntwo"})
        ));
        assert!(matches!(
            rx.try_recv(),
            Ok(IncomingRpc::ServerRequest { method, id, params })
                if method == "approve" && id == "server-1" && params.is_null()
        ));
        assert!(rx.is_empty());
        assert_eq!(call.wait(Duration::ZERO)?, json!("ready"));
        Ok(())
    }

    #[test]
    fn correlates_out_of_order_responses_and_delivers_rpc_errors() -> Result<(), AgentError> {
        let pending = PendingMap::default();
        let first = pending_call(&pending, 1, "first")?;
        let second = pending_call(&pending, 2, "second")?;
        let (tx, rx) = async_channel::unbounded();
        let frames = concat!(
            "{\"id\":\"2\",\"error\":{\"code\":-32601,\"message\":\"method not found\"}}\n",
            "{\"id\":99,\"result\":\"unrelated\"}\n",
            "{\"id\":2,\"result\":\"duplicate\"}\n",
            "{\"id\":1,\"result\":{\"ok\":true}}\n",
        );
        read_stdout_loop(frames.as_bytes(), &pending, &tx);

        assert_eq!(first.wait(Duration::ZERO)?, json!({"ok": true}));
        assert!(matches!(
            second.wait(Duration::ZERO),
            Err(AgentError::Protocol(message)) if message == "[-32601] method not found"
        ));
        assert!(rx.is_empty());
        Ok(())
    }

    #[test]
    fn timeout_and_process_exit_clear_pending_calls() -> Result<(), AgentError> {
        let pending = PendingMap::default();
        let timed_out = pending_call(&pending, 1, "slow")?;
        let exited = pending_call(&pending, 2, "running")?;

        assert!(matches!(
            timed_out.wait(Duration::ZERO),
            Err(AgentError::Timeout(method)) if method == "slow"
        ));
        assert!(
            pending
                .lock()
                .is_ok_and(|calls| { calls.len() == 1 && calls.contains_key(&2) })
        );

        fail_all_pending(&pending, Some(17));
        assert!(matches!(
            exited.wait(Duration::ZERO),
            Err(AgentError::ProcessExited(detail)) if detail == "exit code 17"
        ));
        assert!(pending.lock().is_ok_and(|calls| calls.is_empty()));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn writes_one_line_per_message_and_flushes_to_subprocess()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let (process, incoming) = JsonRpcProcess::spawn(
            Path::new("/bin/sh"),
            &[
                "-c",
                r#"for i in 1 2; do IFS= read -r line || exit 1; printf '%s\n' "$line"; done"#,
            ],
            dir.path(),
            &[],
        )?;
        let params = json!({"text": "first\nsecond"});
        let call = process.begin_call("write", &params)?;
        process.notify("done", &Value::Null)?;

        assert!(matches!(
            call.wait(Duration::from_secs(5)),
            Err(AgentError::ProcessExited(detail)) if detail == "exit code 0"
        ));
        assert!(matches!(
            incoming.try_recv(),
            Ok(IncomingRpc::ServerRequest { id, method, params: echoed })
                if id == 1 && method == "write" && echoed == params
        ));
        assert!(matches!(
            incoming.try_recv(),
            Ok(IncomingRpc::Notification { method, params })
                if method == "done" && params.is_null()
        ));
        Ok(())
    }
}
