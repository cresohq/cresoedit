use std::io::Read;

use axum::Router;
use axum::http::Request;
use axum::routing::get;
use tower::ServiceExt;

use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn send(body: &'static str, kind: &'static str, accept: &str) -> Result<Response, axum::Error> {
    let router = Router::new()
        .route(
            "/",
            get(move || async move { ([(header::CONTENT_TYPE, kind)], body) }),
        )
        .layer(axum::middleware::from_fn(compress_response));
    let request = Request::builder()
        .uri("/")
        .header(header::ACCEPT_ENCODING, accept)
        .body(Body::empty())
        .map_err(axum::Error::new)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(axum::Error::new)?;
    runtime.block_on(async {
        let response = router.oneshot(request).await.map_err(axum::Error::new)?;
        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, usize::MAX).await?;
        Ok(Response::from_parts(parts, Body::from(bytes)))
    })
}

fn is_gzip(response: &Response) -> bool {
    response
        .headers()
        .get(header::CONTENT_ENCODING)
        .is_some_and(|value| value == "gzip")
}

const LONG: &str = match std::str::from_utf8(&[b'a'; 4096]) {
    Ok(text) => text,
    Err(_) => "",
};

#[test]
fn long_json_is_compressed_and_unpacks_to_the_same_text() -> TestResult {
    let response = send(LONG, "application/json", "br, gzip;q=0.8")?;
    assert!(is_gzip(&response));
    assert_eq!(
        response.headers().get(header::VARY).ok_or("no Vary")?,
        "Accept-Encoding"
    );
    let bytes = tokio::runtime::Builder::new_current_thread()
        .build()?
        .block_on(to_bytes(response.into_body(), usize::MAX))?;
    assert!(bytes.len() < LONG.len() / 4);
    let mut text = String::new();
    flate2::read::GzDecoder::new(bytes.as_ref()).read_to_string(&mut text)?;
    assert_eq!(text, LONG);
    Ok(())
}

#[test]
fn short_binary_and_unwanted_responses_stay_as_they_are() -> TestResult {
    assert!(!is_gzip(&send("{}", "application/json", "gzip")?));
    assert!(!is_gzip(&send(LONG, "image/png", "gzip")?));
    assert!(!is_gzip(&send(LONG, "application/json", "br")?));
    assert!(!is_gzip(&send(LONG, "application/json", "gzip;q=0")?));
    Ok(())
}
