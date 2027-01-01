//! The programs that show the chats and give commands.
//!
//! A client connects, says what it wants ([`ToLogic`]), and gets [`Batch`]es: what changed since
//! the last one, and the answers. What to send is found by comparing the state with what the
//! client has (`shadow.rs`), once everything that runs has finished and only after a change.
//! Nothing here runs on a timer.

mod actions;
mod commands;
mod computers;
mod late;
mod rewind;
mod shadow;
#[cfg(test)]
mod tests;

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use creso_chats_client::protocol::{
    Answer, BATCHES_AHEAD, Batch, Change, ChatChange, FromLogic, LimitLift, LimitResetAccount,
    OPEN_REQUESTS, Outcome, ProjectChange, Reply, ToComputer, ToLogic,
};
use creso_chats_client::remote::RemoteShadow;
use creso_extension_api::targets::{Phase, Status};
use tracing::{debug, warn};

use crate::agent_registry::AgentRegistry;
use crate::context::{Cx, Holds, Host, Reads};
use crate::phone::{self, Phone};
use crate::words::{ChatError, ChatText};
pub(crate) use computers::serve as serve_computer;
use late::Late;
pub(crate) use late::once_ended;
use shadow::Shadow;

/// The most events kept for a client that does not read. The oldest are dropped.
const MOST_EVENTS: usize = 256;

/// Names a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClientId(u64);

/// All connected clients.
#[derive(Debug, Default)]
pub struct Clients {
    list: BTreeMap<ClientId, Client>,
    last_id: u64,
    /// The next comparison will run.
    scheduled: bool,
    /// Something besides the chats may have changed.
    accounts_changed: bool,
    /// Who renames a project folder: one at a time, as the store notes one rename.
    moving: Option<ClientId>,
    /// How many answers wait until something is saved.
    saving: usize,
}

impl Clients {
    /// Whether another client than `id` renames a project folder.
    fn others_move(&self, id: ClientId) -> bool {
        self.moving.is_some_and(|moving| moving != id)
    }

    /// The projects the windows of the client show.
    pub(crate) fn open_in(&self, id: ClientId) -> Vec<PathBuf> {
        let client = self.list.get(&id);
        let open = client.into_iter().flat_map(|client| &client.open);
        open.map(|(project, _)| project.clone()).collect()
    }

    /// The same for a client that ends: quitting may have closed its last window already.
    pub(crate) fn open_at_end(&self, id: ClientId) -> Vec<PathBuf> {
        let open = self.open_in(id);
        if open.is_empty() {
            let client = self.list.get(&id);
            return client
                .and_then(|client| client.closed_last.clone())
                .into_iter()
                .collect();
        }
        open
    }

    /// The projects that any window of an editor shows.
    pub(crate) fn all_open(&self) -> BTreeSet<PathBuf> {
        let editors = self.list.values().filter(|client| !client.is_terminal);
        let open = editors.flat_map(|client| &client.open);
        open.map(|(project, _)| project.clone()).collect()
    }

    /// The projects that any program shows.
    pub(crate) fn all_shown(&self) -> BTreeSet<PathBuf> {
        let open = self.list.values().flat_map(|client| &client.open);
        open.map(|(project, _)| project.clone()).collect()
    }

    /// The editor a window of which shows `project`.
    pub(crate) fn showing(&self, project: &Path) -> Option<ClientId> {
        let mut newest_first = self.list.keys().rev();
        newest_first
            .find(|id| !self.is_terminal(**id) && self.shows(**id, project))
            .copied()
    }

    /// Whether the client is a program in a terminal, which does nothing an editor does.
    pub(crate) fn is_terminal(&self, id: ClientId) -> bool {
        self.list.get(&id).is_some_and(|client| client.is_terminal)
    }

    /// Whether a terminal shows this chat.
    pub(crate) fn in_terminal(&self, project: &Path, chat_id: &str) -> bool {
        let terminals = self.list.values().filter(|client| client.is_terminal);
        let mut read = terminals.filter_map(|client| client.reads.get(project));
        read.any(|chats| chats.iter().any(|chat| chat == chat_id))
    }

    /// Whether a window of the client shows `project`.
    pub(crate) fn shows(&self, id: ClientId, project: &Path) -> bool {
        let client = self.list.get(&id);
        client.is_some_and(|client| client.open.iter().any(|(open, _)| open == project))
    }
}

/// A chat, by project and id.
type ChatPath = (PathBuf, String);

/// One client: what it has, and what waits for it.
#[derive(Debug, Default)]
struct Client {
    /// Set for a program on another computer.
    guest: Option<computers::Guest>,
    /// The number of the last batch.
    sent: u64,
    is_terminal: bool,
    /// The number of the last batch the client has.
    got: u64,
    has_first: bool,
    /// The number of the last first state.
    first: u64,
    shadow: Shadow,
    /// The chats whose transcripts the client reads, by project.
    reads: BTreeMap<PathBuf, Vec<String>>,
    /// The projects its windows show.
    open: BTreeSet<(PathBuf, u64)>,
    /// The projects whose chats the overviews of its windows list.
    lists: BTreeMap<u64, BTreeSet<PathBuf>>,
    /// The project of its last window, once that is closed.
    closed_last: Option<PathBuf>,
    waiting: Waiting,
    /// What went out and is not confirmed; it goes out again with a new first state.
    unconfirmed: VecDeque<(u64, Waiting)>,
    /// Waiting messages the user edits, by chat and window, and whether the queue goes on
    /// afterwards.
    held: HashMap<(ChatPath, u64), (u64, bool)>,
    late: Late,
    /// What its Remote Companion shows, and a number that differs when that changes.
    remote: (Option<u64>, RemoteShadow),
    /// The chats that run in a target the client provides.
    targets: Vec<ChatPath>,
}

/// Answers and events for a client.
#[derive(Debug, Default, Clone)]
struct Waiting {
    replies: Vec<Reply>,
    events: Vec<Change>,
}

impl Waiting {
    const fn is_empty(&self) -> bool {
        self.replies.is_empty() && self.events.is_empty()
    }

    /// Puts `newer` behind this.
    fn append(&mut self, mut newer: Self) {
        self.replies.append(&mut newer.replies);
        self.events.append(&mut newer.events);
        let surplus = self.events.len().saturating_sub(MOST_EVENTS);
        self.events.drain(..surplus);
    }
}

impl Client {
    /// How many answers wait for the client.
    fn open_replies(&self) -> usize {
        let unconfirmed = self.unconfirmed.iter();
        let unconfirmed = unconfirmed.map(|(_, sent)| sent.replies.len());
        self.waiting.replies.len() + unconfirmed.sum::<usize>()
    }

    fn confirm(&mut self, number: u64) {
        self.got = self.got.max(number.min(self.sent));
        while self
            .unconfirmed
            .front()
            .is_some_and(|(sent, _)| *sent <= number)
        {
            self.unconfirmed.pop_front();
        }
    }

    /// The client starts over: everything it did not confirm goes out again.
    fn start_over(&mut self) {
        self.has_first = false;
        self.got = self.sent;
        let mut waiting = Waiting::default();
        for (_, sent) in self.unconfirmed.drain(..) {
            waiting.append(sent);
        }
        waiting.append(std::mem::take(&mut self.waiting));
        self.waiting = waiting;
        self.shadow = Shadow::default();
    }

    /// The next batch, if there is something to say and the client keeps up.
    fn next_batch(&mut self, accounts_changed: bool, cx: &Cx<'_>) -> Option<Batch> {
        self.shadow.accounts_changed |= accounts_changed || !self.has_first;
        let lost = self.guest.as_ref().is_some_and(|guest| !guest.is_there());
        if lost || self.sent.saturating_sub(self.got) >= BATCHES_AHEAD {
            return None;
        }
        let first = !self.has_first;
        let guest = self.guest.is_some();
        let mut changes = self.shadow.catch_up(&self.reads, guest, cx);
        if guest {
            let hears = |event: &Change| self.shadow.is_for_guest(event);
            self.waiting.events.retain(hears);
        }
        if changes.is_empty() && self.waiting.is_empty() && !first {
            return None;
        }
        let waiting = std::mem::take(&mut self.waiting);
        self.sent = self.sent.saturating_add(1);
        if first {
            self.first = self.sent;
        }
        self.has_first = true;
        if !waiting.is_empty() {
            self.unconfirmed.push_back((self.sent, waiting.clone()));
        }
        changes.extend(waiting.events);
        Some(Batch {
            number: self.sent,
            first,
            changes,
            replies: waiting.replies,
        })
    }
}

/// A state changed: the clients hear about it once everything that runs has finished.
pub(crate) fn state_changed<T: 'static>(cx: &mut Cx<'_>) {
    phone::state_changed::<T>(cx);
    let Some(clients) = Reads::<Clients>::try_state(cx) else {
        return;
    };
    let registry = TypeId::of::<T>() == TypeId::of::<AgentRegistry>();
    if clients.list.is_empty() || (clients.scheduled && (registry || clients.accounts_changed)) {
        return;
    }
    Holds::<Clients>::state_mut(cx).accounts_changed |= !registry;
    schedule(cx);
}

fn schedule(cx: &mut Cx<'_>) {
    let clients = Holds::<Clients>::state_mut(cx);
    if !std::mem::replace(&mut clients.scheduled, true) {
        cx.defer(report);
    }
}

/// Sends every client what changed for it.
fn report(cx: &mut Cx<'_>) {
    let clients = Holds::<Clients>::state_mut(cx);
    clients.scheduled = false;
    let accounts_changed = std::mem::take(&mut clients.accounts_changed);
    // Comparing only reads, so nothing asks for the list meanwhile.
    let mut list = std::mem::take(&mut clients.list);
    let batches: Vec<_> = list
        .iter_mut()
        .filter_map(|(id, client)| Some((*id, client.next_batch(accounts_changed, cx)?)))
        .collect();
    Holds::<Clients>::state_mut(cx).list = list;
    for (id, batch) in batches {
        let client = Reads::<Clients>::state(cx).list.get(&id);
        if let Some(guest) = client.and_then(|client| client.guest.as_ref()) {
            guest.tell(ToComputer::Changes(batch));
        } else {
            cx.deliver(id, FromLogic::Changes(batch));
        }
    }
}

/// Connects a client. Its first batch follows.
pub fn connect(cx: &mut Cx<'_>) -> ClientId {
    if !Reads::<Clients>::has_state(cx) {
        Holds::<Clients>::put_state(cx, Clients::default());
    }
    let clients = Holds::<Clients>::state_mut(cx);
    clients.last_id = clients.last_id.saturating_add(1);
    let id = ClientId(clients.last_id);
    clients.list.insert(id, Client::default());
    schedule(cx);
    id
}

/// Whether any local editor shows the chats. A terminal shows only its own
/// ([`Clients::in_terminal`]).
pub(crate) fn is_any_shown(cx: &Cx<'_>) -> bool {
    let editors = cx.editors();
    let shown = |id| !editors.is_some_and(|editors| editors.is_windowless(id));
    let clients = cx.try_global::<Clients>();
    clients.is_some_and(|clients| {
        let mut list = clients.list.iter();
        list.any(|(id, client)| client.guest.is_none() && !client.is_terminal && shown(*id))
    })
}

/// Whether the client is connected. One that asks without taking the answers is not any more.
pub(crate) fn is_connected(id: ClientId, cx: &Cx<'_>) -> bool {
    Reads::<Clients>::try_state(cx).is_some_and(|clients| clients.list.contains_key(&id))
}

/// Whether a client will hear in a moment that something is done.
pub(crate) fn is_answering(cx: &Cx<'_>) -> bool {
    Reads::<Clients>::try_state(cx).is_some_and(|clients| {
        let mut list = clients.list.values();
        clients.saving > 0 || list.any(|client| !client.waiting.replies.is_empty())
    })
}

/// The client is gone: what it opened closes, and nobody waits for its answers.
pub fn disconnect(id: ClientId, cx: &mut Cx<'_>) {
    cx.editor_left(id);
    let Some(client) = client(id, cx) else {
        return;
    };
    let held = std::mem::take(&mut client.held);
    let late = std::mem::take(&mut client.late);
    let open = std::mem::take(&mut client.open);
    let lists = std::mem::take(&mut client.lists);
    let targets = std::mem::take(&mut client.targets);
    let clients = Holds::<Clients>::state_mut(cx);
    clients.list.remove(&id);
    if clients.moving == Some(id) {
        clients.moving = None;
    }
    for ((chat, _), (_, resume)) in held {
        if resume {
            actions::resume_queue(&chat.0, &chat.1, cx);
        }
    }
    late.drop_all(cx);
    for (project, chat_id) in targets {
        if let Ok(id) = commands::find(&project, &chat_id, cx) {
            let gone = Status::new(Phase::Ended, ChatText::TargetDisconnected.text());
            AgentRegistry::target_status(&project, id, gone, cx);
        }
    }
    for (project, viewer) in open {
        AgentRegistry::detach_window(&project, commands::viewer_id(id, viewer), cx);
    }
    for (viewer, projects) in lists {
        for project in projects {
            AgentRegistry::unlist_project(&project, commands::viewer_id(id, viewer), cx);
        }
    }
}

/// The project was unloaded and loaded again: the windows that show or list it still do.
fn attach_windows(project: &Path, cx: &mut Cx<'_>) {
    let mut windows = Vec::new();
    let mut overviews = Vec::new();
    for (id, client) in &Holds::<Clients>::state_mut(cx).list {
        let open = client.open.iter().filter(|(open, _)| open == project);
        windows.extend(open.map(|(_, viewer)| commands::viewer_id(*id, *viewer)));
        let lists = client
            .lists
            .iter()
            .filter(|(_, list)| list.contains(project));
        overviews.extend(lists.map(|(viewer, _)| commands::viewer_id(*id, *viewer)));
    }
    for window in windows {
        AgentRegistry::attach_window(project, window, cx);
    }
    for window in overviews {
        AgentRegistry::list_project(project, window, cx);
    }
}

/// Hears what the client `id` says.
pub fn receive(id: ClientId, message: ToLogic, cx: &mut Cx<'_>) {
    let Some(client) = client(id, cx) else {
        warn!("A program that is not connected talks to the chat logic");
        return;
    };
    match message {
        ToLogic::Got(number) => {
            let was_behind = client.sent.saturating_sub(client.got) >= BATCHES_AHEAD;
            client.confirm(number);
            if was_behind {
                schedule(cx);
            }
        }
        ToLogic::Again(number) => {
            // Said before it had the first state that is on its way, so that one helps already.
            if number >= client.first && client.has_first {
                client.confirm(number);
                client.start_over();
                schedule(cx);
            }
        }
        ToLogic::Request { number, command } => {
            if client.open_replies() >= OPEN_REQUESTS {
                warn!("A program asks but does not take the answers: closing its connection");
                disconnect(id, cx);
                return;
            }
            let asker = Asker { client: id, number };
            commands::run(asker, command, cx);
        }
        ToLogic::Editor(changes) => cx.editor_changed(id, changes),
        ToLogic::Terminal(changes) => {
            client.is_terminal = true;
            cx.terminal_changed(id, changes);
        }
        ToLogic::Answer { number, answer } => cx.editor_answered(id, number, answer),
        ToLogic::Phone { number, says } => Phone::editor_says(id, number, says, cx),
    }
}

fn client<'a>(id: ClientId, cx: &'a mut Cx<'_>) -> Option<&'a mut Client> {
    Reads::<Clients>::try_state(cx)?;
    Holds::<Clients>::state_mut(cx).list.get_mut(&id)
}

/// Who asked, to answer them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Asker {
    client: ClientId,
    number: u64,
}

impl Asker {
    pub(crate) fn answer(self, result: Result<Answer, ChatError>, cx: &mut Cx<'_>) {
        if result.is_err() {
            computers::refused(self.client, self.number, cx);
        }
        let Some(client) = client(self.client, cx) else {
            return;
        };
        client.late.forget(self.number);
        client.waiting.replies.push(Reply {
            request: self.number,
            outcome: Outcome::from(result),
        });
        schedule(cx);
    }

    /// Answers `answer` once the chats of `project` are saved as they are now, so a crash cannot
    /// lose what the client was told is done. The client sees the changes at once.
    ///
    /// When saving fails, the change is still made and the chats say that they are not saved.
    fn answer_saved(self, project: &Path, answer: Answer, cx: &mut Cx<'_>) {
        let saved = AgentRegistry::chats_saved(project, cx);
        if let Some(client) = client(self.client, cx) {
            client.waiting.replies.push(Reply {
                request: self.number,
                outcome: Outcome::Taken,
            });
            schedule(cx);
        }
        Holds::<Clients>::state_mut(cx).saving += 1;
        cx.spawn(async move |cx| {
            if let Err(error) = saved.await {
                debug!(%error, "Answered although the chats are not saved");
            }
            cx.update(|cx| {
                Holds::<Clients>::state_mut(cx).saving -= 1;
                self.answer(Ok(answer), cx);
            });
        })
        .detach();
    }
}

/// Tells every client about something that happened.
fn tell_all(event: &Change, cx: &mut Cx<'_>) {
    if Reads::<Clients>::has_state(cx) {
        for client in Holds::<Clients>::state_mut(cx).list.values_mut() {
            client.waiting.append(Waiting {
                replies: Vec::new(),
                events: vec![event.clone()],
            });
        }
        schedule(cx);
    }
}

/// What the logic tells every client.
impl dyn Host + '_ {
    /// A CLI was installed, updated, or signed in, or that failed.
    pub(crate) fn tell_cli_notice(&mut self, success: bool, message: &str) {
        let message = message.to_owned();
        tell_all(&Change::CliNotice { success, message }, self);
    }

    /// The usage limit of `account` was lifted: what else waits for it (Creso Pilot) goes on.
    pub(crate) fn tell_limit_lifted(&mut self, account: &LimitResetAccount, lift: LimitLift) {
        let account = account.clone();
        tell_all(&Change::LimitLifted { account, lift }, self);
    }

    /// The windows that show `project` open the chat.
    pub(crate) fn tell_select(&mut self, project: &Path, chat_id: &str) {
        let event = Change::Project {
            project: project.to_path_buf(),
            change: ProjectChange::Select(chat_id.to_owned()),
        };
        tell_all(&event, self);
    }

    /// The windows that show the chat scroll to its end.
    pub(crate) fn tell_show_end(&mut self, project: &Path, chat_id: &str) {
        let event = Change::Chat {
            project: project.to_path_buf(),
            chat_id: chat_id.to_owned(),
            change: ChatChange::ShowEnd,
        };
        tell_all(&event, self);
    }
}

/// Whether a client edits the waiting message `id`, which is not sent then. With `resume`, the
/// queue goes on once the edit ends.
pub(crate) fn holds_queued(
    project: &Path,
    chat_id: &str,
    id: u64,
    resume: bool,
    cx: &mut Cx<'_>,
) -> bool {
    if !Reads::<Clients>::has_state(cx) {
        return false;
    }
    let mut held = false;
    let clients = Holds::<Clients>::state_mut(cx).list.values_mut();
    for (((path, chat), _), (message, resumes)) in clients.flat_map(|client| &mut client.held) {
        if path == project && chat == chat_id && *message == id {
            *resumes |= resume;
            held = true;
        }
    }
    held
}

/// The waiting message `id` is gone: nobody edits it any more. Returns whether the queue waited
/// for that.
pub(crate) fn drop_held(project: &Path, chat_id: &str, id: u64, cx: &mut Cx<'_>) -> bool {
    if !Reads::<Clients>::has_state(cx) {
        return false;
    }
    let mut resumes = false;
    for client in Holds::<Clients>::state_mut(cx).list.values_mut() {
        client.held.retain(|((path, chat), _), (message, resume)| {
            let gone = path == project && chat == chat_id && *message == id;
            resumes |= gone && *resume;
            !gone
        });
    }
    resumes
}
