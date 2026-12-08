//! `Origin` check for the WebSocket handshake.
//!
//! The session cookie is `SameSite=Strict`, which does not stop a page served by another service
//! on the same host from opening `/api/v1/ws` with the cookie. Browsers always send `Origin` on a
//! WebSocket handshake, so the handshake only goes through when it names this server: the
//! request's `Host` or the configured public URL. Requests without `Origin` (native clients,
//! tests) are not affected.

use axum::http::{HeaderMap, header};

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

/// Whether a WebSocket handshake may go through. `public_origin` is the configured public URL
/// already passed through [`normalize_origin`].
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
