//! What a browser gets from the server: one page that leads to the phone app and to `CresoEdit`
//! for computers. Pairing codes scanned with the normal camera open it.

use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

const PAGE: &str = include_str!("page/index.html");
const STYLE: &str = include_str!("page/page.css");

/// Browsers that used the web app of 5.0 and earlier ask for its service worker again and would
/// show the cached web app without this one.
const LAST_SERVICE_WORKER: &str = include_str!("page/sw.js");

/// Answers everything that is not part of the API.
pub(crate) async fn handle_page(uri: Uri) -> Response {
    let path = uri.path();
    if path == "/sw.js" {
        return text_response("text/javascript; charset=utf-8", LAST_SERVICE_WORKER);
    }
    if path == "/page.css" {
        return text_response("text/css; charset=utf-8", STYLE);
    }
    if path == "/index.html" || !(path.starts_with("/api/") || path.contains('.')) {
        return text_response("text/html; charset=utf-8", PAGE);
    }
    StatusCode::NOT_FOUND.into_response()
}

fn text_response(kind: &'static str, text: &'static str) -> Response {
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "no-cache"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        // The address has the pairing code.
        (header::REFERRER_POLICY, "no-referrer"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    ]
    .map(|(name, value)| (name, HeaderValue::from_static(value)));
    (headers, text).into_response()
}

#[cfg(test)]
mod tests {
    use axum::http::{StatusCode, Uri, header};

    use super::handle_page;

    #[tokio::test]
    async fn browsers_get_the_page_and_old_web_apps_their_last_service_worker()
    -> Result<(), Box<dyn std::error::Error>> {
        let html = Some("text/html; charset=utf-8");
        let cases = [
            ("/?pair=ABCD-1234-EFGH", html),
            ("/index.html", html),
            ("/chats/1", html),
            ("/sw.js", Some("text/javascript; charset=utf-8")),
            ("/page.css", Some("text/css; charset=utf-8")),
            ("/app.js", None),
            ("/api/v1/unknown", None),
        ];
        for (address, kind) in cases {
            let response = handle_page(address.parse::<Uri>()?).await;
            let found = response.status() == StatusCode::OK;
            assert_eq!(found, kind.is_some(), "{address}");
            let given = response.headers().get(header::CONTENT_TYPE);
            assert_eq!(
                given.map(|value| value.to_str()).transpose()?,
                kind,
                "{address}"
            );
        }
        Ok(())
    }
}
