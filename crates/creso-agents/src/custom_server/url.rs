//! Turning the address the user typed into the base URL of the API.

use ureq::http::Uri;

use crate::AgentError;

/// Endpoints people paste along with the base URL.
const ENDPOINTS: [&str; 5] = [
    "/chat/completions",
    "/completions",
    "/responses",
    "/messages",
    "/models",
];

/// Turns what the user entered into the API's base URL, for example `http://127.0.0.1:1234/v1`.
///
/// An address without a scheme gets `http://`, one without a path gets `/v1`, and trailing
/// slashes and an endpoint at the end (`/chat/completions`) are cut off.
///
/// # Errors
///
/// Returns [`AgentError::CustomServer`] with a message for the user when it is not a usable
/// `http` or `https` address. The message never repeats the input, which may hold a password.
pub fn normalize_base_url(raw: &str) -> Result<String, AgentError> {
    let invalid = |message: &str| AgentError::CustomServer(message.to_owned());
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(invalid(
            "Enter the server's address, for example http://127.0.0.1:1234/v1.",
        ));
    }
    let (scheme, rest) = trimmed.split_once("://").unwrap_or(("http", trimmed));
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(invalid("The address must start with http:// or https://."));
    }
    let (authority, path) = rest
        .find('/')
        .map_or((rest, ""), |slash| rest.split_at(slash));
    if authority.contains('@') {
        return Err(invalid(
            "Leave the user name and password out of the address and use the API key field.",
        ));
    }
    if rest.contains(['?', '#']) {
        return Err(invalid(
            "Enter the address without “?” or “#” and what follows them.",
        ));
    }
    let mut path = path.trim_end_matches('/');
    for endpoint in ENDPOINTS {
        if let Some(base) = path.strip_suffix(endpoint) {
            path = base.trim_end_matches('/');
            break;
        }
    }
    let path = if path.is_empty() { "/v1" } else { path };
    let url = format!("{scheme}://{}{path}", authority.to_ascii_lowercase());
    let uri: Uri = url.parse().map_err(|_| invalid(NOT_AN_ADDRESS))?;
    let port_is_valid = uri.authority().is_some_and(|authority| {
        let after_host = authority
            .as_str()
            .strip_prefix(authority.host())
            .unwrap_or_default();
        after_host.is_empty() || uri.port_u16().is_some_and(|port| port > 0)
    });
    if uri.host().is_none_or(str::is_empty) || !port_is_valid {
        return Err(invalid(NOT_AN_ADDRESS));
    }
    Ok(url)
}

/// The address Claude Code needs for the server at `base_url` (a normalized base URL): without
/// the `/v1` at the end, because Claude Code appends `/v1/messages` itself.
pub(super) fn anthropic_root(base_url: &str) -> &str {
    base_url.strip_suffix("/v1").unwrap_or(base_url)
}

const NOT_AN_ADDRESS: &str =
    "This is not a valid address. Enter one like http://127.0.0.1:1234/v1.";
