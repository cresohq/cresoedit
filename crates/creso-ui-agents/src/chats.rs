//! The chats as the editor knows them.
//!
//! Views read a copy of the chats ([`copy`]) and never wait for the chat logic. What the user
//! does goes to the logic as a command and shows in the copy at once; what changed comes back in
//! batches. Both sides run on the main thread of one program, so everything a click causes has
//! arrived before the next frame.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use async_channel::Receiver;
use creso_agents::thinking::ThinkingChoice;
use creso_agents::{AgentProfilesConfig, ConfigOption, ProviderId};
use creso_chats::clients::{self, ClientId};
use creso_chats_client::clis::Clis;
use creso_chats_client::clock::Clock;
use creso_chats_client::copy::{Accounts, ChatCopy, ChatKey, ChatsCopy, News, ProjectCopy};
use creso_chats_client::ephemeral::{EphemeralRequest, EphemeralResult};
use creso_chats_client::models::ModelMenu;
use creso_chats_client::project::AgentWork;
use creso_chats_client::protocol::{
    Answer, Batch, ChatAction, Command, CreditsInfo, EditorAnswer, FromLogic, LimitLift,
    LimitResetAccount, StartChat, ToLogic, TurnEnd,
};
use creso_chats_client::remote::{RemoteShadow, Snapshots};
use creso_chats_client::words::ChatError;
use creso_core::canonicalize_project_path;
use creso_kit::{App, Global, Subscription, WindowId};
use creso_remote::{GitOverviewDto, RemoteCommand};
use creso_ui_shared::agent_profiles::SharedAgentProfiles;
use creso_ui_shared::moving_folder;

use crate::about;
use crate::editor::{AgentHost, AppChats as _};

/// What the logic answers.
pub type Answered = Result<Answer, ChatError>;

type Waiting = Box<dyn FnOnce(Answered, &mut App)>;

/// The copy the views read. They are drawn again when it changes.
#[derive(Default)]
struct Copy(ChatsCopy);

impl Global for Copy {}

/// What is known besides the chats, apart from them: views that show no chat are not drawn again
/// for every word an agent writes.
struct AccountsCopy(Arc<Accounts>);

impl Global for AccountsCopy {}

/// The connection to the chat logic. It is apart from the copy, because nothing draws it.
struct Link {
    client: ClientId,
    outgoing: Vec<ToLogic>,
    /// Sending is on its way.
    sending: bool,
    /// Who waits for an answer, by request.
    waiting: HashMap<u64, Waiting>,
    /// Closed when no CLI is being looked for any more.
    clis_waiting: Vec<async_channel::Sender<()>>,
    /// What the phones show, and whether the logic was asked for more.
    remote: RemoteShadow,
    remote_asked: bool,
    remote_again: bool,
    /// The project each window shows, by window.
    open: BTreeMap<u64, PathBuf>,
    /// The chat each window shows, by window.
    shown: BTreeMap<u64, (PathBuf, String)>,
}

impl Global for Link {}

/// Called after the usage limit of an account was lifted, with how it was lifted.
pub type LimitLiftedHook = fn(&LimitResetAccount, LimitLift, &mut App);

/// Hooks told about lifted limits (Creso Pilot registers one).
#[derive(Default)]
struct LimitLiftedHooks(Vec<LimitLiftedHook>);

impl Global for LimitLiftedHooks {}

/// Registers `hook`, called after the usage limit of any account was lifted.
pub fn on_limit_lifted(hook: LimitLiftedHook, cx: &mut App) {
    let hooks = &mut cx.default_global::<LimitLiftedHooks>().0;
    if !hooks.contains(&hook) {
        hooks.push(hook);
    }
}

/// Connects the editor to the chat logic. The copy is filled right after.
pub fn connect(cx: &mut App) {
    if cx.has_global::<Link>() {
        return;
    }
    let client = clients::connect(&mut cx.chats());
    cx.set_global(Copy::default());
    cx.set_global(AccountsCopy(Arc::default()));
    cx.set_global(Link {
        client,
        outgoing: Vec::new(),
        sending: false,
        waiting: HashMap::new(),
        clis_waiting: Vec::new(),
        remote: RemoteShadow::default(),
        remote_asked: false,
        remote_again: false,
        open: BTreeMap::new(),
        shown: BTreeMap::new(),
    });
    about::forget(cx);
    cx.observe_global::<SharedAgentProfiles>(about_changed)
        .detach();
    moving_folder::observe(cx, about_changed).detach();
    about_changed(cx);
}

/// Something the logic knows about this editor may have changed: a setting, an account, an
/// environment, an MCP server, or a connection.
pub fn about_changed(cx: &mut App) {
    if cx.has_global::<Link>() {
        send_later(cx);
    }
}

/// Answers a question of the logic.
pub(crate) fn reply(number: u64, answer: EditorAnswer, cx: &mut App) {
    send_soon(vec![ToLogic::Answer { number, answer }], cx);
}

/// Everything the editor knows about the chats. Without the chat logic: nothing.
#[must_use]
pub fn copy(cx: &App) -> Option<&ChatsCopy> {
    cx.try_global::<Copy>().map(|copy| &copy.0)
}

/// The project at `path`, which is normalized.
#[must_use]
pub fn project<'a>(path: &Path, cx: &'a App) -> Option<&'a ProjectCopy> {
    copy(cx)?.project(path)
}

/// The open chat `chat_id` of the project at `path`, which is normalized.
#[must_use]
pub fn chat_by_id<'a>(path: &Path, chat_id: &str, cx: &'a App) -> Option<&'a ChatCopy> {
    project(path, cx)?.chat_by_id(chat_id)
}

/// The work of all chats at `now`.
#[must_use]
pub fn work(now: SystemTime, cx: &App) -> AgentWork {
    let projects = copy(cx).into_iter().flat_map(ChatsCopy::projects);
    let work = projects.map(|(_, project)| project.work(now));
    work.max().unwrap_or(AgentWork::None)
}

/// Calls `then` whenever anything about the chats changed.
pub fn observe(cx: &mut App, then: impl FnMut(&mut App) + 'static) -> Subscription {
    cx.observe_global::<Copy>(then)
}

/// What is known about CLIs, models, credits, and the API key.
#[must_use]
pub fn accounts(cx: &App) -> Option<&Accounts> {
    cx.try_global::<AccountsCopy>().map(|accounts| &*accounts.0)
}

/// The agent CLIs of the computer.
#[must_use]
pub fn clis(cx: &App) -> Option<&Clis> {
    accounts(cx).map(Accounts::clis)
}

/// Whether the CLI of `provider` is known to be installed.
#[must_use]
pub fn is_installed(provider: ProviderId, cx: &App) -> bool {
    clis(cx).is_some_and(|clis| clis.is_installed(provider))
}

/// The binary of `provider`'s CLI.
#[must_use]
pub fn binary(provider: ProviderId, profiles: &AgentProfilesConfig, cx: &App) -> Option<PathBuf> {
    clis(cx)?.binary(provider, profiles)
}

/// Looks for the CLIs of the enabled providers, or of `all`, unless they are known.
pub fn detect_clis(all: bool, cx: &mut App) {
    tell(Command::DetectClis { all }, cx);
}

/// Looks for the CLIs of the enabled providers and returns a receiver that closes once that is
/// done, or `None` when all of them are known.
pub fn wait_for_clis(cx: &mut App) -> Option<Receiver<()>> {
    detect_clis(false, cx);
    let profiles = &cx.try_global::<SharedAgentProfiles>()?.config;
    if clis(cx)?.enabled_known(profiles) {
        return None;
    }
    let (done, waiting) = async_channel::bounded(1);
    // Detection runs when this is answered, or had nothing to do.
    ask(Command::DetectClis { all: false }, cx, |_, cx| {
        cx.global_mut::<Link>().clis_waiting.push(done);
        release_clis_waiting(cx);
    });
    Some(waiting)
}

fn release_clis_waiting(cx: &mut App) {
    if clis(cx).is_none_or(|clis| !clis.probing) {
        cx.global_mut::<Link>().clis_waiting.clear();
    }
}

/// Whether an API key is stored, or `None` while that was not read.
#[must_use]
pub fn key_stored(cx: &App) -> Option<bool> {
    accounts(cx)?.key_stored()
}

/// What is known about the reset credits of an account.
#[must_use]
pub fn credits<'a>(profile_id: &str, cx: &'a App) -> Option<&'a CreditsInfo> {
    accounts(cx)?.credits(profile_id)
}

/// Reads the models of `provider` unless they are known.
pub fn load_models(provider: ProviderId, cx: &mut App) {
    when_models_settled(provider, cx, |_| {});
}

/// Reads the models of `provider` if needed and calls `then` once they are here or cannot be
/// read, but never inside this call.
pub fn when_models_settled(
    provider: ProviderId,
    cx: &mut App,
    then: impl FnOnce(&mut App) + 'static,
) {
    ask(Command::LoadModels { provider }, cx, |_, cx| then(cx));
}

/// `true` while the models of `provider` are being read.
#[must_use]
pub fn models_loading(provider: ProviderId, cx: &App) -> bool {
    accounts(cx).is_some_and(|accounts| accounts.models_loading(provider))
}

/// The models of `provider` that are known.
#[must_use]
pub fn model_menu(provider: ProviderId, cx: &App) -> ModelMenu {
    let profiles = cx.try_global::<SharedAgentProfiles>();
    let profiles = profiles.map(|shared| &shared.config);
    copy(cx).map_or_else(
        || ChatsCopy::default().model_menu(provider, profiles),
        |copy| copy.model_menu(provider, profiles),
    )
}

/// Thought options `provider` reported for `model` (`None` = default model).
#[must_use]
pub fn thought_options(provider: ProviderId, model: Option<&str>, cx: &App) -> Vec<ConfigOption> {
    copy(cx).map_or_default(|copy| copy.thought_options(provider, model))
}

/// Thinking levels for a menu of `provider` with `model`.
#[must_use]
pub fn thinking_menu(provider: ProviderId, model: Option<&str>, cx: &App) -> Vec<ThinkingChoice> {
    copy(cx).map_or_default(|copy| copy.thinking_menu(provider, model))
}

/// The config new chats of `provider` start with in the project at `path` (model aside).
#[must_use]
pub fn preferred_config(path: &Path, provider: ProviderId, cx: &App) -> BTreeMap<String, String> {
    let profiles = cx.try_global::<SharedAgentProfiles>();
    profiles.map_or_default(|shared| {
        let path = canonicalize_project_path(path);
        shared
            .config
            .preferred_config_for_workspace(&path, provider)
    })
}

/// Asks the logic for something and calls `then` with the answer.
pub fn ask(command: Command, cx: &mut App, then: impl FnOnce(Answered, &mut App) + 'static) {
    let asked = quietly(cx, |copy| copy.request(command));
    wait(asked, cx, then);
}

/// Asks the logic for something. The answer comes through the receiver.
pub fn answer(command: Command, cx: &mut App) -> Receiver<Answered> {
    let (answer, receiver) = async_channel::bounded(1);
    ask(command, cx, move |answered, _| {
        // Nobody waits any more when the window closed meanwhile.
        let _ = answer.try_send(answered);
    });
    receiver
}

/// Does something with a chat. The answer comes through the receiver.
pub fn answer_to(chat: ChatKey, action: ChatAction, cx: &mut App) -> Receiver<Answered> {
    let (answer, receiver) = async_channel::bounded(1);
    act_then(chat, action, cx, move |answered, _| {
        // Nobody waits any more when the window closed meanwhile.
        let _ = answer.try_send(answered);
    });
    receiver
}

/// Asks an agent once, without a chat, for the window `window`. `then` gets the number returned
/// here and the result, or why the agent could not start. The number is 0 when nothing was asked.
pub fn ask_once(
    project: PathBuf,
    window: WindowId,
    request: EphemeralRequest,
    cx: &mut App,
    then: impl FnOnce(u64, Result<EphemeralResult, ChatError>, &mut App) + 'static,
) -> u64 {
    let command = Command::AskOnce {
        project,
        viewer: window.as_u64(),
        request,
    };
    let asked = quietly(cx, |copy| copy.request(command));
    let number = asked.as_ref().copied().unwrap_or_default();
    wait(asked, cx, move |answer, cx| {
        let result = match answer {
            Ok(Answer::Once(result)) => Ok(result),
            Ok(_) => Ok(Ok(None)),
            Err(error) => Err(error),
        };
        then(number, result, cx);
    });
    number
}

/// Gives up the one-time request `number`: its result is not reported.
pub fn drop_once(number: u64, cx: &mut App) {
    if cx.has_global::<Link>() {
        cx.global_mut::<Link>().waiting.remove(&number);
        tell(Command::DropOnce { request: number }, cx);
    }
}

/// Lets the logic do what a paired phone asks for.
pub fn remote(mut command: RemoteCommand, cx: &mut App) {
    let answer = command.answer_here();
    let command = Command::Remote {
        command: Box::new(command),
    };
    ask(command, cx, move |answered, _| {
        let answered = answered.inspect_err(|error| {
            tracing::warn!(%error, "The chat logic refused what a phone asks for");
        });
        if let Some(answer) = answer {
            answer(match answered {
                Ok(Answer::Remote(value)) => value,
                _ => None,
            });
        }
    });
}

/// Calls `then` with what the phones show, if that changed since the last call. `git` is the
/// state of the projects windows show.
pub fn remote_state(
    git: BTreeMap<PathBuf, GitOverviewDto>,
    has_phones: bool,
    cx: &mut App,
    then: impl FnOnce(Snapshots, &mut App) + 'static,
) {
    // The logic answers with a difference, so nothing is lost by waiting for the last answer.
    if !cx.has_global::<Link>() || cx.global::<Link>().remote_asked {
        return;
    }
    let link = cx.global_mut::<Link>();
    link.remote_asked = true;
    let again = std::mem::take(&mut link.remote_again);
    if again {
        link.remote = RemoteShadow::default();
    }
    let command = Command::RemoteState {
        git,
        has_phones,
        again,
    };
    ask(command, cx, |answer, cx| {
        let link = cx.global_mut::<Link>();
        link.remote_asked = false;
        if let Ok(Answer::RemoteState(Some(changes))) = answer {
            let snapshots = link.remote.apply(*changes);
            then(snapshots, cx);
        }
    });
}

/// The next [`remote_state`] brings everything: what the last ones brought is gone.
pub fn forget_remote_state(cx: &mut App) {
    if cx.has_global::<Link>() {
        cx.global_mut::<Link>().remote_again = true;
    }
}

/// Asks the logic for something. A refusal is only logged.
pub fn tell(command: Command, cx: &mut App) {
    ask(command, cx, |answer, _| {
        if let Err(error) = answer {
            tracing::warn!(%error, "The chat logic refused a command");
        }
    });
}

/// Does something with a chat and calls `then` with the answer.
pub fn act_then(
    chat: ChatKey,
    action: ChatAction,
    cx: &mut App,
    then: impl FnOnce(Answered, &mut App) + 'static,
) {
    let asked = if copy(cx).is_some_and(|copy| copy.shows_at_once(chat, &action)) {
        change(cx, |copy, now| copy.act(chat, action, now))
    } else {
        quietly(cx, |copy| copy.act_later(chat, action))
    };
    wait(asked, cx, then);
}

/// Does something with a chat. If it is refused, the windows of the project say why.
pub fn act(chat: ChatKey, action: ChatAction, cx: &mut App) {
    let project = copy(cx).and_then(|copy| Some(copy.chat(chat)?.0.to_path_buf()));
    act_then(chat, action, cx, move |answer, cx| {
        if let (Err(error), Some(project)) = (answer, project) {
            refused(&project, &error, cx);
        }
    });
}

/// Starts a chat with `title` and calls `then` with the answer: its id, or why it did not start.
/// The key names the chat already before that.
pub fn start(
    project: PathBuf,
    chat: StartChat,
    title: String,
    cx: &mut App,
    then: impl FnOnce(Answered, &mut App) + 'static,
) -> Option<ChatKey> {
    let target = chat.target.as_ref().map(|target| target.chat_id.clone());
    let started = change(cx, |copy, _| copy.start(project, chat, title));
    let key = started.as_ref().ok().map(|(key, _)| *key);
    wait(started.map(|(_, number)| number), cx, |answer, cx| {
        match (target, &answer) {
            (Some(chat), Ok(_)) => crate::targets::started(&chat, cx),
            (Some(chat), Err(_)) => crate::targets::give_up(&chat, cx),
            (None, _) => {}
        }
        then(answer, cx);
    });
    key
}

/// Calls `then` once when the turn of a chat ends. With `own_limits` the caller handles usage
/// limits; otherwise the chat waits for the limit and goes on first.
pub fn watch_turn(
    project: &Path,
    chat_id: String,
    own_limits: bool,
    cx: &mut App,
    then: impl FnOnce(TurnEnd, &mut App) + 'static,
) {
    let chat = chat_id.clone();
    let command = Command::WatchTurn {
        project: project.to_path_buf(),
        chat_id,
        own_limits,
    };
    ask(command, cx, move |answer, cx| match answer {
        Ok(Answer::TurnEnded(end)) => then(end, cx),
        // Nobody watches the turn any more, or the chat was closed.
        Ok(_) | Err(ChatError::ChatClosed) => {}
        Err(error) => {
            tracing::warn!(%chat, error = %error.text(), "Cannot watch the turn of a chat");
            let end = TurnEnd {
                ok: false,
                cancelled: false,
                error: Some(error),
                final_text: String::new(),
                limited_until: None,
            };
            then(end, cx);
        }
    });
}

/// Shows in the windows of `project` why something was refused.
pub fn refused(project: &Path, error: &ChatError, cx: &mut App) {
    if let Some(host) = AgentHost::get(cx) {
        (host.refused)(project, error, cx);
    }
}

/// `window` shows the project at `project` from now on: its chats are loaded and stay loaded.
pub fn open_project(project: PathBuf, window: WindowId, cx: &mut App) {
    let viewer = window.as_u64();
    if cx.has_global::<Link>() {
        let open = &mut cx.global_mut::<Link>().open;
        open.insert(viewer, project.clone());
    }
    tell(Command::OpenProject { project, viewer }, cx);
}

/// `window` does not show the project at `project` any more.
pub fn close_project(project: PathBuf, window: WindowId, cx: &mut App) {
    let viewer = window.as_u64();
    if cx.has_global::<Link>() {
        cx.global_mut::<Link>().open.remove(&viewer);
    }
    tell(Command::CloseProject { project, viewer }, cx);
}

/// The windows that show the project at `project`, by id.
#[must_use]
pub fn windows_showing(project: &Path, cx: &App) -> HashSet<u64> {
    cx.try_global::<Link>().map_or_default(|link| {
        let windows = link.open.iter().filter(|(_, open)| *open == project);
        windows.map(|(window, _)| *window).collect()
    })
}

/// The paths of the projects windows show.
#[must_use]
pub fn shown_paths(cx: &App) -> BTreeSet<&Path> {
    cx.try_global::<Link>()
        .map_or_default(|link| link.open.values().map(PathBuf::as_path).collect())
}

/// The projects windows show, each once.
pub fn shown_projects(cx: &App) -> impl Iterator<Item = &ProjectCopy> {
    let paths = shown_paths(cx).into_iter();
    paths.filter_map(|path| project(path, cx))
}

/// Tells the logic which chat a window shows (`None`: none), so its transcript is here.
pub fn show(window: WindowId, chat: Option<(&Path, &str)>, cx: &mut App) {
    let Some(link) = cx.try_global::<Link>() else {
        return;
    };
    let before = link.shown.get(&window.as_u64());
    if before.map(|(project, chat)| (project.as_path(), chat.as_str())) == chat {
        return;
    }
    let link = cx.global_mut::<Link>();
    let before = match chat {
        Some((project, chat)) => {
            let shown = (project.to_path_buf(), chat.to_owned());
            link.shown.insert(window.as_u64(), shown)
        }
        None => link.shown.remove(&window.as_u64()),
    };
    let mut projects: Vec<PathBuf> = before.into_iter().map(|(project, _)| project).collect();
    projects.extend(chat.map(|(project, _)| project.to_path_buf()));
    projects.sort_unstable();
    projects.dedup();
    for project in projects {
        let mut chats: Vec<String> = cx
            .global::<Link>()
            .shown
            .values()
            .filter(|(shown, _)| *shown == project)
            .map(|(_, chat)| chat.clone())
            .collect();
        chats.sort_unstable();
        chats.dedup();
        tell(Command::ReadChats { project, chats }, cx);
    }
}

/// Takes over what the logic reports. The editor above hears what it touched.
pub(crate) fn deliver(client: ClientId, message: FromLogic, cx: &mut App) {
    if cx
        .try_global::<Link>()
        .is_none_or(|link| link.client != client)
    {
        return;
    }
    match message {
        FromLogic::Changes(batch) => apply(batch, cx),
        FromLogic::Editor(message) => about::for_editor(message, cx),
    }
}

fn apply(batch: Batch, cx: &mut App) {
    let Some(copy) = copy(cx) else {
        return;
    };
    let mut applied = match copy.apply_answers(batch) {
        Ok(applied) => {
            let outgoing = copy.take_outgoing();
            send_soon(outgoing, cx);
            applied
        }
        Err(batch) => change(cx, |copy, _| copy.apply(batch)),
    };
    crate::targets::close_unused(cx);
    let replies = std::mem::take(&mut applied.replies);
    if applied.accounts {
        let accounts = AccountsCopy(Arc::clone(cx.global::<Copy>().0.accounts()));
        cx.set_global(accounts);
        if !cx.global::<Link>().clis_waiting.is_empty() {
            release_clis_waiting(cx);
        }
    }
    if let Some(host) = AgentHost::get(cx) {
        (host.chats_applied)(&applied, cx);
    }
    for news in &applied.news {
        if let News::LimitLifted { account, lift } = news {
            let hooks = cx.try_global::<LimitLiftedHooks>();
            for hook in hooks.map_or_else(Vec::new, |hooks| hooks.0.clone()) {
                hook(account, *lift, cx);
            }
        }
    }
    for (number, answer) in replies {
        if let Some(waiting) = cx.global_mut::<Link>().waiting.remove(&number) {
            waiting(answer, cx);
        }
    }
}

/// Calls `then` with the answer to the request `asked`, or now if it was not even sent.
fn wait(
    asked: Result<u64, ChatError>,
    cx: &mut App,
    then: impl FnOnce(Answered, &mut App) + 'static,
) {
    match asked {
        Ok(number) if cx.has_global::<Link>() => {
            let waiting = &mut cx.global_mut::<Link>().waiting;
            waiting.insert(number, Box::new(then));
        }
        Ok(_) => cx.defer(|cx| then(Err(ChatError::RegistryUnavailable), cx)),
        Err(error) => cx.defer(|cx| then(Err(error), cx)),
    }
}

/// Asks for something that shows nothing yet: no view is drawn again.
fn quietly(
    cx: &mut App,
    ask: impl FnOnce(&ChatsCopy) -> Result<u64, ChatError>,
) -> Result<u64, ChatError> {
    let copy = copy(cx).ok_or(ChatError::RegistryUnavailable)?;
    let asked = ask(copy);
    let outgoing = copy.take_outgoing();
    send_soon(outgoing, cx);
    asked
}

/// Changes the copy: the views that read it are drawn again.
fn change<R>(cx: &mut App, change: impl FnOnce(&mut ChatsCopy, Clock) -> R) -> R {
    let background = cx.background_executor();
    let now = Clock {
        now: background.now(),
        time: background.utc_now(),
    };
    let copy = &mut cx.default_global::<Copy>().0;
    let result = change(copy, now);
    let outgoing = copy.take_outgoing();
    send_soon(outgoing, cx);
    result
}

/// Sends `messages` to the logic once everything that runs has finished: a click may ask from
/// inside an update of a view that the answer changes.
fn send_soon(messages: Vec<ToLogic>, cx: &mut App) {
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

fn send(cx: &mut App) {
    // First, because a command counts on it. A confirmation alone needs no look.
    let link = cx.global_mut::<Link>();
    link.sending = false;
    let outgoing = std::mem::take(&mut link.outgoing);
    let client = link.client;
    let confirms = |message: &ToLogic| matches!(message, ToLogic::Got(_));
    let about = if outgoing.is_empty() || !outgoing.iter().all(confirms) {
        about::changes(cx)
    } else {
        None
    };
    for message in about.into_iter().chain(outgoing) {
        clients::receive(client, message, &mut cx.chats());
    }
}
