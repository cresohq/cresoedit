//! Pairing with another computer, and signing out of it. Everything here waits for the network.

use std::fmt;
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;

use creso_remote::{PairRequest, PairResponse};
use rustls::pki_types::CertificateDer;
use tracing::warn;
use ureq::tls::{Certificate, RootCerts, TlsConfig};

use super::Address;

const TIMEOUT: Duration = Duration::from_secs(10);
const MOST_TOKEN_BYTES: usize = 1024;

/// What signs this program in to a computer. `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    /// `None` when `value` cannot be a token.
    #[must_use]
    pub fn new(value: &str) -> Option<Self> {
        let value = value.trim();
        let usable = !value.is_empty()
            && value.len() <= MOST_TOKEN_BYTES
            && value.bytes().all(|byte| byte.is_ascii_graphic());
        usable.then(|| Self(value.to_owned()))
    }

    /// The token itself, for the computer and the private file only.
    pub(super) fn expose(&self) -> &str {
        &self.0
    }

    pub(super) fn header(&self) -> String {
        format!("Bearer {}", self.0)
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Token(…)")
    }
}

/// Why pairing did not work.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PairError {
    /// The code is wrong, was used, or ran out.
    #[error("the code is wrong or expired")]
    WrongCode,
    #[error("too many attempts")]
    TooOften,
    /// Something answers there, but not `CresoEdit`.
    #[error("there is no CresoEdit at this address")]
    NoCresoEdit,
    /// Nothing answers. Has what the system says.
    #[error("{0}")]
    NotReachable(String),
}

/// Signs in to the computer at `address` with the one-time `code`. It lists this program as
/// `label`.
///
/// # Errors
/// See [`PairError`].
pub fn pair(address: &Address, code: &str, label: &str) -> Result<Token, PairError> {
    let request = PairRequest {
        code: code.trim().to_owned(),
        device_label: Some(label.to_owned()),
    };
    let sent = agent(address)
        .post(address.url("/api/v1/pair"))
        .send_json(&request);
    let mut response = sent.map_err(|error| PairError::NotReachable(error.to_string()))?;
    match response.status().as_u16() {
        200 => {}
        401 => return Err(PairError::WrongCode),
        429 => return Err(PairError::TooOften),
        502..=504 => return Err(PairError::NotReachable(response.status().to_string())),
        _ => return Err(PairError::NoCresoEdit),
    }
    let paired: PairResponse = response.body_mut().read_json().map_err(|error| {
        // The answer has the token, so it is not logged.
        warn!(kind = ?std::mem::discriminant(&error), "Not the answer of a computer");
        PairError::NoCresoEdit
    })?;
    Token::new(&paired.token).ok_or(PairError::NoCresoEdit)
}

/// Ends the pairing on the other side. Returns whether the computer was reached.
#[must_use]
pub fn sign_out(address: &Address, token: &Token) -> bool {
    let request = agent(address).post(address.url("/api/v1/logout"));
    let sent = request.header("Authorization", token.header()).send_empty();
    sent.inspect_err(|error| warn!(%error, "Could not sign out of a computer"))
        .is_ok_and(|response| response.status().is_success())
}

fn agent(address: &Address) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        // Like the connection itself, which goes straight to the computer.
        .proxy(None)
        .http_status_as_error(false)
        // The token must not go anywhere else.
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("CresoEdit");
    if !address.is_encrypted() {
        return config.build().into();
    }
    let roots = trusted().iter();
    let roots: Vec<_> = roots
        .map(|root| Certificate::from_der(root).to_owned())
        .collect();
    let roots = if roots.is_empty() {
        RootCerts::WebPki
    } else {
        RootCerts::Specific(Arc::new(roots))
    };
    let tls = TlsConfig::builder().root_certs(roots).build();
    config.tls_config(tls).build().into()
}

/// The authorities this computer trusts, with those the user added for a reverse proxy at home.
fn trusted() -> &'static [CertificateDer<'static>] {
    static TRUSTED: OnceLock<Vec<CertificateDer<'static>>> = OnceLock::new();
    TRUSTED.get_or_init(|| {
        let found = rustls_native_certs::load_native_certs();
        for error in &found.errors {
            warn!(%error, "Could not read some trusted certificates");
        }
        found.certs
    })
}

/// The same trust for the connection. The usual authorities count also where the system names
/// none.
pub(super) fn tls() -> Result<Arc<rustls::ClientConfig>, rustls::Error> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(trusted().iter().cloned());
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}
