//! Runs the scenarios through commands and changes: the registry the scenarios call is a client.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use creso_agents::delegation::DelegationCall;
use creso_agents::hub::AgentHub;
use creso_agents::{
    AgentError, AgentProfilesConfig, ContextAttachment, LocalSessionId, ProviderId, RewindPlan,
};
use creso_chats_client::protocol::{
    Answer, ChatAction, Command, SendMode, StartChat, TurnEnd, UnattendedChat,
};

use super::client::{TestClient, TestResult};
use crate::agent_panel::AgentSessionState;
use crate::agent_registry::account_switch::AccountSwitchOutcome;
use crate::agent_registry::commands::CreatedChat;
use crate::agent_registry::{AgentRegistry as Registry, ChatStart};
use crate::context::{Cx, ReadCx};
use crate::testing::TestHost;
use crate::words::ChatError;

type Later = Box<dyn FnOnce(Result<Answer, ChatError>, &mut Cx<'_>)>;

/// The client of the test on this thread, and what waits for its answers.
#[derive(Default)]
struct Side {
    client: Option<TestClient>,
    later: HashMap<u64, Later>,
}

thread_local! {
    static SIDE: Rc<RefCell<Side>> = Rc::default();
}

fn side() -> Rc<RefCell<Side>> {
    SIDE.with(Rc::clone)
}

pub(crate) struct Driver(TestHost);

impl Driver {
    pub(crate) fn new(profiles: AgentProfilesConfig) -> Self {
        let host = TestHost::with_profiles(Some(profiles));
        let client = host.update(|cx| TestClient::new(cx));
        *side().borrow_mut() = Side {
            client: Some(client),
            later: HashMap::new(),
        };
        let driver = Self(host);
        driver.exchange();
        driver
    }

    pub(crate) fn run<R>(&self, action: impl FnOnce(&mut Cx<'_>) -> R) -> R {
        let result = self.0.update(action);
        self.exchange();
        result
    }

    pub(crate) fn settle(&self) {
        self.0.run_until_parked();
        self.exchange();
    }

    pub(crate) fn pass(&self, time: Duration) {
        self.0.advance_clock(time);
        self.settle();
    }

    /// Carries everything between the logic and the client until both are silent, and compares.
    #[expect(clippy::panic, reason = "a failed exchange fails the scenario")]
    fn exchange(&self) {
        if let Err(error) = self.try_exchange() {
            panic!("the exchange failed: {error}");
        }
    }

    fn try_exchange(&self) -> TestResult {
        loop {
            let batches = self.0.take_delivered();
            if batches.is_empty() {
                break;
            }
            for (_, batch) in batches {
                let side = side();
                let mut side = side.borrow_mut();
                let client = side.client.as_mut().ok_or("no client")?;
                let applied = client.hear(&batch)?;
                self.0.update(|cx| {
                    client.speak(cx)?;
                    client.read_all(cx)
                })?;
                for (number, result) in applied.replies {
                    if let Some(later) = side.later.remove(&number) {
                        self.0.update(|cx| later(result, cx));
                    }
                }
            }
        }
        let side = side();
        let side = side.borrow();
        let client = side.client.as_ref().ok_or("no client")?;
        self.0.update(|cx| client.check(cx))
    }
}

/// Asks for `command`; the answer is there at once.
fn ask(command: Command, cx: &mut Cx<'_>) -> Result<Answer, ChatError> {
    let side = side();
    let mut side = side.borrow_mut();
    let client = side.client.as_mut().ok_or(ChatError::RegistryUnavailable)?;
    let (_, answer) = client.ask(command, cx).map_err(as_error)?;
    answer.unwrap_or_else(|| Err(ChatError::Message("no answer yet".into())))
}

/// Asks for `command` and calls `later` with the answer.
fn ask_later(command: Command, cx: &mut Cx<'_>, later: Later) {
    let side = side();
    let mut side = side.borrow_mut();
    let asked = side.client.as_mut().map(|client| client.ask(command, cx));
    if let Some(Ok((number, _))) = asked {
        side.later.insert(number, later);
    }
}

#[expect(clippy::needless_pass_by_value, reason = "used with `map_err`")]
fn as_error(error: Box<dyn std::error::Error>) -> ChatError {
    ChatError::Message(error.to_string())
}

fn chat_id(project: &Path, id: LocalSessionId, cx: &ReadCx<'_>) -> Result<String, ChatError> {
    let runtime = cx.global::<Registry>().workspaces.get(project);
    let chat = runtime.and_then(|runtime| runtime.session(id));
    let chat = chat.filter(|chat| !chat.ephemeral);
    chat.map(|chat| chat.chat_id.clone())
        .ok_or(ChatError::ChatNotOpen)
}

fn act(
    project: &Path,
    id: LocalSessionId,
    action: ChatAction,
    cx: &mut Cx<'_>,
) -> Result<Answer, ChatError> {
    let chat_id = chat_id(project, id, cx)?;
    let side = side();
    let mut side = side.borrow_mut();
    let client = side.client.as_mut().ok_or(ChatError::RegistryUnavailable)?;
    let (_, answer) = client
        .act(project, &chat_id, action, cx)
        .map_err(as_error)?;
    answer.unwrap_or_else(|| Err(ChatError::Message("no answer yet".into())))
}

/// The session a chat has now.
fn session(project: &Path, chat_id: &str, cx: &Cx<'_>) -> Result<LocalSessionId, ChatError> {
    super::super::commands::find(project, chat_id, cx)
}

/// The functions of the registry the scenarios call, as commands of a client.
pub(crate) struct AgentRegistry;

impl AgentRegistry {
    pub(crate) fn create_chat(
        project: &Path,
        provider: ProviderId,
        profile_id: Option<&str>,
        start: ChatStart,
        prompt: Option<&str>,
        title: Option<String>,
        cx: &mut Cx<'_>,
    ) -> Result<CreatedChat, ChatError> {
        let command = Command::Start {
            project: project.to_path_buf(),
            chat: StartChat {
                profile_id: profile_id.map(ToOwned::to_owned),
                model: start.model,
                prompt: prompt.map(ToOwned::to_owned),
                title,
                own: start.own,
                ..StartChat::new(provider)
            },
        };
        Self::created(project, ask(command, cx)?, cx)
    }

    fn created(project: &Path, answer: Answer, cx: &Cx<'_>) -> Result<CreatedChat, ChatError> {
        let Answer::Chat(chat_id) = answer else {
            return Err(ChatError::ChatNotOpen);
        };
        Ok(CreatedChat {
            local_id: session(project, &chat_id, cx)?,
            chat_id,
        })
    }

    pub(crate) fn create_unattended_chat(
        chat: UnattendedChat,
        cx: &mut Cx<'_>,
    ) -> Result<CreatedChat, ChatError> {
        let project = chat.project.clone();
        let answer = ask(Command::StartUnattended(chat), cx)?;
        Self::created(&project, answer, cx)
    }

    pub(crate) fn watch_pilot_turn_end(
        project: &Path,
        chat_id: String,
        ended: impl FnOnce(TurnEnd, &mut Cx<'_>) + 'static,
        cx: &mut Cx<'_>,
    ) {
        let command = Command::WatchTurn {
            project: project.to_path_buf(),
            chat_id,
            own_limits: true,
        };
        let later = |answer, cx: &mut Cx<'_>| {
            if let Ok(Answer::TurnEnded(end)) = answer {
                ended(end, cx);
            }
        };
        ask_later(command, cx, Box::new(later));
    }

    pub(crate) fn ensure_session_connected(
        project: &Path,
        id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) -> LocalSessionId {
        let live = chat_id(project, id, cx).and_then(|chat_id| {
            act(project, id, ChatAction::Connect, cx)?;
            session(project, &chat_id, cx)
        });
        live.unwrap_or(id)
    }

    pub(crate) fn dispatch_prompt_now(
        project: &Path,
        id: LocalSessionId,
        text: &str,
        attachments: &[ContextAttachment],
        cx: &mut Cx<'_>,
    ) -> bool {
        let send = ChatAction::Send {
            text: text.to_owned(),
            attachments: attachments.to_vec(),
            mode: SendMode::Next,
            unasked: false,
        };
        act(project, id, send, cx).is_ok()
    }

    pub(crate) fn cancel_turn(
        project: &Path,
        id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        act(project, id, ChatAction::Stop, cx).map(drop)
    }

    pub(crate) fn respond_permission(
        project: &Path,
        id: LocalSessionId,
        request_id: String,
        option_id: String,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        let answer = ChatAction::AnswerPermission {
            request_id,
            option_id,
        };
        act(project, id, answer, cx).map(drop)
    }

    pub(crate) fn respond_plan(
        project: &Path,
        id: LocalSessionId,
        request_id: &str,
        accepted: bool,
        reason: Option<String>,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        let answer = ChatAction::AnswerPlan {
            request_id: request_id.to_owned(),
            accepted,
            reason,
        };
        act(project, id, answer, cx).map(drop)
    }

    pub(crate) fn steer_queued_prompt(
        project: &Path,
        id: LocalSessionId,
        prompt: u64,
        cx: &mut Cx<'_>,
    ) {
        assert!(act(project, id, ChatAction::Steer { id: prompt }, cx).is_ok());
    }

    pub(crate) fn send_queued_prompt_now(
        project: &Path,
        id: LocalSessionId,
        prompt: u64,
        reject_plan: bool,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        let send = ChatAction::SendQueued {
            id: prompt,
            reject_plan,
        };
        act(project, id, send, cx).map(drop)
    }

    pub(crate) fn send_scheduled_prompt_now(
        project: &Path,
        id: LocalSessionId,
        prompt: u64,
        cx: &mut Cx<'_>,
    ) -> bool {
        act(project, id, ChatAction::SendPlanned { id: prompt }, cx) == Ok(Answer::Changed(true))
    }

    pub(crate) fn set_config_option(
        project: &Path,
        id: LocalSessionId,
        option_id: String,
        value: String,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        act(
            project,
            id,
            ChatAction::SetOption {
                option_id,
                value,
                only_chat: false,
            },
            cx,
        )
        .map(drop)
    }

    pub(crate) fn switch_session_provider(
        project: &Path,
        id: LocalSessionId,
        provider: ProviderId,
        cx: &mut Cx<'_>,
    ) -> Result<(), ChatError> {
        act(project, id, ChatAction::SwitchProvider { provider }, cx).map(drop)
    }

    pub(crate) fn switch_chat_account(
        project: &Path,
        id: LocalSessionId,
        profile_id: &str,
        cx: &mut Cx<'_>,
    ) -> Result<AccountSwitchOutcome, ChatError> {
        let chat_id = chat_id(project, id, cx)?;
        let switch = ChatAction::SwitchAccount {
            profile_id: profile_id.to_owned(),
        };
        match act(project, id, switch, cx)? {
            Answer::Account {
                label,
                switched: true,
            } => Ok(AccountSwitchOutcome::Switched {
                live_id: session(project, &chat_id, cx)?,
                label,
            }),
            Answer::Account { label, .. } => Ok(AccountSwitchOutcome::Unchanged { label }),
            other => Err(ChatError::Message(format!("{other:?}"))),
        }
    }

    pub(crate) fn stop_background_task(
        project: &Path,
        id: LocalSessionId,
        task_id: String,
        cx: &mut Cx<'_>,
    ) {
        assert!(act(project, id, ChatAction::StopTask { task_id }, cx).is_ok());
    }

    pub(crate) fn cancel_wakeup(project: &Path, id: LocalSessionId, cx: &mut Cx<'_>) {
        assert!(act(project, id, ChatAction::CancelWakeup, cx).is_ok());
    }

    pub(crate) fn finish_rewind(
        project: &Path,
        id: LocalSessionId,
        from: Option<u64>,
        cx: &mut Cx<'_>,
    ) -> Option<usize> {
        act(
            project,
            id,
            ChatAction::FinishRewind { from, prompt: None },
            cx,
        )
        .ok()?;
        let runtime = cx.global::<Registry>().workspaces.get(project)?;
        Some(runtime.session(id)?.messages.len())
    }

    pub(crate) fn archive_session(
        project: &Path,
        id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) -> Option<String> {
        let command = Command::Archive {
            project: project.to_path_buf(),
            chats: vec![chat_id(project, id, cx).ok()?],
            unused_only: false,
        };
        match ask(command, cx) {
            Ok(Answer::Titles(mut titles)) => titles.pop(),
            _ => None,
        }
    }

    pub(crate) fn restore_archived_chat(
        project: &Path,
        chat_id: &str,
        cx: &mut Cx<'_>,
        done: impl FnOnce(Result<String, ChatError>, &mut Cx<'_>) + 'static,
    ) {
        let command = Command::Restore {
            project: project.to_path_buf(),
            chat_id: chat_id.to_owned(),
        };
        let later = |answer: Result<Answer, ChatError>, cx: &mut Cx<'_>| {
            let restored = answer.and_then(|answer| match answer {
                Answer::Chat(chat_id) => Ok(chat_id),
                other => Err(ChatError::Message(format!("{other:?}"))),
            });
            done(restored, cx);
        };
        ask_later(command, cx, Box::new(later));
    }

    pub(crate) fn delete_archived_chat(project: &Path, chat_id: &str, cx: &mut Cx<'_>) -> bool {
        let command = Command::DeleteArchived {
            project: project.to_path_buf(),
            chats: vec![chat_id.to_owned()],
        };
        ask(command, cx) == Ok(Answer::Count(1))
    }

    pub(crate) fn attach_window(project: &Path, viewer: u64, cx: &mut Cx<'_>) {
        let project = project.to_path_buf();
        assert!(ask(Command::OpenProject { project, viewer }, cx).is_ok());
    }

    pub(crate) fn detach_window(project: &Path, viewer: u64, cx: &mut Cx<'_>) {
        let project = project.to_path_buf();
        assert!(ask(Command::CloseProject { project, viewer }, cx).is_ok());
    }

    pub(crate) fn resume_queue(project: &Path, id: LocalSessionId, cx: &mut Cx<'_>) {
        drop(act(project, id, ChatAction::ResumeQueue, cx));
    }

    pub(crate) fn settle_sent(
        project: &Path,
        id: LocalSessionId,
        message: u64,
        again: bool,
        cx: &mut Cx<'_>,
    ) {
        drop(act(
            project,
            id,
            ChatAction::SettleSent { message, again },
            cx,
        ));
    }

    // What no client asks for.

    pub(crate) fn dispatch_next_queued_prompt(project: &Path, id: LocalSessionId, cx: &mut Cx<'_>) {
        Registry::dispatch_next_queued_prompt(project, id, cx);
    }

    pub(crate) fn init_with(
        hub: AgentHub,
        folders: crate::agent_registry::ChatFolders,
        pinned: &[std::path::PathBuf],
        cx: &mut Cx<'_>,
    ) {
        Registry::init_with(hub, folders, pinned, cx);
    }

    pub(crate) fn shutdown_all(cx: &mut Cx<'_>) {
        Registry::shutdown_all(cx);
    }

    pub(crate) fn with_session_mut<R>(
        project: &Path,
        id: LocalSessionId,
        cx: &mut Cx<'_>,
        change: impl FnOnce(&mut AgentSessionState) -> R,
    ) -> Option<R> {
        Registry::with_session_mut(project, id, cx, change)
    }

    pub(crate) fn persist_live_session(project: &Path, id: LocalSessionId, cx: &mut Cx<'_>) {
        Registry::persist_live_session(project, id, cx);
    }

    pub(crate) fn ensure_timer_running(cx: &mut Cx<'_>) {
        Registry::ensure_timer_running(cx);
    }

    pub(crate) fn rewind_session(
        id: LocalSessionId,
        plan: RewindPlan,
        cx: &ReadCx<'_>,
    ) -> Result<async_channel::Receiver<Result<RewindPlan, AgentError>>, AgentError> {
        Registry::rewind_session(id, plan, cx)
    }

    pub(crate) fn run_delegation(call: DelegationCall, cx: &mut Cx<'_>) {
        Registry::run_delegation(call, cx);
    }

    pub(crate) fn handle_remote_command(command: creso_remote::RemoteCommand, cx: &mut Cx<'_>) {
        Registry::handle_remote_command(command, cx);
    }
}
