//! Device session tokens: reading them from requests and building the session cookie.

use axum::http::{HeaderMap, header};

use crate::auth::AuthenticatedDevice;
use crate::state::RemoteBridge;

/// Cookie name used to store the paired device token in browser/PWA clients.
const SESSION_COOKIE_NAME: &str = "creso_remote_token";

/// One year in seconds for persistent paired-device cookies.
const COOKIE_MAX_AGE_SECS: u64 = 31_536_000;

/// Returns the paired device a request's bearer token or session cookie belongs to.
pub(super) fn authenticate(
    bridge: &RemoteBridge,
    headers: &HeaderMap,
) -> Option<AuthenticatedDevice> {
    let token = extract_bearer_token(headers).or_else(|| extract_cookie_token(headers))?;
    bridge.verify_token(token)
}

fn extract_bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let stripped = raw.strip_prefix("Bearer ")?.trim();
    if stripped.is_empty() {
        None
    } else {
        Some(stripped)
    }
}

fn extract_cookie_token(headers: &HeaderMap) -> Option<&str> {
    for val in headers.get_all(header::COOKIE) {
        let Ok(raw) = val.to_str() else {
            continue;
        };
        for pair in raw.split(';') {
            let trimmed = pair.trim();
            if let Some(rest) = trimmed.strip_prefix(SESSION_COOKIE_NAME)
                && let Some(token) = rest.strip_prefix('=')
                && !token.is_empty()
            {
                return Some(token.trim());
            }
        }
    }
    None
}

/// `Set-Cookie` value that stores the device token for a year.
pub(super) fn build_session_cookie(token: &str, secure: bool) -> String {
    let secure_attr = if secure { " Secure;" } else { "" };
    format!(
        "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Strict;{secure_attr} Path=/; Max-Age={COOKIE_MAX_AGE_SECS}"
    )
}

/// `Set-Cookie` value that deletes the device token.
pub(super) fn build_clear_cookie(secure: bool) -> String {
    let secure_attr = if secure { " Secure;" } else { "" };
    format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Strict;{secure_attr} Path=/; Max-Age=0")
}

/// Whether the client reached the server over HTTPS (directly configured or via a proxy).
pub(super) fn is_https_request(headers: &HeaderMap, public_url_is_https: bool) -> bool {
    if public_url_is_https {
        return true;
    }
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|proto| {
            proto
                .split(',')
                .next()
                .is_some_and(|first| first.trim().eq_ignore_ascii_case("https"))
        })
}

#[cfg(test)]
mod tests {
    use super::{build_clear_cookie, build_session_cookie};

    #[test]
    fn cookies_keep_their_attributes() {
        assert_eq!(
            build_session_cookie("abc", false),
            "creso_remote_token=abc; HttpOnly; SameSite=Strict; Path=/; Max-Age=31536000"
        );
        assert_eq!(
            build_session_cookie("abc", true),
            "creso_remote_token=abc; HttpOnly; SameSite=Strict; Secure; Path=/; Max-Age=31536000"
        );
        assert_eq!(
            build_clear_cookie(false),
            "creso_remote_token=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0"
        );
        assert_eq!(
            build_clear_cookie(true),
            "creso_remote_token=; HttpOnly; SameSite=Strict; Secure; Path=/; Max-Age=0"
        );
    }
}
