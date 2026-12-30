//! Device session tokens: reading them from requests and building the session cookie.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use creso_agents::MAX_CHAT_TITLE_CHARS;
use creso_pilot::routine::next_run::{system_utc_offset_secs, system_zone_name};
use serde_json::json;

use super::{AppRouterState, unauthorized_response};
use crate::auth::{AuthenticatedDevice, PairFailure};
use crate::protocol::{API_VERSION, MeResponse, NotificationsDto, PairRequest, PairResponse};
use crate::state::RemoteBridge;

/// Cookie name used to store the paired device token in browser/PWA clients.
const SESSION_COOKIE_NAME: &str = "creso_remote_token";

/// One year in seconds for persistent paired-device cookies.
const COOKIE_MAX_AGE_SECS: u64 = 31_536_000;

/// Who is asking, and what this computer supports.
pub(super) async fn handle_me(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
) -> Response {
    let Some(device) = authenticate(&state.bridge, &headers) else {
        return unauthorized_response();
    };
    let notifications = Some(NotificationsDto {
        on: state.bridge.has_push(&device.id),
    });
    Json(MeResponse {
        api_version: API_VERSION,
        device_id: device.id,
        device_label: device.label,
        allow_approvals: state.bridge.allow_approvals(),
        planned_messages: state.bridge.planned_messages_enabled(),
        host_name: state.bridge.host_name().to_owned(),
        host_theme: state.bridge.host_theme(),
        account_usage: true,
        manage_routines: true,
        max_chat_title_chars: Some(MAX_CHAT_TITLE_CHARS),
        live: false,
        chat_live: state.bridge.is_editor_open(),
        chat_search: true,
        read_aloud: state.bridge.read_aloud_enabled(),
        dictation: true,
        prompt_commands: true,
        file_mentions: state.bridge.file_mentions_enabled(),
        time_zone: system_zone_name(),
        utc_offset_secs: Some(system_utc_offset_secs()),
        notifications,
    })
    .into_response()
}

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

/// Redeems a one-time pairing code and issues a persistent session cookie + bearer token.
pub(super) async fn handle_pair(
    State(state): State<Arc<AppRouterState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<PairRequest>,
) -> Response {
    let client_ip = resolve_client_ip(peer.ip(), &headers);
    let label = req
        .device_label
        .as_deref()
        .or_else(|| infer_device_label_from_ua(&headers));

    match state.bridge.redeem_pairing(client_ip, &req.code, label) {
        Ok((device, token)) => {
            let secure = is_https_request(&headers, state.public_url_is_https);
            let cookie = build_session_cookie(&token, secure);
            let body = PairResponse {
                device_id: device.id,
                device_label: device.label,
                token,
            };
            let mut resp = (StatusCode::OK, Json(body)).into_response();
            if let Ok(val) = HeaderValue::from_str(&cookie) {
                resp.headers_mut().insert(header::SET_COOKIE, val);
            }
            resp
        }
        Err(PairFailure::RateLimited) => (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "Too many pairing attempts. Please wait a minute." })),
        )
            .into_response(),
        Err(PairFailure::InvalidOrExpired) => (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Invalid or expired pairing code." })),
        )
            .into_response(),
    }
}

/// Unpairs the calling device (its token stops working and its open sockets close) and deletes
/// the session cookie.
pub(super) async fn handle_logout(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
) -> Response {
    if let Some(device) = authenticate(&state.bridge, &headers) {
        // It was logged there, and the phone cannot do anything about it.
        let _ = state.bridge.revoke_device(&device.id);
    }
    let secure = is_https_request(&headers, state.public_url_is_https);
    let clear_cookie = build_clear_cookie(secure);
    let mut resp = (StatusCode::OK, Json(json!({ "ok": true }))).into_response();
    if let Ok(val) = HeaderValue::from_str(&clear_cookie) {
        resp.headers_mut().insert(header::SET_COOKIE, val);
    }
    resp
}

/// `Set-Cookie` value that stores the device token for a year.
fn build_session_cookie(token: &str, secure: bool) -> String {
    let secure_attr = if secure { " Secure;" } else { "" };
    format!(
        "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Strict;{secure_attr} Path=/; Max-Age={COOKIE_MAX_AGE_SECS}"
    )
}

/// `Set-Cookie` value that deletes the device token.
fn build_clear_cookie(secure: bool) -> String {
    let secure_attr = if secure { " Secure;" } else { "" };
    format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Strict;{secure_attr} Path=/; Max-Age=0")
}

/// Whether the client reached the server over HTTPS (directly configured or via a proxy).
fn is_https_request(headers: &HeaderMap, public_url_is_https: bool) -> bool {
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

/// Resolves the remote client IP, trusting `X-Forwarded-For` only when the immediate peer is
/// loopback (such as a local reverse proxy).
fn resolve_client_ip(peer_ip: IpAddr, headers: &HeaderMap) -> IpAddr {
    // Only trust X-Forwarded-For when the immediate peer is localhost (local reverse proxy like nginx).
    if peer_ip.is_loopback()
        && let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok())
        && let Some(last_hop) = xff.rsplit(',').next()
        && let Ok(parsed) = last_hop.trim().parse::<IpAddr>()
    {
        return parsed;
    }
    peer_ip
}

/// Infers a fallback human-readable device label from the HTTP `User-Agent` header.
fn infer_device_label_from_ua(headers: &HeaderMap) -> Option<&'static str> {
    let ua = headers.get(header::USER_AGENT)?.to_str().ok()?;
    let lower = ua.to_ascii_lowercase();
    if lower.contains("android") {
        Some("Android Phone")
    } else if lower.contains("iphone") {
        Some("iPhone")
    } else if lower.contains("ipad") {
        Some("iPad")
    } else if lower.contains("macintosh") {
        Some("Mac Browser")
    } else if lower.contains("windows") {
        Some("Windows Browser")
    } else if lower.contains("linux") {
        Some("Linux Browser")
    } else {
        None
    }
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
