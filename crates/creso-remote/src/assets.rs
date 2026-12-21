//! Static asset serving for the embedded zero-build mobile PWA (`crates/creso-remote/web/`).

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

/// Embedded static web assets served to mobile browsers.
#[derive(Debug, RustEmbed)]
#[folder = "web/"]
pub(crate) struct WebAssets;

/// Serves an embedded asset by relative path, falling back to `index.html` for unknown SPA paths.
pub(crate) fn serve_asset(path: &str) -> Response {
    let trimmed = path.trim_start_matches('/');
    let resolved = if trimmed.is_empty() {
        "index.html"
    } else {
        trimmed
    };

    if let Some(file) = WebAssets::get(resolved) {
        return asset_response(resolved, file.data.into_owned());
    }

    // SPA fallback for client-side navigation (never swallow /api/* routes).
    if !resolved.starts_with("api/")
        && !resolved.contains('.')
        && let Some(index) = WebAssets::get("index.html")
    {
        return asset_response("index.html", index.data.into_owned());
    }

    StatusCode::NOT_FOUND.into_response()
}

pub(crate) fn host_icon_response(bridge: &crate::state::RemoteBridge) -> Response {
    let mut response = bridge.host_icon().map_or_else(
        || serve_asset("/icon-192.png"),
        |bytes| asset_response("host-icon.webp", bytes),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

fn asset_response(path: &str, bytes: Vec<u8>) -> Response {
    let mime = content_type_for(path);
    let cache = if path == "index.html" || path == "sw.js" || path == "manifest.json" {
        "no-cache"
    } else {
        "public, max-age=300"
    };

    let mut response = (StatusCode::OK, bytes).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self' ws: wss:; base-uri 'none'; frame-ancestors 'none'",
        ),
    );
    response
}

fn content_type_for(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or_default();
    match ext {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/manifest+json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use creso_agents::ALL_PROVIDERS;

    use super::WebAssets;

    #[test]
    fn host_icon_follows_selection_and_falls_back_to_png() -> Result<(), Box<dyn std::error::Error>>
    {
        let bridge = crate::state::RemoteBridge::new("unused".into(), false);
        let response = || super::host_icon_response(&bridge);
        assert_eq!(
            response()
                .headers()
                .get("content-type")
                .ok_or("missing type")?,
            "image/png"
        );
        bridge.set_host_icon("selected", |path| {
            (path == "selected").then(|| vec![1].into())
        });
        let icon = response();
        assert_eq!(
            icon.headers().get("content-type").ok_or("missing type")?,
            "image/webp"
        );
        assert_eq!(
            icon.headers().get("cache-control").ok_or("missing cache")?,
            "no-cache"
        );
        bridge.set_host_icon("missing", |_| None);
        assert_eq!(
            response()
                .headers()
                .get("content-type")
                .ok_or("missing type")?,
            "image/png"
        );
        Ok(())
    }

    #[test]
    fn companion_names_every_provider_like_the_desktop() -> Result<(), Box<dyn std::error::Error>> {
        let file =
            WebAssets::get("message_author.js").ok_or("message_author.js is not embedded")?;
        let source = std::str::from_utf8(&file.data)?;
        for provider in ALL_PROVIDERS {
            let entry = format!("  {}: \"{}\",", provider.as_str(), provider.display_name());
            assert!(
                source.contains(&entry),
                "missing `{entry}` in message_author.js"
            );
        }
        Ok(())
    }
}
