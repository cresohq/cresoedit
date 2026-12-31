use axum::http::{HeaderMap, HeaderValue, Method, header};

use super::{needs_origin_check, normalize_origin, origin_allowed};

fn headers(host: Option<&'static str>, origin: Option<&'static str>) -> HeaderMap {
    let mut map = HeaderMap::new();
    if let Some(host) = host {
        map.insert(header::HOST, HeaderValue::from_static(host));
    }
    if let Some(origin) = origin {
        map.insert(header::ORIGIN, HeaderValue::from_static(origin));
    }
    map
}

#[test]
fn normalizes_scheme_case_default_ports_and_paths() {
    assert_eq!(
        normalize_origin("HTTPS://Creso.Example.com:443/remote/"),
        Some(String::from("https://creso.example.com"))
    );
    assert_eq!(
        normalize_origin("http://192.168.1.5:8787"),
        Some(String::from("http://192.168.1.5:8787"))
    );
    assert_eq!(
        normalize_origin("http://[::1]:80"),
        Some(String::from("http://[::1]"))
    );
    assert_eq!(normalize_origin("null"), None);
    assert_eq!(normalize_origin("file:///etc"), None);
    assert_eq!(normalize_origin("https://"), None);
}

#[test]
fn origin_matching_the_host_is_allowed() {
    assert!(origin_allowed(
        &headers(Some("192.168.1.5:8787"), Some("http://192.168.1.5:8787")),
        None
    ));
    // Default ports may appear on one side only.
    assert!(origin_allowed(
        &headers(
            Some("creso.example.com:443"),
            Some("https://creso.example.com")
        ),
        None
    ));
    assert!(origin_allowed(
        &headers(
            Some("Creso.Example.com"),
            Some("https://creso.example.com:443")
        ),
        None
    ));
}

#[test]
fn origin_matching_the_public_url_is_allowed() {
    let public = normalize_origin("https://creso.example.com/");
    assert!(origin_allowed(
        &headers(Some("127.0.0.1:8787"), Some("https://creso.example.com")),
        public.as_deref()
    ));
}

#[test]
fn mismatching_origin_is_rejected() {
    let public = normalize_origin("https://creso.example.com");
    // Another service on the same machine, other port.
    assert!(!origin_allowed(
        &headers(Some("192.168.1.5:8787"), Some("http://192.168.1.5:3000")),
        public.as_deref()
    ));
    // Another host name.
    assert!(!origin_allowed(
        &headers(Some("192.168.1.5:8787"), Some("http://evil.example:8787")),
        None
    ));
    assert!(!origin_allowed(
        &headers(Some("localhost:8787"), Some("null")),
        None
    ));
    assert!(!origin_allowed(
        &headers(None, Some("http://localhost:8787")),
        None
    ));
}

#[test]
fn missing_origin_is_allowed() {
    assert!(origin_allowed(&headers(Some("localhost:8787"), None), None));
    assert!(origin_allowed(&headers(None, None), None));
}

#[test]
fn only_state_changing_api_requests_need_the_check() {
    let cancel = "/api/v1/workspaces/ws-1/chats/c-1/cancel";
    assert!(needs_origin_check(&Method::POST, cancel));
    assert!(needs_origin_check(&Method::DELETE, cancel));
    assert!(needs_origin_check(&Method::PATCH, cancel));
    assert!(needs_origin_check(&Method::PUT, cancel));
    assert!(needs_origin_check(&Method::POST, "/api/v1/logout"));
    assert!(!needs_origin_check(&Method::GET, cancel));
    assert!(!needs_origin_check(&Method::HEAD, "/api/v1/workspaces"));
    assert!(!needs_origin_check(&Method::OPTIONS, cancel));
    // The page for browsers is not part of the API.
    assert!(!needs_origin_check(&Method::POST, "/index.html"));
}
