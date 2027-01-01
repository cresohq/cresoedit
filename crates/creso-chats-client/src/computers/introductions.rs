//! Computers that a phone introduces to this one, and phones that this one introduces to them.
//! Everything here waits for the network and the disk.

use creso_core::clock::unix_secs;
use creso_remote::{ConnectError, IntroductionDto, TicketRequest};
use tracing::error;

use super::pairing::{NoHelp, signed_in_at, ticket};
use super::{
    Address, Admission, ComputerStore, PairError, PairingLink, Saved, SavedComputer, StoreFailure,
    Token, Visitor, WaitingOffer, host_id_at, pair, pair_invited, sign_out,
};

impl From<NoHelp> for ConnectError {
    fn from(why: NoHelp) -> Self {
        match why {
            NoHelp::SignedOut | NoHelp::Refused => Self::Refused,
            NoHelp::NotReachable => Self::NotReachable,
        }
    }
}

fn not_saved(problem: &dyn std::fmt::Display) -> ConnectError {
    error!(%problem, "Could not use the list of computers");
    ConnectError::NotSaved
}

fn addresses(offer: &IntroductionDto) -> Vec<Address> {
    let read = offer.addresses.iter();
    read.filter_map(|address| PairingLink::read(address).ok())
        .map(|link| link.address)
        // Only an invitation leads there.
        .filter(|address| !address.is_smart())
        .collect()
}

/// The computer of `offer` in the list: by its ID, or by the address when an older version added
/// it. Never by its name, which two computers may have in common.
fn known<'a>(
    list: &'a [SavedComputer],
    offer: &IntroductionDto,
    at: &[Address],
) -> Option<&'a SavedComputer> {
    let same = |known: &&SavedComputer| known.host_id.as_ref() == Some(&offer.host_id);
    let older = |known: &&SavedComputer| known.host_id.is_none() && at.contains(&known.address);
    list.iter().find(same).or_else(|| list.iter().find(older))
}

/// Asks computers what they call themselves, so that none is added twice: those that an older
/// version added, and those at one of the addresses `at`. One that moved to a new machine with all
/// its files has a new ID there, and still takes the token.
fn learn_ids(store: &ComputerStore, saved: Saved, at: &[Address]) -> Result<Saved, StoreFailure> {
    let asked = saved
        .computers
        .iter()
        .filter(|known| known.host_id.is_none() || at.contains(&known.address));
    let told: Vec<(String, String)> = asked
        .filter_map(|known| {
            let token = store.token(&known.id).ok().flatten()?;
            Some((known.id.clone(), host_id_at(&known.address, &token)?))
        })
        .collect();
    if told.is_empty() {
        return Ok(saved);
    }
    store.change(|saved| {
        for (id, host_id) in told {
            if let Some(known) = saved.computers.iter_mut().find(|known| known.id == id) {
                known.host_id = Some(host_id);
            }
        }
    })
}

/// Connects to the computer of `waits` and adds it to the list. Returns whether the list changed.
///
/// With `smart` the user allows Smart
/// Connect, which reaches it from any network and is used first. `goes_on` is asked before anything
/// is kept: the user may have turned it off meanwhile.
///
/// # Errors
/// Only after [`ConnectError::NotReachable`] it is worth trying again.
pub fn take_offer(
    store: &ComputerStore,
    visitor: &Visitor,
    waits: &WaitingOffer,
    smart: bool,
    goes_on: impl Fn() -> bool,
) -> Result<bool, ConnectError> {
    let (offer, scanned_at) = (&waits.offer, waits.scanned_at_secs);
    let mut saved = store.load().map_err(|error| not_saved(&error))?;
    let at = addresses(offer);
    if saved.removed.keeps_away(&offer.host_id, scanned_at) {
        return Err(ConnectError::Removed);
    }
    if visitor.id.is_none() || visitor.id.as_ref() == Some(&offer.host_id) {
        return Err(ConnectError::NotAllowed);
    }
    if known(&saved.computers, offer, &at).is_none() {
        saved = learn_ids(store, saved, &at).map_err(|error| not_saved(&error))?;
    }
    let known = known(&saved.computers, offer, &at).cloned();
    if known.is_none() && saved.removed.keeps_address_away(&at, scanned_at) {
        return Err(ConnectError::Removed);
    }
    let invitation = offer.invitation.as_deref().filter(|_| smart);
    // The same scan may be told twice, and each new pairing interrupts the connection.
    let is_older = |known: &SavedComputer| scanned_at <= known.paired_at_secs;
    let is_smart = known.as_ref().is_some_and(|known| known.address.is_smart());
    if is_smart && (invitation.is_none() || known.as_ref().is_some_and(is_older)) {
        // An address here would not reach it elsewhere.
        return Ok(false);
    }
    let gets_smart = invitation.is_some() && !known.as_ref().is_some_and(is_older);
    let token = |known: &SavedComputer| store.token(&known.id).map_err(|error| not_saved(&error));
    let old = known.as_ref().map(token).transpose()?.flatten();
    let works = known
        .as_ref()
        .zip(old.as_ref())
        .is_some_and(|(known, token)| {
            known.host_id.is_some()
                && known.introduces
                && signed_in_at(&known.address, token).is_ok()
        });
    if works && !gets_smart {
        return Ok(false);
    }
    // The address the user chose stays while the computer is there.
    let chosen = known.as_ref().map(|known| known.address.clone());
    let others = at.into_iter().filter(|at| Some(at) != chosen.as_ref());
    let at: Vec<_> = chosen.iter().cloned().chain(others).collect();
    // One that is reached from anywhere must not get an address that only works here. One whose address
    // works keeps it until Smart Connect gets through, so the introduction waits for that.
    let at = if is_smart || works { Vec::new() } else { at };
    let (address, admission) = enter(invitation, &at, visitor, offer)?;
    let fits = admission.host_id.as_ref() == Some(&offer.host_id);
    if !fits || !goes_on() {
        let _ = sign_out(&address, &admission.token);
        return Err(ConnectError::Refused);
    }
    let kept = keep(
        store,
        waits,
        known.as_ref(),
        old.as_ref(),
        &address,
        &admission,
    );
    if let Err(why) = kept {
        // Nobody has the token now, so the other computer should not list it either.
        let _ = sign_out(&address, &admission.token);
        return Err(why);
    }
    // The other computer drops what it knows of this one. An older pairing has no name there.
    if let Some((known, old)) = known.zip(old) {
        let _ = sign_out(&known.address, &old);
    }
    Ok(true)
}

/// Uses the ticket with the invitation, or at the first address that takes it.
fn enter(
    invitation: Option<&str>,
    at: &[Address],
    visitor: &Visitor,
    offer: &IntroductionDto,
) -> Result<(Address, Admission), ConnectError> {
    let mut why = ConnectError::Refused;
    let invited = invitation.map(|invitation| pair_invited(invitation, visitor));
    let addressed = at.iter().map(|address| {
        let admission = pair(address, &offer.ticket, visitor)?;
        Ok((address.clone(), admission))
    });
    for entered in invited.into_iter().chain(addressed) {
        match entered {
            Ok(entered) => return Ok(entered),
            // Another computer may have this address now.
            Err(PairError::NotReachable(_) | PairError::TooOften) => {
                why = ConnectError::NotReachable;
            }
            Err(PairError::WrongCode | PairError::NoCresoEdit | PairError::Damaged) => {}
        }
    }
    Err(why)
}

fn keep(
    store: &ComputerStore,
    waits: &WaitingOffer,
    known: Option<&SavedComputer>,
    old: Option<&Token>,
    address: &Address,
    admission: &Admission,
) -> Result<(), ConnectError> {
    let offer = &waits.offer;
    let saved = store.load().map_err(|error| not_saved(&error))?;
    let name = Some(offer.name.trim()).filter(|name| !name.is_empty());
    let mut computer = known.cloned().unwrap_or_else(|| {
        let name = name.map_or_else(|| address.host(), str::to_owned);
        SavedComputer::new(name, address.clone(), &saved.computers)
    });
    computer.address = address.clone();
    computer.host_id = Some(offer.host_id.clone());
    computer.introduces = admission.introduces;
    computer.pairings = computer.pairings.wrapping_add(1);
    // The clock may have been set back since the scan.
    computer.paired_at_secs = unix_secs().max(waits.scanned_at_secs);
    let token = store.keep_token(&computer.id, &admission.token);
    token.map_err(|error| not_saved(&error))?;
    let (mut is_removed, mut is_listed) = (false, false);
    let id = computer.id.clone();
    let changed = store.change(|saved| {
        // The user may have removed or renamed it meanwhile.
        let place = saved.computers.iter_mut().find(|known| known.id == id);
        is_listed = place.is_some();
        let away = (saved.removed).keeps_away(&offer.host_id, waits.scanned_at_secs);
        is_removed = away || (known.is_some() && !is_listed);
        if is_removed {
            return;
        }
        saved
            .removed
            .forget(computer.host_id.as_ref(), &computer.address);
        match place {
            Some(place) => {
                computer.name.clone_from(&place.name);
                *place = computer;
            }
            None => saved.computers.push(computer),
        }
    });
    let why = match changed {
        Ok(_) if !is_removed => return Ok(()),
        Ok(_) => ConnectError::Removed,
        Err(error) => not_saved(&error),
    };
    let is_gone = is_removed && !is_listed;
    let back = old
        .filter(|_| !is_gone)
        .map_or_else(|| store.forget_token(&id), |old| store.keep_token(&id, old));
    if let Err(error) = back {
        error!(%error, "Could not put back the token of a computer");
    }
    Err(why)
}

/// Asks the computer `host_id` to let in the phone `client_id`.
///
/// The user paired the phone here at `paired_at`, in Unix time. The phone gets a one-time ticket, never the token of this computer.
/// Without `smart` a computer of Smart Connect is not asked.
///
/// # Errors
/// When the computer is not known, refuses, or does not answer. After [`ConnectError::Unknown`]
/// the list may have changed.
pub fn join(
    store: &ComputerStore,
    client_id: &str,
    paired_at: u64,
    host_id: &str,
    smart: bool,
) -> Result<IntroductionDto, ConnectError> {
    let saved = store.load().map_err(|error| not_saved(&error))?;
    let mut list = saved.computers.into_iter();
    let computer = list
        .find(|known| known.introduces && known.host_id.as_deref() == Some(host_id))
        .ok_or(ConnectError::Unknown)?;
    let token: Option<Token> = store
        .token(&computer.id)
        .map_err(|error| not_saved(&error))?;
    let token = token.ok_or(ConnectError::Refused)?;
    if token.is_smart() && !smart {
        return Err(ConnectError::NotReachable);
    }
    let asks = TicketRequest {
        client_id: client_id.to_owned(),
        scanned_ago_secs: Some(unix_secs().saturating_sub(paired_at)),
    };
    let answer = ticket(&computer.address, &token, &asks)?;
    if answer.host_id != host_id {
        // It moved to a new machine with its files. The phone hears of it under its new ID.
        let changed = store.change(|saved| {
            let known = saved.computers.iter_mut();
            for known in known.filter(|known| known.id == computer.id) {
                known.host_id = Some(answer.host_id.clone());
            }
        });
        changed.map_err(|error| not_saved(&error))?;
        return Err(ConnectError::Unknown);
    }
    let own = Some(&computer.address).filter(|address| !address.is_smart());
    let mut addresses: Vec<_> = own.map(ToString::to_string).into_iter().collect();
    addresses.extend(
        answer
            .address
            .filter(|address| !addresses.contains(address)),
    );
    Ok(IntroductionDto {
        host_id: answer.host_id,
        name: answer.host_name,
        addresses,
        ticket: answer.ticket,
        invitation: answer.invitation,
        scanned_ago_secs: None,
    })
}

#[cfg(test)]
mod tests;
