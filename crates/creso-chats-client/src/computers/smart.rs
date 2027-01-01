//! Computers in other networks (Smart Connect). Here are also the same functions
//! for a build without it, where no text is an invitation.

use super::{Address, Admission, PairError, Visitor};
#[cfg(feature = "smart-connect")]
use super::{
    Token,
    pairing::{NoHelp, helps},
};

/// Whether `text` is an invitation and not an address. Never without Smart Connect.
#[must_use]
#[cfg_attr(
    not(feature = "smart-connect"),
    expect(clippy::missing_const_for_fn, reason = "does more with Smart Connect")
)]
pub fn is_invitation(text: &str) -> bool {
    #[cfg(feature = "smart-connect")]
    return creso_smart::Invitation::is_one(text);
    #[cfg(not(feature = "smart-connect"))]
    {
        let _ = text;
        false
    }
}

/// Pairs with the computer that made the invitation `text`. Waits for the network.
///
/// # Errors
/// See [`PairError`].
#[cfg(feature = "smart-connect")]
pub fn pair_invited(text: &str, visitor: &Visitor) -> Result<(Address, Admission), PairError> {
    let invitation = creso_smart::Invitation::read(text).map_err(|_| PairError::Damaged)?;
    let newcomer = creso_smart::Newcomer {
        label: &visitor.label,
        client_id: visitor.id.as_deref(),
        kind: "computer",
    };
    let paired = runtime().map_err(|error| PairError::NotReachable(error.to_string()))?;
    let paired = paired.block_on(creso_smart::Access::pair(&invitation, newcomer));
    let invited = paired.map_err(|error| match error {
        creso_smart::PairingError::Invitation(_) => PairError::Damaged,
        creso_smart::PairingError::Used => PairError::WrongCode,
        creso_smart::PairingError::TooOften => PairError::TooOften,
        creso_smart::PairingError::Answer => PairError::NoCresoEdit,
        creso_smart::PairingError::NotReachable(why) => PairError::NotReachable(why),
    })?;
    let address = Address::of_identity(&invited.access.computer());
    let admission = Admission {
        token: Token::smart(invited.access),
        host_id: invited.host_id,
        introduces: invited.connects,
    };
    Ok((address, admission))
}

/// A build without the feature cannot.
///
/// # Errors
/// Always.
#[cfg(not(feature = "smart-connect"))]
pub const fn pair_invited(
    _text: &str,
    _visitor: &Visitor,
) -> Result<(Address, Admission), PairError> {
    Err(PairError::Damaged)
}

#[cfg(feature = "smart-connect")]
pub(super) fn sign_out(access: &creso_smart::Access) -> bool {
    runtime().is_ok_and(|runtime| runtime.block_on(access.sign_out()))
}

/// Asks a computer for something over Smart Connect.
#[cfg(feature = "smart-connect")]
pub(super) fn ask(
    access: &creso_smart::Access,
    route: &str,
    json: Option<Vec<u8>>,
) -> Result<Vec<u8>, NoHelp> {
    let answer = runtime()
        .map_err(|_| NoHelp::NotReachable)?
        .block_on(access.ask(route, json));
    let answer = answer.map_err(|error| match error {
        creso_smart::LineError::NotPaired => NoHelp::SignedOut,
        error => {
            tracing::debug!(%error, "Another computer does not answer");
            NoHelp::NotReachable
        }
    })?;
    helps(answer.status).map(|()| answer.body)
}

#[cfg(feature = "smart-connect")]
fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}
