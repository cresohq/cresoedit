use std::io::{ErrorKind, Read};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;
use wait_timeout::ChildExt as _;

const HTTP_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_RESPONSE_BYTES: u64 = 512 * 1024;
const MAX_STDOUT_BYTES: usize = 512 * 1024;
const READ_CHUNK_BYTES: usize = 16 * 1024;
const MIN_POST_EXIT_DRAIN_GRACE: Duration = Duration::from_millis(50);
const POST_EXIT_DRAIN_GRACE: Duration = Duration::from_millis(250);
#[cfg(unix)]
const POLL_INTERVAL_MIN: Duration = Duration::from_millis(2);
#[cfg(unix)]
const POLL_INTERVAL_MAX: Duration = Duration::from_millis(10);

/// Parsed outcome of a bounded HTTPS JSON request.
#[derive(Debug)]
pub(crate) enum HttpJsonResult {
    Ok(Value),
    Status {
        code: u16,
        retry_after_secs: Option<u64>,
    },
    TransportError,
}

fn build_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(HTTP_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into()
}

/// Performs an HTTPS `GET` expecting a JSON body (capped at 512 KiB).
pub(crate) fn get_json(url: &str, headers: &[(&str, &str)]) -> HttpJsonResult {
    let agent = build_agent();
    let mut request = agent.get(url).header("User-Agent", "CresoEdit");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let Ok(response) = request.call() else {
        return HttpJsonResult::TransportError;
    };
    finish_json_response(response)
}

/// Performs an HTTPS `POST` with a JSON body expecting a JSON response (capped at 512 KiB).
pub(crate) fn post_json(url: &str, headers: &[(&str, &str)], body: &str) -> HttpJsonResult {
    let agent = build_agent();
    let mut request = agent
        .post(url)
        .header("User-Agent", "CresoEdit")
        .header("Content-Type", "application/json");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let Ok(response) = request.send(body) else {
        return HttpJsonResult::TransportError;
    };
    finish_json_response(response)
}

fn finish_json_response(mut response: ureq::http::Response<ureq::Body>) -> HttpJsonResult {
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let retry_after_secs = response
            .headers()
            .get("retry-after")
            .and_then(|val| val.to_str().ok())
            .and_then(parse_retry_after_secs);
        return HttpJsonResult::Status {
            code: status,
            retry_after_secs,
        };
    }
    let mut body = String::new();
    if response
        .body_mut()
        .as_reader()
        .take(MAX_RESPONSE_BYTES)
        .read_to_string(&mut body)
        .is_err()
    {
        return HttpJsonResult::TransportError;
    }
    serde_json::from_str(&body).map_or(HttpJsonResult::TransportError, HttpJsonResult::Ok)
}

pub(crate) fn parse_retry_after_secs(raw: &str) -> Option<u64> {
    raw.trim().parse::<u64>().ok()
}

/// Runs a subprocess with `stdin` closed and returns `stdout` if it exits with status 0 before
/// `timeout`.
///
/// Pipe collection is bounded so a background helper that inherits `stdout` cannot hang the
/// caller after the direct child exits or times out.
pub(crate) fn run_stdout_with_timeout(cmd: &mut Command, timeout: Duration) -> Option<String> {
    creso_core::child_env::sanitize(cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let deadline = Instant::now() + timeout;

    #[cfg(unix)]
    if rustix::io::ioctl_fionbio(&stdout, true).is_ok() {
        return collect_stdout_nonblocking(&mut child, stdout, deadline);
    }

    collect_stdout_threaded(&mut child, stdout, timeout, deadline)
}

#[cfg(unix)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum DrainOutcome {
    Eof,
    WouldBlock,
    MoreData,
}

#[cfg(unix)]
struct NonblockingPipe {
    stdout: ChildStdout,
    output: Vec<u8>,
    scratch: Vec<u8>,
    eof: bool,
}

#[cfg(unix)]
impl NonblockingPipe {
    fn new(stdout: ChildStdout) -> Self {
        Self {
            stdout,
            output: Vec::new(),
            scratch: vec![0_u8; READ_CHUNK_BYTES],
            eof: false,
        }
    }

    /// Drains currently buffered bytes without blocking.
    ///
    /// With `pass_limit = Some(limit)`, returns [`DrainOutcome::MoreData`] after reading at least
    /// `limit` bytes so the caller can re-check child exit and `deadline` (while discarding
    /// overflow past `MAX_STDOUT_BYTES` so a verbose child never stalls on a full pipe). With
    /// `pass_limit = None` (after child exit), stops once `MAX_STDOUT_BYTES`, `WouldBlock`, EOF,
    /// or `deadline` is reached.
    fn drain(&mut self, deadline: Instant, pass_limit: Option<usize>) -> DrainOutcome {
        if self.eof {
            return DrainOutcome::Eof;
        }
        let mut drained = 0_usize;
        loop {
            if pass_limit.is_none() && self.output.len() >= MAX_STDOUT_BYTES {
                return DrainOutcome::WouldBlock;
            }
            if Instant::now() >= deadline {
                return DrainOutcome::WouldBlock;
            }
            match self.stdout.read(&mut self.scratch) {
                Ok(n) if n > 0 => {
                    if let Some(chunk) = self.scratch.get(..n) {
                        append_capped(&mut self.output, chunk);
                    }
                    drained = drained.saturating_add(n);
                    if pass_limit.is_some_and(|limit| drained >= limit) {
                        return DrainOutcome::MoreData;
                    }
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => {
                    return DrainOutcome::WouldBlock;
                }
                Ok(_) | Err(_) => {
                    self.eof = true;
                    return DrainOutcome::Eof;
                }
            }
        }
    }

    fn into_string(self) -> String {
        bytes_into_string(self.output)
    }
}

/// Polls a non-blocking `stdout` pipe alongside `child` so the pipe read end closes immediately
/// when `child` exits or times out, even if a background helper inherited `stdout`.
#[cfg(unix)]
fn collect_stdout_nonblocking(
    child: &mut Child,
    stdout: ChildStdout,
    deadline: Instant,
) -> Option<String> {
    const PASS_LIMIT: usize = 64 * 1024;

    let mut pipe = NonblockingPipe::new(stdout);
    let mut poll_interval = POLL_INTERVAL_MIN;

    loop {
        let outcome = pipe.drain(deadline, Some(PASS_LIMIT));
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let post_exit_deadline = Instant::now() + POST_EXIT_DRAIN_GRACE;
                let _ = pipe.drain(post_exit_deadline, None);
                return Some(pipe.into_string());
            }
            Ok(None) => {}
            Err(_) => {
                kill_and_reap(child);
                return None;
            }
        }

        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            kill_and_reap(child);
            return None;
        }

        if outcome == DrainOutcome::MoreData {
            poll_interval = POLL_INTERVAL_MIN;
            continue;
        }

        thread::sleep(poll_interval.min(remaining));
        poll_interval = (poll_interval * 2).min(POLL_INTERVAL_MAX);
    }
}

/// Fallback pipe collector used when non-blocking mode is unavailable.
///
/// Never performs an unbounded `join` on the reader thread: pipe draining is bounded by a
/// post-exit deadline, and failed or timed-out children return immediately without waiting on
/// helpers that inherited `stdout`.
fn collect_stdout_threaded(
    child: &mut Child,
    mut stdout: ChildStdout,
    timeout: Duration,
    deadline: Instant,
) -> Option<String> {
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let _ = thread::spawn(move || {
        let mut scratch = vec![0_u8; READ_CHUNK_BYTES];
        let mut sent = 0_usize;
        loop {
            match stdout.read(&mut scratch) {
                Ok(n) if n > 0 => {
                    let remaining_cap = MAX_STDOUT_BYTES.saturating_sub(sent);
                    let to_send = remaining_cap.min(n);
                    if to_send != 0
                        && let Some(chunk) = scratch.get(..to_send)
                    {
                        sent = sent.saturating_add(chunk.len());
                        if tx.send(chunk.to_vec()).is_err() {
                            break;
                        }
                    }
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Ok(_) | Err(_) => break,
            }
        }
    });

    let Ok(Some(status)) = child.wait_timeout(timeout) else {
        kill_and_reap(child);
        return None;
    };

    if !status.success() {
        return None;
    }

    let remaining = deadline.saturating_duration_since(Instant::now());
    let min_drain = timeout.min(MIN_POST_EXIT_DRAIN_GRACE);
    let max_drain = timeout.min(POST_EXIT_DRAIN_GRACE);
    let drain_budget = remaining.clamp(min_drain, max_drain);
    let drain_deadline = Instant::now() + drain_budget;
    let mut output = Vec::new();
    while output.len() < MAX_STDOUT_BYTES {
        let wait = drain_deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(chunk) => append_capped(&mut output, &chunk),
            Err(mpsc::RecvTimeoutError::Timeout | mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    Some(bytes_into_string(output))
}

fn append_capped(output: &mut Vec<u8>, chunk: &[u8]) {
    let remaining_cap = MAX_STDOUT_BYTES.saturating_sub(output.len());
    let to_copy = remaining_cap.min(chunk.len());
    if let Some(prefix) = chunk.get(..to_copy) {
        output.extend_from_slice(prefix);
    }
}

fn bytes_into_string(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes)
        .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned())
}

fn kill_and_reap(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Current Unix timestamp in seconds.
pub(crate) fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Decodes the JSON payload section of a JWT without verifying its signature.
pub(crate) fn jwt_claims(token: &str) -> Option<Value> {
    let payload_b64 = token.split('.').nth(1)?;
    let trimmed = payload_b64.trim_end_matches('=');
    let bytes = URL_SAFE_NO_PAD.decode(trimmed).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Returns `true` when `token` is a JWT whose `exp` claim is at or before `now_secs`.
pub(crate) fn jwt_is_lapsed(token: &str, now_secs: u64) -> bool {
    let Some(claims) = jwt_claims(token) else {
        return false;
    };
    let Some(exp) = claims.get("exp").and_then(Value::as_u64) else {
        return false;
    };
    exp > 0 && exp <= now_secs
}

/// Extracts a non-empty `email` claim from a JWT, if present.
pub(crate) fn jwt_email(token: &str) -> Option<String> {
    jwt_claims(token)?
        .get("email")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|email| !email.is_empty())
        .map(ToOwned::to_owned)
}

/// Reads and parses a JSON file from disk, returning `None` on any I/O or syntax error.
pub(crate) fn read_json_file(path: &std::path::Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Looks up an environment variable in `extra_env` first, then the process environment.
pub(crate) fn env_var(extra_env: &[(String, String)], key: &str) -> Option<String> {
    if let Some((_, val)) = extra_env.iter().rev().find(|(k, _)| k == key) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    std::env::var(key)
        .ok()
        .map(|val| val.trim().to_owned())
        .filter(|val| !val.is_empty())
}

/// Normalizes an ISO-8601 string or epoch timestamp (seconds/milliseconds) into a trimmed string
/// that [`crate::UsageWindow`] can parse.
pub(crate) fn normalize_reset_value(value: Option<&Value>) -> Option<String> {
    let val = value?;
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    if let Some(n) = val.as_u64() {
        return (n > 0).then(|| n.to_string());
    }
    if let Some(f) = val.as_f64()
        && f.is_finite()
        && f > 0.0
    {
        return Some(format!("{f:.0}"));
    }
    None
}

#[cfg(all(test, unix))]
mod tests;
