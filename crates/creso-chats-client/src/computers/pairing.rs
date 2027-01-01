//! Pairing with another computer, and signing out of it. Everything here waits for the network.

use std::fmt;
use std::sync::Arc;
use std::sync::OnceLock;
use std::time::Duration;

use creso_remote::{
    DeviceKind, MeResponse, PairRequest, PairResponse, TicketRequest, TicketResponse,
};
use rustls::pki_types::CertificateDer;
use tracing::warn;
use ureq::tls::{Certificate, RootCerts, TlsConfig};

use super::Address;

const TIMEOUT: Duration = Duration::from_secs(10);
/// For what happens by itself: a phone waits for it, and it is tried again.
const SHORT_TIMEOUT: Duration = Duration::from_secs(5);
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

/// What a computer gave this one.
#[derive(Debug, PartialEq, Eq)]
pub struct Admission {
    pub token: Token,
    /// What it calls itself in every program. Older ones do not say it.
    pub host_id: Option<String>,
    /// Whether this computer may bring phones along.
    pub introduces: bool,
}

/// How this program is listed on other computers.
#[derive(Debug, Clone)]
pub struct Visitor {
    pub label: String,
    /// The ID of this computer.
    pub id: Option<String>,
}

impl Visitor {
    /// This computer. Blocks.
    #[must_use]
    pub fn here() -> Self {
        Self {
            label: format!("CresoEdit – {}", creso_remote::resolve_host_name()),
            id: creso_remote::computer_id(&creso_core::paths::app_state_dir()),
        }
    }
}

/// Signs in to the computer at `address` with the one-time `code` or ticket.
///
/// # Errors
/// See [`PairError`].
pub fn pair(address: &Address, code: &str, visitor: &Visitor) -> Result<Admission, PairError> {
    let request = PairRequest {
        code: code.trim().to_owned(),
        device_label: Some(visitor.label.clone()),
        client_id: visitor.id.clone(),
        kind: Some(DeviceKind::Computer),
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
    Ok(Admission {
        token: Token::new(&paired.token).ok_or(PairError::NoCresoEdit)?,
        host_id: paired.host_id,
        introduces: paired.connects,
    })
}

/// Why another computer does not help.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NoHelp {
    /// It does not know this one any more.
    SignedOut,
    Refused,
    NotReachable,
}

/// What the computer at `address` calls itself, if it still takes `token`. Older ones do not say
/// it.
pub(super) fn signed_in_at(address: &Address, token: &Token) -> Result<Option<String>, NoHelp> {
    let request = agent_within(address, SHORT_TIMEOUT).get(address.url("/api/v1/me"));
    let sent = request.header("Authorization", token.header()).call();
    let me: Result<MeResponse, _> = answered(sent)?.body_mut().read_json();
    me.map(|me| me.host_id).map_err(|_| {
        warn!("Not the answer of a computer");
        NoHelp::Refused
    })
}

/// What the computer at `address` calls itself. `None` when it does not say it now.
#[must_use]
pub fn host_id_at(address: &Address, token: &Token) -> Option<String> {
    signed_in_at(address, token).ok().flatten()
}

/// Asks the computer at `address` for a ticket for the phone `client_id`.
pub(super) fn ticket(
    address: &Address,
    token: &Token,
    client_id: &str,
) -> Result<TicketResponse, NoHelp> {
    let url = address.url("/api/v1/connect/tickets");
    let request = agent_within(address, SHORT_TIMEOUT).post(url);
    let sent = request
        .header("Authorization", token.header())
        .send_json(&TicketRequest {
            client_id: client_id.to_owned(),
        });
    let answer = answered(sent)?.body_mut().read_json();
    answer.map_err(|_| {
        warn!("Not the answer of a computer");
        NoHelp::Refused
    })
}

fn answered(
    sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<ureq::http::Response<ureq::Body>, NoHelp> {
    let response = sent.map_err(|error| {
        tracing::debug!(%error, "Another computer does not answer");
        NoHelp::NotReachable
    })?;
    match response.status().as_u16() {
        200 => Ok(response),
        401 => Err(NoHelp::SignedOut),
        502..=504 => Err(NoHelp::NotReachable),
        _ => Err(NoHelp::Refused),
    }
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
    agent_within(address, TIMEOUT)
}

fn agent_within(address: &Address, timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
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
