//! Pure-Rust newline-delimited JSON-RPC 2.0 transport over subprocess `stdin`/`stdout`.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use serde_json::{Value, json};
use tracing::{debug, trace, warn};

use crate::AgentError;
use crate::cpu_priority::CpuPriority;
use crate::kept::KeptChild;
use crate::lossy_lines::lossy_lines;
use creso_core::search_path::enriched_path;

/// Incoming server-initiated JSON-RPC messages and process lifecycle events.
#[derive(Debug, Clone)]
pub(crate) enum IncomingRpc {
    /// Server notification (no `id`, expects no response).
    Notification {
        /// RPC method name.
        method: String,
        /// JSON parameter payload.
        params: Value,
        /// Its place in the agent's output, see [`JsonRpcProcess::call_at`].
        at: u64,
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
    /// Response to a request sent with [`JsonRpcProcess::send_ordered`].
    ///
    /// Queued behind every frame the agent wrote before it, so consumers see a turn's final
    /// notifications before the turn's result.
    Response {
        /// Request ID returned by [`JsonRpcProcess::send_ordered`].
        id: u64,
        /// The `result` payload, or the formatted JSON-RPC error.
        outcome: Result<Value, String>,
    },
    /// Diagnostic line emitted on the child's `stderr`.
    StderrLine(String),
    /// The child process stdout closed and the process terminated.
    Exited(Option<i32>),
}

/// The result of a request and its place in the agent's output.
type Answer = Result<(Value, u64), AgentError>;

/// Where the stdout reader delivers the response to an outstanding request.
#[derive(Debug)]
enum Waiter {
    /// A thread blocks on the matching [`PendingCall`].
    Blocking(mpsc::SyncSender<Answer>),
    /// The response is queued on the incoming stream as [`IncomingRpc::Response`].
    Ordered,
}

type PendingMap = Arc<Mutex<HashMap<u64, Waiter>>>;

/// A request already written to the child process, with its response still pending.
pub(super) struct PendingCall {
    id: u64,
    method: String,
    receiver: mpsc::Receiver<Answer>,
    pending: PendingMap,
}

impl PendingCall {
    fn wait(self, timeout: Duration) -> Answer {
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

/// Which processes [`JsonRpcProcess::abort`] kills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopScope {
    /// Only the agent (closing or parking a chat). Processes it started keep running, as they
    /// would after the agent exits on its own.
    Agent,
    /// The agent and every helper still in its process group (quitting CresoEdit).
    AgentAndHelpers,
}

/// Thread-safe handle to a running JSON-RPC 2.0 child process.
#[derive(Debug, Clone)]
pub(crate) struct JsonRpcProcess {
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    child: Arc<Mutex<Option<KeptChild>>>,
    pending: PendingMap,
    next_id: Arc<AtomicU64>,
    /// Set by [`Self::abort`]: the session was closed and no longer reports what happens.
    aborted: Arc<AtomicBool>,
    /// The process group the child leads (its pid at spawn), which also holds its helpers.
    group: Option<u32>,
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
        let remote = crate::remote::agent_command(binary, args, cwd, env_overrides);
        // `ssh` only carries the connection to an agent on another computer.
        let priority = if remote.is_some() {
            CpuPriority::Inherited
        } else {
            CpuPriority::of_agents()
        };
        let mut cmd = match remote {
            Some(remote) => {
                let mut cmd = remote?;
                cmd.stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());
                // Stopping the group also stops the `ssh` process and with it the remote agent.
                #[cfg(unix)]
                std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
                cmd
            }
            None => build_command(binary, args, cwd, env_overrides, priority),
        };
        let mut child = crate::kept::spawn(&mut cmd)?;
        // Both commands above make the child the leader of a new process group.
        let group = cfg!(unix).then(|| child.id());
        #[cfg(unix)]
        priority.apply_to_group(child.id());
        let stdin = child.stdin.take();
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| AgentError::Protocol(String::from("subprocess stdout unavailable")))?;
        let stderr = child.stderr.take();

        let child_arc = Arc::new(Mutex::new(Some(child)));
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let (incoming_tx, incoming_rx) = async_channel::unbounded();

        // Closed once the stderr reader is done, so its last lines precede `Exited`.
        let (stderr_done_tx, stderr_done) = mpsc::channel::<()>();
        if let Some(stderr_pipe) = stderr {
            let tx_err = incoming_tx.clone();
            let started = thread::Builder::new()
                .name(String::from("creso-rpc-stderr"))
                .spawn(move || {
                    let _done = stderr_done_tx;
                    for line in lossy_lines(stderr_pipe) {
                        trace!(stderr = %line, "agent stderr");
                        let _ = tx_err.send_blocking(IncomingRpc::StderrLine(line));
                    }
                });
            if let Err(err) = started {
                warn!(%err, "Could not read the messages of an agent");
            }
        }

        let pending_reader = Arc::clone(&pending);
        let child_reader = Arc::clone(&child_arc);
        let started = thread::Builder::new()
            .name(String::from("creso-rpc-stdout"))
            .spawn(move || {
                read_stdout_loop(stdout, &pending_reader, &incoming_tx);
                let exit_code = wait_child_exit(&child_reader, EXIT_GRACE_AFTER_EOF);
                // A process that left stderr open to a child of its own must not hold up `Exited`.
                let _ = stderr_done.recv_timeout(STDERR_DRAIN_AFTER_EXIT);
                fail_all_pending(&pending_reader, exit_code);
                let _ = incoming_tx.send_blocking(IncomingRpc::Exited(exit_code));
            });
        if let Err(err) = started {
            // Nobody would read its answers.
            let child = child_arc.lock().ok().and_then(|mut child| child.take());
            if let Some(mut child) = child {
                let _ = child.kill();
                let _ = child.wait();
            }
            return Err(err.into());
        }

        Ok((
            Self {
                stdin: Arc::new(Mutex::new(stdin)),
                child: child_arc,
                pending,
                next_id: Arc::new(AtomicU64::new(1)),
                aborted: Arc::new(AtomicBool::new(false)),
                group,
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
        self.call_at(method, params, timeout)
            .map(|(result, _)| result)
    }

    /// Like [`Self::call`], and returns the place of the answer in the agent's output as well.
    ///
    /// Notifications wait on the incoming stream while a call blocks. One with a lower place was
    /// written before the answer, so it can report something the answer already replaced.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError`] on I/O failure, timeout, or JSON-RPC error response.
    pub(super) fn call_at(&self, method: &str, params: &Value, timeout: Duration) -> Answer {
        let (tx, receiver) = mpsc::sync_channel(1);
        let id = self.send_request(method, params, Waiter::Blocking(tx))?;
        PendingCall {
            id,
            method: method.to_owned(),
            receiver,
            pending: Arc::clone(&self.pending),
        }
        .wait(timeout)
    }

    /// Sends a JSON-RPC request without blocking and returns its ID.
    ///
    /// The response arrives as [`IncomingRpc::Response`] on the incoming stream, strictly after
    /// every notification the agent wrote before it. If the process exits first, only
    /// [`IncomingRpc::Exited`] follows.
    ///
    /// # Errors
    ///
    /// Returns [`AgentError`] if writing to subprocess `stdin` fails.
    pub(super) fn send_ordered(&self, method: &str, params: &Value) -> Result<u64, AgentError> {
        self.send_request(method, params, Waiter::Ordered)
    }

    fn send_request(
        &self,
        method: &str,
        params: &Value,
        waiter: Waiter,
    ) -> Result<u64, AgentError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.pending
            .lock()
            .map_err(|_| AgentError::Protocol(String::from("pending RPC lock poisoned")))?
            .insert(id, waiter);

        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        if let Err(err) = self.write_message(&payload) {
            if let Ok(mut pending) = self.pending.lock() {
                pending.remove(&id);
            }
            return Err(err);
        }
        Ok(id)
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

    /// Kills the subprocess (with its helpers, depending on `scope`) without waiting for it, so
    /// any thread can call it while another one is blocked in a request to the agent.
    ///
    /// Requests still waiting for an answer fail right away. Whoever reads the exit next reaps
    /// the process: the session's own [`Self::shutdown`] or the stdout reader. Afterwards
    /// [`Self::was_aborted`] tells the session to report nothing more.
    pub(crate) fn abort(&self, scope: StopScope) {
        self.aborted.store(true, Ordering::Release);
        // Only signals while the child is not reaped yet, so its pid and group cannot have been
        // reused by an unrelated process.
        if let Ok(mut child_guard) = self.child.lock()
            && let Some(child) = child_guard.as_mut()
        {
            match scope {
                StopScope::Agent => _ = child.kill(),
                StopScope::AgentAndHelpers => kill_process_tree(child),
            }
        }
        fail_all_pending(&self.pending, None);
    }

    /// Whether [`Self::abort`] stopped this process because its session was closed.
    pub(crate) fn was_aborted(&self) -> bool {
        self.aborted.load(Ordering::Acquire)
    }

    /// Process ID of the child while it was neither reaped nor shut down.
    #[cfg(all(test, unix))]
    pub(crate) fn pid(&self) -> Option<u32> {
        self.child.lock().ok()?.as_ref().map(|child| child.id())
    }

    /// The process group the agent was started in; its helpers stay in it after the agent ends.
    pub(crate) const fn process_group(&self) -> Option<u32> {
        self.group
    }

    /// Whether the process was neither reaped nor shut down yet.
    pub(crate) fn is_running(&self) -> bool {
        self.child.lock().is_ok_and(|child| child.is_some())
    }

    fn write_message(&self, value: &Value) -> Result<(), AgentError> {
        let line = serde_json::to_string(value)?;
        if tracing::enabled!(tracing::Level::TRACE) {
            // MCP server environments may hold secrets.
            if let Some(redacted) = crate::mcp::redact_message(value) {
                trace!(rpc_out = %redacted, "-> agent");
            } else {
                trace!(rpc_out = %line, "-> agent");
            }
        }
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
    for (at, raw_line) in (1_u64..).zip(lossy_lines(stdout)) {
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
                    at,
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
                            Err(format!("[{code}] {msg}"))
                        },
                    );

                    let waiter = pending
                        .lock()
                        .ok()
                        .and_then(|mut guard| guard.remove(&numeric_id));
                    match waiter {
                        Some(Waiter::Blocking(waiter)) => {
                            let _ = waiter.send(
                                outcome
                                    .map(|result| (result, at))
                                    .map_err(AgentError::Protocol),
                            );
                        }
                        Some(Waiter::Ordered) => {
                            let _ = incoming_tx.send_blocking(IncomingRpc::Response {
                                id: numeric_id,
                                outcome,
                            });
                        }
                        None => {}
                    }
                }
            }
            (None, None) => {
                warn!(payload = %trimmed, "Unrecognized JSON-RPC frame");
            }
        }
    }
}

fn build_command(
    binary: &Path,
    args: &[&str],
    cwd: &Path,
    env_overrides: &[(String, String)],
    priority: CpuPriority,
) -> Command {
    let mut cmd = Command::new(binary);
    priority.set_creation_flags(&mut cmd);
    creso_core::child_env::sanitize(&mut cmd);
    cmd.args(args)
        .current_dir(cwd)
        .env("PATH", enriched_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    creso_core::child_env::apply(&mut cmd, env_overrides);
    // Its own process group holds the agent and every helper it starts for this session, so
    // quitting CresoEdit can stop them all (`StopScope::AgentAndHelpers`). Shared services that
    // detach into their own session (`setsid`) leave the group and keep running.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd
}

/// Sends `SIGKILL` to `child` and to every process still in its process group, without waiting.
/// On Windows it ends `child` and every process it started (`taskkill /T`).
fn kill_process_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};

        // The group was created with the child as its leader (`build_command`).
        if let Some(group) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
    #[cfg(windows)]
    creso_core::process_tree::end(child);
    let _ = child.kill();
}

/// How long an agent may keep running after closing its stdout before it is killed.
///
/// Without stdout the agent can no longer answer, so a process that outlives this grace
/// period would only keep its own children alive.
const EXIT_GRACE_AFTER_EOF: Duration = Duration::from_secs(5);

/// How long the exit report waits for the last stderr lines of an exited agent.
const STDERR_DRAIN_AFTER_EXIT: Duration = Duration::from_millis(500);

/// Longest pause between two exit checks while the process is still running.
const EXIT_POLL_MAX: Duration = Duration::from_millis(100);

/// Waits for the child to exit after its stdout closed and returns its exit code.
///
/// Never blocks while holding the child lock, so [`JsonRpcProcess::shutdown`] can always take
/// the child and kill it. Returns `None` right away once `shutdown` has taken the child. A child
/// still running after `grace` is killed.
fn wait_child_exit(child_arc: &Mutex<Option<KeptChild>>, grace: Duration) -> Option<i32> {
    let started = Instant::now();
    let mut pause = Duration::from_millis(5);
    loop {
        {
            let mut guard = child_arc.lock().ok()?;
            // `None`: `shutdown()` already took the child, killed it, and reaps it.
            let child = guard.as_mut()?;
            match child.try_wait() {
                Ok(Some(status)) => {
                    guard.take();
                    return status.code();
                }
                Ok(None) if started.elapsed() < grace => {}
                result => {
                    if let Err(err) = result {
                        warn!(error = %err, "Could not check whether the agent exited; killing it");
                    } else {
                        warn!("Agent kept running after closing stdout; killing it");
                    }
                    let mut child = guard.take()?;
                    drop(guard);
                    let _ = child.kill();
                    return child.wait().ok().and_then(|status| status.code());
                }
            }
        }
        thread::sleep(pause);
        pause = pause.saturating_mul(2).min(EXIT_POLL_MAX);
    }
}

fn fail_all_pending(pending: &PendingMap, exit_code: Option<i32>) {
    let detail = exit_code.map_or_else(
        || String::from("terminated"),
        |code| format!("exit code {code}"),
    );
    if let Ok(mut guard) = pending.lock() {
        // Ordered requests learn about the exit from the `Exited` frame that follows.
        for (_, waiter) in guard.drain() {
            if let Waiter::Blocking(waiter) = waiter {
                let _ = waiter.send(Err(AgentError::ProcessExited(detail.clone())));
            }
        }
    }
}

#[cfg(all(test, windows))]
mod windows_tests;

#[cfg(test)]
mod tests;
