//! Short blocking requests to a model server (Ollama or a custom one).

use std::io::Read as _;
use std::time::Duration;

/// How long an answer may take. Servers list their models without loading one, so a slow answer
/// means the address is wrong or unreachable.
const TIMEOUT: Duration = Duration::from_secs(4);
/// Upper bound for the response body (thousands of models fit).
const MAX_BODY_BYTES: u64 = 4 * 1024 * 1024;

/// Status code and body of an answered request.
pub(crate) type Answer = (u16, String);

/// `GET url` with `bearer` as its token. `None` when the server does not answer.
pub(crate) fn get(url: &str, bearer: Option<&str>) -> Option<Answer> {
    let mut request = agent().get(url).header("User-Agent", "CresoEdit");
    if let Some(token) = bearer {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    answer(url, request.call())
}

/// `POST url` with a JSON `body` and `bearer` as its token. `None` when the server does not
/// answer.
pub(crate) fn post_json(url: &str, bearer: Option<&str>, body: &str) -> Option<Answer> {
    let mut request = agent()
        .post(url)
        .header("User-Agent", "CresoEdit")
        .header("Content-Type", "application/json");
    if let Some(token) = bearer {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    answer(url, request.send(body))
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into()
}

/// The status and body of a reply. The caller tells the user that the server did not answer; the
/// cause goes to the log.
fn answer(
    url: &str,
    reply: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Option<Answer> {
    let read = reply.and_then(|response| {
        let status = response.status().as_u16();
        let mut body = String::new();
        response
            .into_body()
            .into_reader()
            .take(MAX_BODY_BYTES)
            .read_to_string(&mut body)?;
        Ok((status, body))
    });
    read.inspect_err(|err| tracing::debug!(url, %err, "A model server did not answer"))
        .ok()
}
