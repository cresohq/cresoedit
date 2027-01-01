//! The chats of other computers that run `CresoEdit`.
//!
//! Each computer has a copy of its own, a connection of its own, and requests of its own; only the
//! paths of its projects say where a chat is (`creso_chats_client::away`). Views use the same
//! functions as for the chats of this computer. Without a computer there is nothing of this: no
//! connection, no timer, and nothing to read while drawing.

mod saving;

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_channel::Receiver;
use creso_chats_client::away;
use creso_chats_client::computers::{
    Address, AddressError, ComputerEvent, ComputerLine, ComputerState, ComputerStore, Folds,
    PairError, PairingLink, Path as Way, SavedComputer, StoreFailure, Token, Visitor, connect,
    is_invitation, pair, pair_invited, sign_out,
};
use creso_chats_client::copy::{Accounts, Applied, ChatCopy, ChatKey, ChatsCopy};
use creso_chats_client::protocol::{AboutComputer, Answer, PhoneCommand, ToLogic};
use creso_chats_client::words::ChatError;
use creso_kit::{App, Global, Task};

use crate::chats::{self, Waiting};
use crate::editor::AgentHost;
use crate::link::Link;
use crate::phone::{self, Phones};
use saving::{Looks, Paired, SAVES, keep};

mod folded;
mod removing;
mod smart;

use folded::folds;
pub use folded::{folded, toggle_projects};
pub use removing::remove;
use removing::{ended, take_off};
pub use smart::{allow_smart, use_only_relay};
use smart::{is_smart_allowed, keep_soon, may_sign_out, set_path};

/// A computer the user added.
#[derive(Debug, Clone)]
pub struct Computer {
    pub id: String,
    pub name: String,
    pub address: Address,
    pub state: ComputerState,
    /// What it told about itself last.
    pub about: Option<Arc<AboutComputer>>,
    /// The way the data takes now, with Smart Connect.
    pub path: Option<Way>,
    /// Whether only the relay is used, for tests. `None` for a computer with an address.
    pub only_relay: Option<bool>,
}

/// All of them, for the views that list them. It changes only when one of them does, not with
/// every word of a chat.
#[derive(Debug, Default)]
pub struct Computers {
    list: Vec<Computer>,
    folds: Folds,
    /// How often each one was paired, as far as the connection here knows.
    pairings: HashMap<String, u32>,
    /// The ones the user removed here, which the list on the disk may still have for a moment.
    gone: BTreeSet<String>,
    was_read: bool,
    /// Counts the computers the user added here, which a list read before does not have.
    added: u64,
    /// The last reading of the list that counted.
    reading: u64,
    /// The list cannot be read, so nothing may be saved over it.
    pub broken: Option<String>,
}

impl Global for Computers {}

/// What is known about the chats of one computer.
#[derive(Default)]
struct Away {
    copy: ChatsCopy,
    accounts: Arc<Accounts>,
}

/// The copies, by the id of the computer. Views of its projects read them.
#[derive(Default)]
struct Copies(HashMap<String, Away>);

impl Global for Copies {}

/// The connections, which no view reads.
#[derive(Default)]
struct Lines(HashMap<String, Line>);

impl Global for Lines {}

struct Line {
    says: ComputerLine,
    token: Token,
    waiting: HashMap<u64, Waiting>,
    _hears: Task<()>,
}

/// Why a computer could not be added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddError {
    Address,
    Pairing(PairError),
    /// It is an invitation, and the user turned Smart Connect off.
    SmartOff,
    /// The saved list cannot be read, so nothing may be written over it.
    ListBroken,
    /// The list or the token could not be saved.
    NotSaved(String),
}

impl From<AddressError> for AddError {
    fn from(_: AddressError) -> Self {
        Self::Address
    }
}

/// The computers. Empty until the list is read.
#[must_use]
pub fn computers(cx: &App) -> &[Computer] {
    cx.try_global::<Computers>()
        .map_or(&[], |computers| &computers.list)
}

/// Why the list cannot be used, if that is so.
#[must_use]
pub fn broken(cx: &App) -> Option<&str> {
    cx.try_global::<Computers>()?.broken.as_deref()
}

/// The computer the project at `path` is on, if that is another one.
#[must_use]
pub fn computer_of<'a>(path: &Path, cx: &'a App) -> Option<&'a Computer> {
    by_id(away::computer(path)?, cx)
}

fn by_id<'a>(id: &str, cx: &'a App) -> Option<&'a Computer> {
    computers(cx).iter().find(|computer| computer.id == id)
}

/// Reads the list and connects to every computer that is not connected yet, or that was paired
/// anew. Returns at once. The chat manager adds computers too, and says so.
pub fn load(cx: &App) {
    static READINGS: AtomicU64 = AtomicU64::new(1);
    let reading = READINGS.fetch_add(1, Ordering::Relaxed);
    let read = cx.background_executor().spawn(async {
        let store = ComputerStore::of_user()?;
        let saved = store.load()?;
        let with_token = saved.computers.into_iter().map(|computer| {
            let token = store.token(&computer.id).unwrap_or_else(|error| {
                tracing::warn!(%error, "Could not read the token of a computer");
                None
            });
            (computer, token)
        });
        Ok::<_, StoreFailure>((with_token.collect::<Vec<_>>(), saved.folds))
    });
    let added = cx.try_global::<Computers>().map_or(0, |all| all.added);
    cx.spawn(async move |cx| {
        let read = read.await;
        cx.update(|cx| match read {
            // Each change is followed by a reading, so a later one knows everything this one does.
            Ok(_) if cx.default_global::<Computers>().reading > reading => {}
            Ok((list, folds)) => {
                cx.default_global::<Computers>().reading = reading;
                let is_current = cx.default_global::<Computers>().added == added;
                take_list(list, folds, is_current, cx);
                if !is_current {
                    load(cx);
                }
            }
            Err(error) => {
                tracing::error!(%error, "Could not read the list of computers");
                cx.default_global::<Computers>().broken = Some(error.to_string());
            }
        });
    })
    .detach();
}

/// The manager changed the list, for example because a phone introduced a computer, or the user
/// removed one from the paired devices.
pub(crate) fn list_changed(cx: &App) {
    // The program reads it at the start anyway.
    if cx.try_global::<Computers>().is_some_and(|all| all.was_read) {
        load(cx);
    }
}

/// Takes over the list on the disk. While `is_current`, a computer that is not on it is gone.
fn take_list(
    list: Vec<(SavedComputer, Option<Token>)>,
    folds: Folds,
    is_current: bool,
    cx: &mut App,
) {
    let all = cx.try_global::<Computers>();
    if all.is_none_or(|all| !all.was_read || all.broken.is_some()) {
        let all = cx.default_global::<Computers>();
        if !all.was_read {
            all.folds = folds;
        }
        all.was_read = true;
        all.broken = None;
    }
    if is_current {
        let is_listed = |id: &str| list.iter().any(|(listed, _)| listed.id == id);
        let known = computers(cx).iter().map(|known| known.id.clone());
        let gone: Vec<_> = known.filter(|id| !is_listed(id)).collect();
        for id in gone {
            take_off(&id, cx);
            // It may come back, and nothing says any more that it is there.
            cx.default_global::<Computers>().gone.remove(&id);
        }
    }
    for (mut computer, token) in list {
        let all = cx.default_global::<Computers>();
        let is_connected = all.pairings.get(&computer.id) == Some(&computer.pairings);
        if is_connected || all.gone.contains(&computer.id) {
            continue;
        }
        if let Some(known) = by_id(&computer.id, cx) {
            computer.name.clone_from(&known.name);
            disconnect(&computer.id, cx);
        }
        enlist(computer, token, cx);
    }
}

/// Shows a computer and connects to it.
fn enlist(saved: SavedComputer, token: Option<Token>, cx: &mut App) {
    let id = saved.id.clone();
    let only_relay = token.as_ref().and_then(Token::only_relay);
    let token = token.filter(|_| only_relay.is_none() || is_smart_allowed(cx));
    let state = match (&token, only_relay) {
        (Some(_), _) => ComputerState::Connecting,
        (None, Some(_)) => ComputerState::SmartOff,
        // Without a token only pairing again helps.
        (None, None) => ComputerState::Revoked,
    };
    let computers = cx.default_global::<Computers>();
    computers.pairings.insert(id.clone(), saved.pairings);
    let computer = Computer {
        id: saved.id,
        name: saved.name,
        address: saved.address.clone(),
        state,
        about: None,
        path: None,
        only_relay,
    };
    let list = &mut computers.list;
    match list.iter_mut().find(|known| known.id == id) {
        Some(known) => *known = computer,
        None => list.push(computer),
    }
    cx.default_global::<Copies>()
        .0
        .entry(id.clone())
        .or_default();
    let Some(token) = token else {
        return;
    };
    match connect(&id, saved.address, token.clone()) {
        Ok((line, events)) => {
            let hears = listen(id.clone(), events, cx);
            let line = Line {
                says: line,
                token,
                waiting: HashMap::new(),
                _hears: hears,
            };
            cx.default_global::<Lines>().0.insert(id, line);
        }
        Err(error) => set_state(&id, ComputerState::NotReachable(error.to_string()), cx),
    }
}

fn listen(id: String, events: Receiver<ComputerEvent>, cx: &App) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(event) = events.recv().await {
            cx.update(|cx| hear(&id, event, cx));
        }
        // The pairing ended, and nothing is heard any more.
        cx.update(|cx| {
            disconnect(&id, cx);
            set_path(&id, None, cx);
        });
    })
}

/// Adds the computer that `address` names, which may be the whole link it shows, or pairs again
/// with one of the list: the one with that address, or `again`, whose address may have changed.
pub fn add(
    again: Option<&str>,
    address: &str,
    code: &str,
    cx: &App,
    then: impl FnOnce(Result<(), AddError>, &mut App) + 'static,
) {
    let again = again.map(str::to_owned);
    let invitation = is_invitation(address).then(|| address.to_owned());
    let smart = is_smart_allowed(cx);
    let link = PairingLink::read(address);
    let code = Some(code.trim()).filter(|code| !code.is_empty());
    let code = code.map(str::to_owned);
    let writable = cx
        .try_global::<Computers>()
        .is_none_or(|computers| computers.broken.is_none());
    let paired = cx.background_executor().spawn(async move {
        let not_saved = |error: &dyn std::fmt::Display| AddError::NotSaved(error.to_string());
        if invitation.is_some() && !smart {
            return Err(AddError::SmartOff);
        }
        let link = if invitation.is_some() {
            None
        } else {
            Some(link?)
        };
        if !writable {
            return Err(AddError::ListBroken);
        }
        let store = ComputerStore::of_user().map_err(|error| not_saved(&error))?;
        let saved = store.load().map_err(|error| not_saved(&error))?;
        let visitor = Visitor::here();
        let admitted = match (link, invitation) {
            (Some(link), _) => {
                let code = code.or(link.code).unwrap_or_default();
                pair(&link.address, &code, &visitor).map(|admission| (link.address, admission))
            }
            (None, invitation) => pair_invited(&invitation.unwrap_or_default(), &visitor),
        };
        let (address, admission) = admitted.map_err(AddError::Pairing)?;
        let computer = saving::entry(&saved, again.as_deref(), &address, &admission);
        let before = saved.computers.iter().find(|known| known.id == computer.id);
        let before = before.map_or(address, |known| known.address.clone());
        let paired = Paired {
            store,
            computer,
            token: admission.token,
            before,
        };
        keep(&paired).map(|old| (paired, old))
    });
    cx.spawn(async move |cx| {
        let paired = paired.await;
        cx.update(|cx| {
            let added = paired.map(|(mut paired, old)| {
                let id = paired.computer.id.clone();
                if let Some(known) = by_id(&id, cx) {
                    paired.computer.name.clone_from(&known.name);
                }
                disconnect(&id, cx);
                // It may have been removed while it was paired.
                let computers = cx.default_global::<Computers>();
                computers.gone.remove(&id);
                computers.added += 1;
                enlist(paired.computer, Some(paired.token), cx);
                tell_manager(cx);
                if let Some(old) = old.filter(|old| may_sign_out(old, cx)) {
                    let ends = async move {
                        let ended = sign_out(&paired.before, &old);
                        tracing::debug!(ended, "The token from before is not needed any more");
                    };
                    cx.background_executor().spawn(ends).detach();
                }
            });
            then(added, cx);
        });
    })
    .detach();
}

/// The manager brings phones to the computers of the list. Without phones it does not need it.
fn tell_manager(cx: &mut App) {
    if Phones::status(cx).is_serving() {
        phone::command(PhoneCommand::Look, cx, |_, _| {});
    }
}

impl Computers {
    fn forget(&mut self, id: &str) {
        self.list.retain(|computer| computer.id != id);
        self.folds.remote.remove(id);
        self.pairings.remove(id);
        self.gone.insert(id.to_owned());
    }
}

/// Saves the names and what is folded.
fn save(cx: &App) {
    let names = computers(cx).iter();
    let looks = Looks {
        names: names.map(|it| (it.id.clone(), it.name.clone())).collect(),
        folds: folds(cx),
    };
    let order = SAVES.next();
    let saves = cx.background_executor().spawn(async move {
        let saved = ComputerStore::of_user().and_then(|store| SAVES.write(&store, &looks, order));
        if let Err(error) = saved {
            tracing::error!(%error, "Could not save the list of computers");
        }
    });
    saves.detach();
}

/// Gives a computer another name on this one. An empty name is refused.
pub fn rename(id: &str, name: &str, cx: &mut App) -> bool {
    let name = name.trim();
    if name.is_empty() {
        return false;
    }
    let computers = cx.default_global::<Computers>();
    let computer = computers.list.iter_mut().find(|computer| computer.id == id);
    if let Some(computer) = computer {
        name.clone_into(&mut computer.name);
        save(cx);
    }
    true
}

/// Does not wait for the next attempt to reach a computer.
pub fn try_now(id: &str, cx: &mut App) {
    if let Some(line) = cx.default_global::<Lines>().0.get(id) {
        line.says.try_now();
        set_state(id, ComputerState::Connecting, cx);
    }
}

/// Ends a connection. Who waits for an answer hears that it does not come.
fn disconnect(id: &str, cx: &mut App) {
    let Some(line) = cx.default_global::<Lines>().0.remove(id) else {
        return;
    };
    let gone = ChatError::ComputerNotReachable;
    // What shows already is taken back as well.
    if let Some(applied) = change(id, cx, |copy| copy.connection_lost(&gone)) {
        react(id, applied, cx);
    }
    for (_, waiting) in line.waiting {
        waiting(Err(gone.clone()), cx);
    }
}

fn set_state(id: &str, state: ComputerState, cx: &mut App) {
    let changes = by_id(id, cx).is_some_and(|computer| computer.state != state);
    if changes {
        let computers = &mut cx.global_mut::<Computers>().list;
        if let Some(computer) = computers.iter_mut().find(|computer| computer.id == id) {
            computer.state = state;
        }
    }
}

fn hear(id: &str, event: ComputerEvent, cx: &mut App) {
    match event {
        ComputerEvent::State(state) => {
            let connected = state == ComputerState::Connected;
            set_state(id, state, cx);
            if connected {
                say_shown(id, cx);
            }
        }
        ComputerEvent::Path(path) => set_path(id, path, cx),
        ComputerEvent::Ended => ended(id, cx),
        ComputerEvent::Renewed(token) => {
            if let Some(line) = cx.default_global::<Lines>().0.get_mut(id) {
                // The user may have changed the way meanwhile.
                let only_relay = line.token.only_relay().unwrap_or_default();
                line.token = token.with_only_relay(only_relay);
                let token = line.token.clone();
                keep_soon(id, token, cx);
            }
        }
        ComputerEvent::Said(batch) => {
            let Some(copy) = copy(id, cx) else {
                return;
            };
            let applied = match copy.apply_answers(batch) {
                Ok(applied) => {
                    let outgoing = copy.take_outgoing();
                    say(id, outgoing, cx);
                    Some(applied)
                }
                Err(batch) => change(id, cx, |copy| copy.apply(batch)),
            };
            if let Some(applied) = applied {
                react(id, applied, cx);
            }
        }
        ComputerEvent::Settled(requests) => {
            for (number, result) in requests {
                let result = result.map(|()| Answer::Nothing);
                if let Some(applied) = change(id, cx, |copy| copy.answer(number, result)) {
                    react(id, applied, cx);
                }
            }
        }
    }
}

/// Says what the windows here show of the computer, which does not know it.
fn say_shown(id: &str, cx: &mut App) {
    let Some(link) = cx.try_global::<Link>() else {
        return;
    };
    let of_it = |path: &Path| away::computer(path) == Some(id);
    let shown = link.shown.values().filter_map(crate::shown::Shown::project);
    let shown: BTreeSet<_> = shown.filter(|path| of_it(path)).collect();
    for project in shown {
        chats::read_shown(project, cx);
    }
}

fn react(id: &str, mut applied: Applied, cx: &mut App) {
    let replies = std::mem::take(&mut applied.replies);
    if applied.accounts
        && let Some(away) = cx.default_global::<Copies>().0.get_mut(id)
    {
        away.accounts = Arc::clone(away.copy.accounts());
    }
    if applied.computer {
        let mut renamed = false;
        let about = copy(id, cx).and_then(|copy| copy.computer().cloned());
        let computers = &mut cx.default_global::<Computers>().list;
        if let Some(computer) = computers.iter_mut().find(|computer| computer.id == id) {
            let told = about.as_ref().map(|about| about.name.as_str());
            let named =
                told.filter(|name| !name.is_empty() && computer.name == computer.address.host());
            // Until the user gives it another name, it has the one it gave itself.
            if let Some(name) = named.map(str::to_owned) {
                computer.name = name;
                renamed = true;
            }
            computer.about = about;
        }
        if renamed {
            save(cx);
        }
    }
    if let Some(host) = AgentHost::get(cx) {
        (host.chats_applied)(&applied, cx);
    }
    for (number, answer) in replies {
        let line = cx.default_global::<Lines>().0.get_mut(id);
        if let Some(waiting) = line.and_then(|line| line.waiting.remove(&number)) {
            waiting(answer, cx);
        }
    }
}

/// The copy of the chats of a computer.
pub(crate) fn copy<'a>(id: &str, cx: &'a App) -> Option<&'a ChatsCopy> {
    Some(&cx.try_global::<Copies>()?.0.get(id)?.copy)
}

pub(crate) fn accounts<'a>(id: &str, cx: &'a App) -> Option<&'a Accounts> {
    Some(&cx.try_global::<Copies>()?.0.get(id)?.accounts)
}

/// The project and the computer of the chat `key`.
pub(crate) fn chat(key: ChatKey, cx: &App) -> Option<(&str, &Path, &ChatCopy)> {
    let mut copies = cx.try_global::<Copies>()?.0.iter();
    copies.find_map(|(id, away)| {
        let (project, chat) = away.copy.chat(key)?;
        Some((id.as_str(), project, chat))
    })
}

/// Changes a copy: the views of the projects of this computer are drawn again.
pub(crate) fn change<R>(
    id: &str,
    cx: &mut App,
    change: impl FnOnce(&mut ChatsCopy) -> R,
) -> Option<R> {
    if !cx.has_global::<Copies>() {
        return None;
    }
    let copy = &mut cx.global_mut::<Copies>().0.get_mut(id)?.copy;
    let result = change(copy);
    let outgoing = copy.take_outgoing();
    say(id, outgoing, cx);
    Some(result)
}

/// Says something to a computer. The connection keeps it until it is settled.
pub(crate) fn say(id: &str, messages: Vec<ToLogic>, cx: &App) {
    let line = cx.try_global::<Lines>().and_then(|lines| lines.0.get(id));
    if let Some(line) = line {
        for message in messages {
            line.says.say(message);
        }
    }
}

/// Keeps who waits for the answer to the request `asked`.
pub(crate) fn wait(id: &str, asked: Result<u64, ChatError>, then: Waiting, cx: &mut App) {
    let line = cx.default_global::<Lines>().0.get_mut(id);
    match (asked, line) {
        (Ok(number), Some(line)) => {
            line.waiting.insert(number, then);
        }
        (Ok(number), None) => {
            // There is no connection that could settle it. The window that asks is being updated,
            // and `react` reads it.
            let id = id.to_owned();
            cx.defer(move |cx| {
                let gone = ChatError::ComputerNotReachable;
                let applied = change(&id, cx, |copy| copy.refuse(number, gone.clone()));
                if let Some(applied) = applied {
                    react(&id, applied, cx);
                }
                then(Err(gone), cx);
            });
        }
        (Err(error), _) => cx.defer(|cx| then(Err(error), cx)),
    }
}

/// Shows a computer that is not there, for tests and measurements.
#[cfg(any(test, feature = "test-support"))]
pub fn enlist_for_test(
    computer: Computer,
    batch: Option<creso_chats_client::protocol::Batch>,
    cx: &mut App,
) {
    let id = computer.id.clone();
    cx.default_global::<Computers>().list.push(computer);
    cx.default_global::<Copies>()
        .0
        .entry(id.clone())
        .or_default();
    if let Some(batch) = batch {
        hear(&id, ComputerEvent::Said(away::batch_here(&id, batch)), cx);
    }
}

#[cfg(test)]
mod tests;
