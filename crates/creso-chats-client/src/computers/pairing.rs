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
const MOST_TOKEN_BYTES: usize = 4096;

/// What signs this program in to a computer. `Debug` never shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(Kind);

#[derive(Clone, PartialEq, Eq)]
enum Kind {
    Plain(String),
    /// It also has how the computer is reached, and the identity of this device there.
    #[cfg(feature = "smart-connect")]
    Smart(Box<creso_smart::Access>),
}

impl Token {
    /// `None` when `value` cannot be a token.
    #[must_use]
    pub fn new(value: &str) -> Option<Self> {
        let value = value.trim();
        let usable = !value.is_empty()
            && value.len() <= MOST_TOKEN_BYTES
            && value.bytes().all(|byte| byte.is_ascii_graphic());
        if !usable {
            return None;
        }
        if value.starts_with('{') {
            #[cfg(feature = "smart-connect")]
            return creso_smart::Access::read(value).map(Self::smart);
            // It is of Smart Connect, which is not compiled in. Only pairing again helps.
            #[cfg(not(feature = "smart-connect"))]
            return None;
        }
        Some(Self(Kind::Plain(value.to_owned())))
    }

    #[cfg(feature = "smart-connect")]
    pub(super) fn smart(access: creso_smart::Access) -> Self {
        Self(Kind::Smart(Box::new(access)))
    }

    #[cfg(feature = "smart-connect")]
    pub(super) fn access(&self) -> Option<&creso_smart::Access> {
        match &self.0 {
            Kind::Smart(access) => Some(access),
            Kind::Plain(_) => None,
        }
    }

    /// Whether it leads to the computer with Smart Connect. Never without the feature.
    #[must_use]
    pub const fn is_smart(&self) -> bool {
        !matches!(self.0, Kind::Plain(_))
    }

    /// Whether everything goes through the relay, for tests. `None` for a computer with an address.
    #[must_use]
    #[cfg_attr(
        not(feature = "smart-connect"),
        expect(clippy::missing_const_for_fn, reason = "does more with Smart Connect")
    )]
    pub fn only_relay(&self) -> Option<bool> {
        #[cfg(feature = "smart-connect")]
        return self.access().map(|access| access.only_relay);
        #[cfg(not(feature = "smart-connect"))]
        None
    }

    /// The same access that uses only the relay, or the best way again.
    #[must_use]
    pub fn with_only_relay(self, only_relay: bool) -> Self {
        match self.0 {
            #[cfg(feature = "smart-connect")]
            Kind::Smart(mut access) => {
                access.only_relay = only_relay;
                Self(Kind::Smart(access))
            }
            Kind::Plain(token) => {
                debug_assert!(!only_relay, "an address has no relay");
                Self(Kind::Plain(token))
            }
        }
    }

    /// Everything, for the private file only.
    pub(super) fn expose(&self) -> String {
        match &self.0 {
            Kind::Plain(token) => token.clone(),
            #[cfg(feature = "smart-connect")]
            Kind::Smart(access) => access.expose(),
        }
    }

    pub(super) fn header(&self) -> String {
        #[cfg_attr(
            not(feature = "smart-connect"),
            expect(
                clippy::infallible_destructuring_match,
                reason = "has another kind with Smart Connect"
            )
        )]
        let token = match &self.0 {
            Kind::Plain(token) => token,
            #[cfg(feature = "smart-connect")]
            Kind::Smart(access) => &access.token,
        };
        format!("Bearer {token}")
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
    /// A part of the invitation is missing, or was changed.
    #[error("the invitation is damaged")]
    Damaged,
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
    if address.is_smart() {
        // It has no address that could be asked, and looking for one would tell others its identity.
        // Its connection hears by itself when the pairing ends.
        return Err(NoHelp::NotReachable);
    }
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

const TICKETS: &str = "/api/v1/connect/tickets";

/// Asks the computer at `address` for a ticket for a phone.
pub(super) fn ticket(
    address: &Address,
    token: &Token,
    asks: &TicketRequest,
) -> Result<TicketResponse, NoHelp> {
    let not_understood = |error: String| {
        warn!(%error, "Not the answer of a computer");
        NoHelp::Refused
    };
    #[cfg(feature = "smart-connect")]
    if let Some(access) = token.access() {
        let asks = serde_json::to_vec(asks).map_err(|error| not_understood(error.to_string()))?;
        let answer = super::smart::ask(access, TICKETS, Some(asks))?;
        return serde_json::from_slice(&answer).map_err(|error| not_understood(error.to_string()));
    }
    let url = address.url(TICKETS);
    let request = agent_within(address, SHORT_TIMEOUT).post(url);
    let sent = request
        .header("Authorization", token.header())
        .send_json(asks);
    let answer = answered(sent)?.body_mut().read_json();
    answer.map_err(|error| not_understood(error.to_string()))
}

fn answered(
    sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<ureq::http::Response<ureq::Body>, NoHelp> {
    let response = sent.map_err(|error| {
        tracing::debug!(%error, "Another computer does not answer");
        NoHelp::NotReachable
    })?;
    helps(response.status().as_u16()).map(|()| response)
}

/// What the status of an answer means.
pub(super) const fn helps(status: u16) -> Result<(), NoHelp> {
    match status {
        200 => Ok(()),
        401 => Err(NoHelp::SignedOut),
        502..=504 => Err(NoHelp::NotReachable),
        _ => Err(NoHelp::Refused),
    }
}

/// Ends the pairing on the other side. Returns whether the computer was reached.
#[must_use]
pub fn sign_out(address: &Address, token: &Token) -> bool {
    #[cfg(feature = "smart-connect")]
    if let Some(access) = token.access() {
        return super::smart::sign_out(access);
    }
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
