//! The chats of other computers that run `CresoEdit`.
//!
//! Each computer has a copy of its own, a connection of its own, and requests of its own; only the
//! paths of its projects say where a chat is (`creso_chats_client::away`). Views use the same
//! functions as for the chats of this computer. Without a computer there is nothing of this: no
//! connection, no timer, and nothing to read while drawing.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_channel::Receiver;
use creso_chats_client::away;
use creso_chats_client::computers::{
    Address, AddressError, ComputerEvent, ComputerLine, ComputerState, ComputerStore, Folds,
    PairError, PairingLink, SavedComputer, StoreFailure, Token, connect, pair, sign_out,
};
use creso_chats_client::copy::{Accounts, Applied, ChatCopy, ChatKey, ChatsCopy};
use creso_chats_client::protocol::{AboutComputer, Answer, ToLogic};
use creso_chats_client::words::ChatError;
use creso_kit::{App, Global, Task};

use crate::chats::{self, Waiting};
use crate::editor::AgentHost;
use crate::link::Link;

/// A computer the user added.
#[derive(Debug, Clone)]
pub struct Computer {
    pub id: String,
    pub name: String,
    pub address: Address,
    pub state: ComputerState,
    /// What it told about itself last.
    pub about: Option<Arc<AboutComputer>>,
}

/// All of them, for the views that list them. It changes only when one of them does, not with
/// every word of a chat.
#[derive(Debug, Default)]
pub struct Computers {
    list: Vec<Computer>,
    folds: Folds,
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
    waiting: HashMap<u64, Waiting>,
    _hears: Task<()>,
}

/// Why a computer could not be added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddError {
    Address,
    Pairing(PairError),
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

/// Reads the list and connects to every computer. Returns at once.
pub fn load(cx: &App) {
    let read = cx.background_executor().spawn(async {
        let store = ComputerStore::of_user()?;
        let (list, folds) = store.load()?;
        let with_token = list.into_iter().map(|computer| {
            let token = store.token(&computer.id).unwrap_or_else(|error| {
                tracing::warn!(%error, "Could not read the token of a computer");
                None
            });
            (computer, token)
        });
        Ok::<_, StoreFailure>((with_token.collect::<Vec<_>>(), folds))
    });
    cx.spawn(async move |cx| {
        let read = read.await;
        cx.update(|cx| match read {
            Ok((list, folds)) => {
                if folds != Folds::default() {
                    cx.default_global::<Computers>().folds = folds;
                }
                for (computer, token) in list {
                    enlist(computer, token, cx);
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

/// Shows a computer and connects to it.
fn enlist(saved: SavedComputer, token: Option<Token>, cx: &mut App) {
    let id = saved.id.clone();
    let state = if token.is_some() {
        ComputerState::Connecting
    } else {
        // Without a token only pairing again helps.
        ComputerState::Revoked
    };
    let computers = &mut cx.default_global::<Computers>().list;
    computers.retain(|computer| computer.id != id);
    computers.push(Computer {
        id: saved.id,
        name: saved.name,
        address: saved.address.clone(),
        state,
        about: None,
    });
    cx.default_global::<Copies>()
        .0
        .entry(id.clone())
        .or_default();
    let Some(token) = token else {
        return;
    };
    match connect(&id, saved.address, token) {
        Ok((line, events)) => {
            let hears = listen(id.clone(), events, cx);
            let line = Line {
                says: line,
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
        cx.update(|cx| disconnect(&id, cx));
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
    let link = PairingLink::read(address);
    let code = Some(code.trim()).filter(|code| !code.is_empty());
    let code = code.map(str::to_owned);
    let known: Vec<SavedComputer> = computers(cx).iter().map(saved).collect();
    let writable = cx
        .try_global::<Computers>()
        .is_none_or(|computers| computers.broken.is_none());
    let paired = cx.background_executor().spawn(async move {
        let not_saved = |error: &dyn std::fmt::Display| AddError::NotSaved(error.to_string());
        let link = link?;
        let code = code.or(link.code).unwrap_or_default();
        if !writable {
            return Err(AddError::ListBroken);
        }
        let store = ComputerStore::of_user().map_err(|error| not_saved(&error))?;
        let label = format!("CresoEdit – {}", creso_remote::resolve_host_name());
        let token = pair(&link.address, &code, &label).map_err(AddError::Pairing)?;
        let mut computer = known
            .iter()
            .find(|known| again.as_ref() == Some(&known.id))
            .or_else(|| known.iter().find(|known| known.address == link.address))
            .cloned()
            .unwrap_or_else(|| {
                SavedComputer::new(link.address.host(), link.address.clone(), &known)
            });
        let before = computer.address.clone();
        computer.address = link.address;
        Ok(Paired {
            store,
            computer,
            token,
            before,
        })
    });
    cx.spawn(async move |cx| {
        let paired = match paired.await {
            Ok(paired) => paired,
            Err(error) => {
                cx.update(|cx| then(Err(error), cx));
                return;
            }
        };
        // Another computer may have got another name, or be gone, since pairing began.
        let (list, folds, order) = cx.update(|cx| {
            let mut list: Vec<_> = computers(cx).iter().map(saved).collect();
            list.retain(|known| known.id != paired.computer.id);
            list.push(paired.computer.clone());
            (list, folds(cx), SAVES.next())
        });
        let kept = cx.background_executor().spawn(async move {
            let kept = keep(&paired, &list, &folds, order);
            kept.map(|old| (paired, old))
        });
        let kept = kept.await;
        cx.update(|cx| {
            let added = kept.map(|(paired, old)| {
                disconnect(&paired.computer.id, cx);
                enlist(paired.computer, Some(paired.token), cx);
                // It may have changed again while it was written.
                save(cx);
                if let Some(old) = old {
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

/// A computer that gave this one a token.
struct Paired {
    store: ComputerStore,
    computer: SavedComputer,
    token: Token,
    /// Where it was reached before it was paired again.
    before: Address,
}

/// Keeps the token and the list. Returns the token the computer had before, which nobody needs
/// any more. When something fails, everything is as before.
fn keep(
    paired: &Paired,
    list: &[SavedComputer],
    folds: &Folds,
    order: u64,
) -> Result<Option<Token>, AddError> {
    let not_saved = |error: &dyn std::fmt::Display| AddError::NotSaved(error.to_string());
    let (store, id) = (&paired.store, &paired.computer.id);
    let old = store.token(id).unwrap_or_else(|error| {
        tracing::warn!(%error, "Could not read the token of a computer");
        None
    });
    let kept = store.keep_token(id, &paired.token);
    let kept = kept.map_err(|error| not_saved(&error));
    let saved = kept.and_then(|()| {
        let saved = SAVES.write(store, list, folds, order);
        saved.map_err(|error| not_saved(&error))
    });
    let Err(error) = saved else {
        return Ok(old);
    };
    let back = old
        .as_ref()
        .map_or_else(|| store.forget_token(id), |old| store.keep_token(id, old));
    if let Err(error) = back {
        tracing::error!(%error, "Could not put back the token of a computer");
    }
    // Nobody has the token now, so the other computer should not list it either.
    let _ = sign_out(&paired.computer.address, &paired.token);
    Err(error)
}

/// Writes the list one after the other, and never an older one over a newer one.
struct Saves {
    next: AtomicU64,
    /// The number of the newest list on the disk.
    written: Mutex<u64>,
}

static SAVES: Saves = Saves {
    next: AtomicU64::new(1),
    written: Mutex::new(0),
};

impl Saves {
    /// The place of a list in the order in which they were made.
    fn next(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    fn write(
        &self,
        store: &ComputerStore,
        list: &[SavedComputer],
        folds: &Folds,
        order: u64,
    ) -> Result<(), StoreFailure> {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if order > *written {
            store.save(list, folds)?;
            *written = order;
        }
        drop(written);
        Ok(())
    }
}

fn saved(computer: &Computer) -> SavedComputer {
    SavedComputer {
        id: computer.id.clone(),
        name: computer.name.clone(),
        address: computer.address.clone(),
    }
}

impl Computers {
    fn forget(&mut self, id: &str) {
        self.list.retain(|computer| computer.id != id);
        self.folds.remote.remove(id);
    }
}

fn folds(cx: &App) -> Folds {
    cx.try_global::<Computers>()
        .map_or_default(|all| all.folds.clone())
}

/// The saved preference, even while a search reveals the projects. None means this computer.
#[must_use]
pub fn folded(id: Option<&str>, cx: &App) -> bool {
    cx.try_global::<Computers>()
        .is_some_and(|all| id.map_or(all.folds.local, |id| all.folds.remote.contains(id)))
}

/// Toggle a Projects section in all windows.
pub fn toggle_projects(id: Option<&str>, cx: &mut App) {
    if id.is_some_and(|id| by_id(id, cx).is_none()) {
        return;
    }
    let folds = &mut cx.default_global::<Computers>().folds;
    if let Some(id) = id {
        if !folds.remote.remove(id) {
            folds.remote.insert(id.to_owned());
        }
    } else {
        folds.local = !folds.local;
    }
    save(cx);
}

/// Saves the list as it is now.
fn save(cx: &App) {
    let list: Vec<_> = computers(cx).iter().map(saved).collect();
    let folds = folds(cx);
    let order = SAVES.next();
    let saves = cx.background_executor().spawn(async move {
        let saved =
            ComputerStore::of_user().and_then(|store| SAVES.write(&store, &list, &folds, order));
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

/// Forgets a computer and signs out of it, if it can be reached.
pub fn remove(id: &str, cx: &mut App) {
    let Some(computer) = by_id(id, cx).map(saved) else {
        return;
    };
    disconnect(id, cx);
    let computers = cx.default_global::<Computers>();
    computers.forget(id);
    cx.default_global::<Copies>().0.remove(id);
    save(cx);
    let forget = cx.background_executor().spawn(async move {
        let store = match ComputerStore::of_user() {
            Ok(store) => store,
            Err(error) => {
                tracing::error!(%error, "Could not sign out of a computer");
                return;
            }
        };
        match store.token(&computer.id) {
            Ok(Some(token)) => drop(sign_out(&computer.address, &token)),
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, "Could not read the token of a computer"),
        }
        if let Err(error) = store.forget_token(&computer.id) {
            tracing::error!(%error, "Could not delete the token of a computer");
        }
    });
    forget.detach();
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
