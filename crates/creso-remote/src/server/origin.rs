//! `Origin` check for the WebSocket handshake and every state-changing REST route.
//!
//! The session cookie is `SameSite=Strict`, which does not stop a page served by another service
//! on the same host (another port is the same site) from opening `/api/v1/ws` or sending a
//! body-less `POST`/`DELETE` with the cookie. Browsers always send `Origin` on a WebSocket
//! handshake and on non-`GET` requests, so these only go through when it names this server: the
//! request's `Host` or the configured public URL. Requests without `Origin` (native clients,
//! tests) are not affected.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, header};
use axum::middleware::Next;
use axum::response::Response;
use tracing::warn;

use super::{AppRouterState, forbidden_response};

/// Path prefix of the versioned API that the REST `Origin` check covers.
const API_PREFIX: &str = "/api/v1/";

/// Returns `scheme://authority` in lower case, without a default port, path, or trailing slash.
/// `None` for anything that is not an `http`/`https` URL (including the `null` origin).
pub(super) fn normalize_origin(raw: &str) -> Option<String> {
    let (scheme, rest) = raw.trim().split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .filter(|authority| !authority.is_empty())?;
    let authority = strip_default_port(&scheme, &authority.to_ascii_lowercase());
    Some(format!("{scheme}://{authority}"))
}

fn strip_default_port(scheme: &str, authority: &str) -> String {
    let default_port = if scheme == "https" { ":443" } else { ":80" };
    authority
        .strip_suffix(default_port)
        .unwrap_or(authority)
        .to_owned()
}

/// Whether a request must pass [`origin_allowed`] before it reaches its handler: every `/api/v1`
/// request except the safe methods (`GET`, `HEAD`, `OPTIONS`, `TRACE`), which change nothing.
/// The WebSocket handshake is a `GET` and checks its `Origin` in its own handler.
pub(super) fn needs_origin_check(method: &Method, path: &str) -> bool {
    !method.is_safe() && path.starts_with(API_PREFIX)
}

/// Middleware that rejects a state-changing `/api/v1` request from a foreign `Origin` with `403`
/// before authentication or the handler runs.
pub(super) async fn require_same_origin(
    State(state): State<Arc<AppRouterState>>,
    request: Request,
    next: Next,
) -> Response {
    if needs_origin_check(request.method(), request.uri().path())
        && !origin_allowed(request.headers(), state.public_origin.as_deref())
    {
        warn!(
            method = %request.method(),
            "Rejected Remote API request from a foreign Origin"
        );
        return forbidden_response("Origin not allowed");
    }
    next.run(request).await
}

/// Whether a WebSocket handshake or state-changing request may go through. `public_origin` is the
/// configured public URL already passed through [`normalize_origin`].
pub(super) fn origin_allowed(headers: &HeaderMap, public_origin: Option<&str>) -> bool {
    let Some(raw_origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Some(origin) = raw_origin.to_str().ok().and_then(normalize_origin) else {
        return false;
    };
    if public_origin == Some(origin.as_str()) {
        return true;
    }
    let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else {
        return false;
    };
    let Some((scheme, origin_authority)) = origin.split_once("://") else {
        return false;
    };
    let host = strip_default_port(scheme, &host.trim().to_ascii_lowercase());
    !host.is_empty() && origin_authority == host
}

#[cfg(test)]
mod tests;
