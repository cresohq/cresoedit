//! Short requests to the Companion, without a library for the whole web.

use std::time::Duration;

use http_body_util::{BodyExt as _, Full, Limited};
use hyper::body::Bytes;
use hyper::client::conn::http1;
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use tokio::time::timeout;

use crate::Stream;

const WITHIN: Duration = Duration::from_secs(15);
const MOST_ANSWER_BYTES: usize = 64 * 1024;
/// HTTP wants a name. Nothing looks it up.
const NAME: &str = "smart-connect.invalid";

/// What the Companion said.
#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
}

/// The connection broke before there was an answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct HttpError(String);

/// Sends one request over `stream`: a `POST` with `json`, or a `GET` without. `bearer` signs in.
///
/// # Errors
/// When the connection breaks or there is no answer in time. Never has the token in it.
pub async fn request(
    stream: Stream,
    route: &str,
    bearer: Option<&str>,
    json: Option<Vec<u8>>,
) -> Result<Answer, HttpError> {
    let failed = |error: &dyn std::fmt::Display| HttpError(error.to_string());
    let method = if json.is_some() {
        Method::POST
    } else {
        Method::GET
    };
    let mut request = Request::builder()
        .method(method)
        .uri(route)
        .header("Host", NAME)
        .header("User-Agent", "CresoEdit");
    if json.is_some() {
        request = request.header("Content-Type", "application/json");
    }
    if let Some(bearer) = bearer {
        request = request.header("Authorization", format!("Bearer {bearer}"));
    }
    let body = Full::new(Bytes::from(json.unwrap_or_default()));
    let request = request
        .body(body)
        .map_err(|_| failed(&"no valid request"))?;
    let answer = async {
        let (mut sender, connection) = http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|error| failed(&error))?;
        let exchange = async {
            let answer = sender
                .send_request(request)
                .await
                .map_err(|error| failed(&error))?;
            let status = answer.status().as_u16();
            let body = Limited::new(answer.into_body(), MOST_ANSWER_BYTES)
                .collect()
                .await;
            let body = body.map_err(|error| failed(&error))?;
            Ok(Answer {
                status,
                body: body.to_bytes().to_vec(),
            })
        };
        tokio::pin!(exchange, connection);
        tokio::select! {
            answer = &mut exchange => answer,
            ended = &mut connection => match ended {
                // The answer may be there already.
                Ok(()) => exchange.await,
                Err(error) => Err(failed(&error)),
            },
        }
    };
    timeout(WITHIN, answer)
        .await
        .map_err(|_| failed(&"no answer"))?
}
