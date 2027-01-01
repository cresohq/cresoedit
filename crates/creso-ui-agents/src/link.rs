//! The connection of this editor to the chat logic, which runs in the chat manager.
//!
//! What the user does goes there in order, once everything that runs has finished. When the
//! manager is gone, a new one is started at once and hears again what this editor shows; what had
//! no answer yet gets an error, and nothing is done twice. Only the tests run the logic inside the
//! editor (`here.rs`).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use creso_agents::ProviderId;
#[cfg(any(test, feature = "test-support"))]
use creso_chats::clients::{self, ClientId};
use creso_chats_client::connection::{self, Connection, LineEnd, LineEvent};
use creso_chats_client::protocol::{Command, Env, FromLogic, HoldsUp, ToLogic};
use creso_chats_client::remote::RemoteShadow;
use creso_chats_client::words::ChatError;
use creso_kit::{App, Global};
use creso_manager::{Connector, Greeting, Launch, Place, WorkReport};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use creso_ui_shared::moving_folder;

use crate::about;
use crate::chats::{self, AccountsCopy, Copy, Waiting};
use crate::editor::AgentHost;
#[cfg(any(test, feature = "test-support"))]
use crate::here::AppChats as _;
use crate::shown::Shown;

/// A manager that ends this often within [`CRASH_SPAN`] is not started again by itself.
const MOST_CRASHES: usize = 3;
const CRASH_SPAN: Duration = Duration::from_secs(60);

/// How things are with the chat manager.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ManagerState {
    /// It is being looked for or started. What the user does waits.
    #[default]
    Starting,
    /// An older version runs and ends when this is done. What the user does waits.
    Waiting(WorkReport),
    Running,
    /// It runs, and a newer version takes over once these chats are done.
    Updating(Vec<HoldsUp>),
    /// There is none, and only the user can change that.
    Failed(LineEnd),
    /// It crashed again and again.
    Crashes,
}

impl Global for ManagerState {}

impl ManagerState {
    pub(crate) const fn is_down(&self) -> bool {
        matches!(self, Self::Failed(_) | Self::Crashes)
    }

    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self, Self::Running | Self::Updating(_))
    }
}

/// Where the logic runs.
enum Line {
    /// Nowhere at the moment.
    None,
    /// Nowhere any more: the editor ends.
    Closing,
    /// In the chat manager, with what happens on the connection.
    Manager(Connection, Receiver<LineEvent>),
    /// In this program.
    #[cfg(any(test, feature = "test-support"))]
    Here(ClientId),
}

/// Accounts by provider; `None` is the one of the CLI itself.
pub(crate) type PilotAccounts = Vec<(ProviderId, Option<String>)>;

/// The connection to the chat logic. It is apart from the copy, because nothing draws it.
pub(crate) struct Link {
    line: Line,
    outgoing: Vec<ToLogic>,
    /// Sending is on its way.
    sending: bool,
    /// When the connection was lost lately.
    lost: VecDeque<Instant>,
    /// Who waits for an answer, by request.
    pub(crate) waiting: HashMap<u64, Waiting>,
    /// Closed when no CLI is being looked for any more.
    pub(crate) clis_waiting: Vec<async_channel::Sender<()>>,
    /// What the phones show, and whether the logic was asked for more.
    pub(crate) remote: RemoteShadow,
    pub(crate) remote_asked: bool,
    pub(crate) remote_again: bool,
    /// The accounts Creso Pilot waits for, by project.
    pub(crate) pilot_waits: BTreeMap<PathBuf, PilotAccounts>,
    /// The project each window shows, by window.
    pub(crate) open: BTreeMap<u64, PathBuf>,
    /// The projects of this computer whose chats the overview of each window lists.
    pub(crate) lists: BTreeMap<u64, Vec<PathBuf>>,
    /// The chat each window shows, by window.
    pub(crate) shown: BTreeMap<u64, Shown>,
}

impl Global for Link {}

/// Prepares everything but the line. Returns `false` when that was done before.
fn prepare(cx: &mut App) -> bool {
    if cx.has_global::<Link>() {
        return false;
    }
    cx.set_global(Copy::default());
    cx.set_global(AccountsCopy::default());
    cx.set_global(ManagerState::Starting);
    cx.set_global(Link {
        line: Line::None,
        outgoing: Vec::new(),
        sending: false,
        lost: VecDeque::new(),
        waiting: HashMap::new(),
        clis_waiting: Vec::new(),
        remote: RemoteShadow::default(),
        remote_asked: false,
        remote_again: true,
        pilot_waits: BTreeMap::new(),
        open: BTreeMap::new(),
        lists: BTreeMap::new(),
        shown: BTreeMap::new(),
    });
    about::forget(cx);
    cx.observe_global::<SharedAgentProfiles>(about_changed)
        .detach();
    moving_folder::observe(cx, about_changed).detach();
    true
}

/// Connects the editor to the chat manager, which is started when there is none. Returns at once;
/// what the user does meanwhile waits.
pub fn connect(cx: &mut App) {
    if prepare(cx) {
        start(cx);
    }
}

/// Runs the chat logic inside this program and connects to it.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn connect_here(cx: &mut App) {
    if prepare(cx) {
        let client = clients::connect(&mut cx.chats());
        cx.global_mut::<Link>().line = Line::Here(client);
        cx.set_global(ManagerState::Running);
        about_changed(cx);
    }
}

/// How things are with the chat manager. A view that reads this is drawn again when it changes.
#[must_use]
pub fn state(cx: &App) -> Option<&ManagerState> {
    cx.try_global::<ManagerState>()
}

/// Tries again to reach the chat manager, after that failed.
pub fn try_again(cx: &mut App) {
    if state(cx).is_some_and(ManagerState::is_down) {
        cx.global_mut::<Link>().lost.clear();
        start_again(cx);
    }
}

/// Does not wait any longer until a newer version may take over: the agents it waits for stop.
pub fn change_now(cx: &mut App) {
    match state(cx) {
        Some(ManagerState::Updating(_)) => chats::tell(Command::StopWork, cx),
        Some(ManagerState::Waiting(_)) => {
            if let Line::Manager(connection, _) = &cx.global::<Link>().line {
                connection.change_now();
            }
        }
        _ => {}
    }
}

/// A newer version waits for these chats, or none does any more.
pub(crate) fn new_version(waits: Option<Vec<HoldsUp>>, cx: &mut App) {
    if state(cx).is_some_and(ManagerState::is_running) {
        let running = waits.filter(|chats| !chats.is_empty());
        set_state(
            running.map_or(ManagerState::Running, ManagerState::Updating),
            cx,
        );
    }
}

fn set_state(state: ManagerState, cx: &mut App) {
    if cx.global::<ManagerState>() != &state {
        cx.set_global(state);
    }
}

fn start(cx: &mut App) {
    set_state(ManagerState::Starting, cx);
    cx.spawn(async move |cx| {
        let background = cx.background_executor();
        let found = background.spawn(async {
            let launch = Launch::own()?;
            let connector = Connector::new(Place::of_user(), Greeting::own(&[]), launch);
            Ok::<_, std::io::Error>((Env::own(), connection::connect(connector)?))
        });
        let (environment, (line, events)) = match found.await {
            Ok(found) => found,
            Err(err) => {
                tracing::error!(%err, "Could not look for the chat manager");
                let end = LineEnd::Failed(err.to_string());
                cx.update(|cx| ended(end, cx));
                return;
            }
        };
        let hears = events.clone();
        cx.update(|cx| {
            about::share_environment(environment, cx);
            cx.global_mut::<Link>().line = Line::Manager(line, hears);
            send_later(cx);
        });
        while let Ok(event) = events.recv().await {
            cx.update(|cx| hear(event, cx));
        }
    })
    .detach();
}

/// A new manager knows nothing about this editor: says again what its windows show.
fn start_again(cx: &mut App) {
    about::forget(cx);
    let link = cx.global_mut::<Link>();
    link.remote_again = true;
    let waits = link.pilot_waits.clone();
    let mut open = link.open.clone();
    open.retain(|_, project| !creso_chats_client::away::is_away(project));
    let lists = link.lists.clone();
    let shown = link.shown.values().filter_map(Shown::project);
    let shown: BTreeSet<PathBuf> = shown
        .filter(|project| !creso_chats_client::away::is_away(project))
        .collect();
    for (viewer, project) in open {
        chats::tell(Command::OpenProject { project, viewer }, cx);
    }
    for (viewer, projects) in lists {
        chats::tell(Command::ListProjects { projects, viewer }, cx);
    }
    for project in shown {
        chats::read_shown(project, cx);
    }
    for (project, accounts) in waits {
        chats::tell(Command::PilotWaits { project, accounts }, cx);
    }
    chats::detect_clis(false, cx);
    start(cx);
}

fn hear(event: LineEvent, cx: &mut App) {
    match event {
        LineEvent::Connected => set_state(ManagerState::Running, cx),
        LineEvent::Waiting(report) => set_state(ManagerState::Waiting(report), cx),
        LineEvent::Said(message) => take(message, cx),
        LineEvent::Refused(number) => chats::refuse(number, cx),
        LineEvent::Ended(end) => ended(end, cx),
    }
}

fn take(message: FromLogic, cx: &mut App) {
    match message {
        FromLogic::Changes(batch) => chats::apply(batch, cx),
        FromLogic::Editor(message) => about::for_editor(message, cx),
    }
}

/// Takes over what the logic in this program says to `client`.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn deliver(client: ClientId, message: FromLogic, cx: &mut App) {
    let link = cx.try_global::<Link>();
    if link.is_some_and(|link| matches!(link.line, Line::Here(id) if id == client)) {
        take(message, cx);
    }
}

/// There is no connection any more.
fn ended(end: LineEnd, cx: &mut App) {
    let link = cx.global_mut::<Link>();
    if matches!(link.line, Line::Closing) {
        return;
    }
    link.line = Line::None;
    link.outgoing.clear();
    crate::phone::lost(cx);
    if let Some(host) = AgentHost::get(cx) {
        (host.close_setup)(cx);
    }
    let was_running = cx.global::<ManagerState>().is_running();
    if was_running {
        // The agents are gone: their places close.
        drop(crate::targets::close_all(cx));
    }
    match end {
        LineEnd::Lost => {}
        LineEnd::HandedOver => {
            tracing::info!("A newer version of the chat manager takes over");
            connect_again(cx);
            return;
        }
        end => {
            set_state(ManagerState::Failed(end), cx);
            chats::lose(&ChatError::ManagerUnavailable, cx);
            return;
        }
    }
    let now = Instant::now();
    let lost = &mut cx.global_mut::<Link>().lost;
    lost.retain(|at| now.duration_since(*at) < CRASH_SPAN);
    lost.push_back(now);
    if lost.len() >= MOST_CRASHES {
        tracing::error!("The chat manager ended several times in a row");
        set_state(ManagerState::Crashes, cx);
        chats::lose(&ChatError::ManagerLost, cx);
        return;
    }
    tracing::warn!("The connection to the chat manager is lost: starting it again");
    connect_again(cx);
}

fn connect_again(cx: &mut App) {
    // Whoever hears this may ask again right away, which the new manager gets.
    set_state(ManagerState::Starting, cx);
    chats::lose(&ChatError::ManagerLost, cx);
    start_again(cx);
}

/// Ends the connection after everything was sent. The receiver closes then.
pub(crate) fn disconnect(cx: &mut App) -> Option<Receiver<()>> {
    if !cx.has_global::<Link>() {
        return None;
    }
    send(cx);
    let line = std::mem::replace(&mut cx.global_mut::<Link>().line, Line::Closing);
    let Line::Manager(connection, events) = line else {
        return None;
    };
    drop(connection);
    let (done, closes) = async_channel::bounded(1);
    let wait = async move {
        while events.recv().await.is_ok() {}
        drop(done);
    };
    cx.background_executor().spawn(wait).detach();
    Some(closes)
}

/// Something the logic knows about this editor may have changed: a setting, an account, an
/// environment, an MCP server, or a connection.
pub fn about_changed(cx: &mut App) {
    if cx.has_global::<Link>() {
        send_later(cx);
    }
}

/// Installing a CLI may have added a folder to `PATH`.
pub(crate) fn environment_changed(cx: &App) {
    if !matches!(cx.global::<Link>().line, Line::Manager(..)) {
        return;
    }
    let environment = cx.background_executor().spawn(async { Env::own() });
    cx.spawn(async move |cx| {
        let environment = environment.await;
        cx.update(|cx| {
            about::share_environment(environment, cx);
            about_changed(cx);
        });
    })
    .detach();
}

/// Sends `messages` to the logic once everything that runs has finished: a click may ask from
/// inside an update of a view that the answer changes.
pub(crate) fn send_soon(messages: Vec<ToLogic>, cx: &mut App) {
    if messages.is_empty() || !cx.has_global::<Link>() {
        return;
    }
    cx.global_mut::<Link>().outgoing.extend(messages);
    send_later(cx);
}

fn send_later(cx: &mut App) {
    if !std::mem::replace(&mut cx.global_mut::<Link>().sending, true) {
        cx.defer(send);
    }
}

/// Whether `message` says nothing that depends on this editor: confirmations, and what is said to
/// a phone or asked for several times a second during a call.
const fn is_routine(message: &ToLogic) -> bool {
    matches!(
        message,
        ToLogic::Got(_)
            | ToLogic::Phone { .. }
            | ToLogic::Request {
                command: Command::RemoteState { .. },
                ..
            }
    )
}

fn send(cx: &mut App) {
    cx.global_mut::<Link>().sending = false;
    if matches!(cx.global::<Link>().line, Line::None) {
        // Without a manager nothing waits for one; while it starts, everything does.
        if cx.global::<ManagerState>().is_down() && !cx.global::<Link>().outgoing.is_empty() {
            // Later, so that whoever asks again at once does not keep the window busy.
            cx.spawn(async |cx| {
                cx.update(|cx| {
                    if state(cx).is_some_and(ManagerState::is_down) {
                        cx.global_mut::<Link>().outgoing.clear();
                        chats::lose(&ChatError::ManagerUnavailable, cx);
                    }
                });
            })
            .detach();
        }
        return;
    }
    let outgoing = std::mem::take(&mut cx.global_mut::<Link>().outgoing);
    // First, because a command counts on it. What is sent all the time needs no look.
    let about = if outgoing.is_empty() || !outgoing.iter().all(is_routine) {
        about::changes(cx)
    } else {
        None
    };
    for message in about.into_iter().chain(outgoing) {
        match &cx.global::<Link>().line {
            Line::None | Line::Closing => {}
            Line::Manager(connection, _) => connection.say(message),
            #[cfg(any(test, feature = "test-support"))]
            Line::Here(client) => clients::receive(*client, message, &mut cx.chats()),
        }
    }
}
