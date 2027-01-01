//! Device session tokens: pairing, reading them from requests, and logout.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use creso_agents::MAX_CHAT_TITLE_CHARS;
use creso_pilot::routine::next_run::{system_utc_offset_secs, system_zone_name};
use serde_json::json;

use super::{AppRouterState, forbidden_response, unauthorized_response};
use crate::auth::{AuthenticatedDevice, ClientIdentity, Newcomer, PairFailure};
use crate::protocol::{
    API_VERSION, DICTATION_SECONDS, MeResponse, NotificationsDto, PairRequest, PairResponse,
};
use crate::state::RemoteBridge;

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
    let connect = state.bridge.connect_dto(&device.id);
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
        dictation_seconds: Some(DICTATION_SECONDS),
        prompt_commands: true,
        file_mentions: state.bridge.file_mentions_enabled(),
        time_zone: system_zone_name(),
        utc_offset_secs: Some(system_utc_offset_secs()),
        notifications,
        host_id: state.bridge.computer_id(),
        connect,
    })
    .into_response()
}

/// Returns the paired device a request's bearer token belongs to.
pub(super) fn authenticate(
    bridge: &RemoteBridge,
    headers: &HeaderMap,
) -> Option<AuthenticatedDevice> {
    bridge.verify_token(extract_bearer_token(headers)?)
}

pub(super) fn extract_bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let stripped = raw.strip_prefix("Bearer ")?.trim();
    if stripped.is_empty() {
        None
    } else {
        Some(stripped)
    }
}

/// The identity a device proved with its connection (Smart Connect).
#[derive(Debug, Clone)]
pub(super) struct ProvenIdentity(pub(super) String);

/// Redeems a one-time pairing code and issues a persistent bearer token.
pub(super) async fn handle_pair(
    State(state): State<Arc<AppRouterState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    identity: Option<Extension<ProvenIdentity>>,
    headers: HeaderMap,
    Json(req): Json<PairRequest>,
) -> Response {
    // Browsers send it, the phone app and other computers do not. The web app of 5.0 and earlier
    // may still be open: it shows this text.
    if headers.contains_key(header::ORIGIN) {
        return forbidden_response(
            "The web app is gone. Pair in the CresoEdit phone app: https://edit.creso.dev/phone/",
        );
    }
    let client_ip = resolve_client_ip(peer.ip(), &headers);
    let label = req
        .device_label
        .as_deref()
        .or_else(|| infer_device_label_from_ua(&headers));

    let newcomer = Newcomer {
        label,
        identity: ClientIdentity::new(req.client_id.as_deref(), req.kind),
    };
    let identity = identity.as_ref().map(|Extension(ProvenIdentity(id))| &**id);
    let paired = (state.bridge).redeem_pairing(client_ip, &req.code, newcomer, identity);
    match paired {
        Ok((device, token)) => {
            let body = PairResponse {
                host_id: state.bridge.computer_id(),
                connects: state.bridge.may_introduce(&device.id),
                device_id: device.id,
                device_label: device.label,
                token,
            };
            (StatusCode::OK, Json(body)).into_response()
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

/// Unpairs the calling device (its token stops working and its open sockets close).
pub(super) async fn handle_logout(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
) -> Response {
    if let Some(token) = extract_bearer_token(&headers) {
        state.bridge.sign_out(token);
    }
    (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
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
        Some("Mac")
    } else if lower.contains("windows") {
        Some("Windows Computer")
    } else if lower.contains("linux") {
        Some("Linux Computer")
    } else {
        None
    }
}
