use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;
use wait_timeout::ChildExt as _;

const HTTP_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_RESPONSE_BYTES: u64 = 512 * 1024;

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

/// Runs a subprocess with `stdin` closed and returns stdout if it exits with status 0 before `timeout`.
pub(crate) fn run_stdout_with_timeout(cmd: &mut Command, timeout: Duration) -> Option<String> {
    creso_core::child_env::sanitize(cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut buf = String::new();
        let _ = stdout.take(MAX_RESPONSE_BYTES).read_to_string(&mut buf);
        buf
    });

    let exited_ok = if let Ok(Some(status)) = child.wait_timeout(timeout) {
        status.success()
    } else {
        let _ = child.kill();
        let _ = child.wait();
        false
    };

    let output = reader.join().unwrap_or_default();
    exited_ok.then_some(output)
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
mod tests {
    use std::process::Command;
    use std::time::Duration;

    use super::run_stdout_with_timeout;

    #[test]
    fn run_stdout_with_timeout_strips_appimage_vars() -> Result<(), Box<dyn std::error::Error>> {
        let script = "for v in ARGV0 APPIMAGE APPDIR OWD CRESO_KEEP; do \
                      eval \"val=\\${$v-__UNSET__}\"; \
                      printf '%s=%s\\n' \"$v\" \"$val\"; \
                      done";
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script]);
        for var in creso_core::child_env::APPIMAGE_VARS {
            cmd.env(var, "/tmp/CresoEdit.AppImage");
        }
        cmd.env("CRESO_KEEP", "ok");

        let stdout = run_stdout_with_timeout(&mut cmd, Duration::from_secs(5))
            .ok_or("probe command failed")?;
        for var in creso_core::child_env::APPIMAGE_VARS {
            let expected = format!("{var}=__UNSET__");
            assert!(
                stdout.lines().any(|line| line == expected),
                "expected `{expected}` in probe output:\n{stdout}"
            );
        }
        assert!(stdout.lines().any(|line| line == "CRESO_KEEP=ok"));
        Ok(())
    }
}
