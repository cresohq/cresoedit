//! Stands for the chat manager: hears what a client says, and tells what it is told to tell.

use std::cell::Cell;
use std::collections::VecDeque;
use std::error::Error;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use creso_agents::{
    AgentPlan, AgentProfilesConfig, AgentRunState, ChatMessage, ChatMessageRole, PermissionOption,
    PermissionOptionKind, PermissionRequest, PlanDecision, ProviderId,
};
use creso_chats_client::chat::ChatInfo;
use creso_chats_client::connection::{LineEnd, LineEvent};
use creso_chats_client::project::StoreLoadState;
use creso_chats_client::protocol::{
    Answer, Batch, Change, ChatAction, ChatChange, ChatSettings as ToldSettings, Command, Env,
    FromLogic, Outcome, ProjectChange, Reply, ToLogic,
};

use super::{Client, Goal, Wishes};
use crate::chat_settings::{ChatMode, ChatSettings};
use crate::link::{LinkEvent, LinkMessage, Speaks};
use crate::place::Place;

pub(crate) type TestResult = Result<(), Box<dyn Error>>;

const PROJECT: &str = "/tmp/project";
/// The id of the chat that is shown.
pub(crate) const CHAT: &str = "chat";

struct Line(Arc<Mutex<Vec<ToLogic>>>);

impl Speaks for Line {
    fn say(&self, message: ToLogic) {
        let mut said = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        said.push(message);
    }

    fn change_now(&self) {}
}

/// The client itself, or what shows it.
pub(crate) trait Shows {
    fn client(&mut self) -> &mut Client;
    /// The client heard something.
    fn heard(&mut self) {}
}

impl Shows for Client {
    fn client(&mut self) -> &mut Client {
        self
    }
}

/// A manager and the client it talks to.
pub(crate) struct Rig<V = Client> {
    pub(crate) view: V,
    /// The chat, as the client knows it.
    pub(crate) info: ChatInfo,
    said: Arc<Mutex<Vec<ToLogic>>>,
    attempts: Rc<Cell<u64>>,
    batch: u64,
}

impl Rig {
    /// A client that wants `goal`. Nothing is connected yet.
    pub(crate) fn new(goal: Goal, settings: ChatSettings) -> Self {
        Self::with_wishes(goal, settings, Wishes::default())
    }

    pub(crate) fn with_wishes(goal: Goal, settings: ChatSettings, wishes: Wishes) -> Self {
        let place = Place {
            project: PathBuf::from(PROJECT),
            folder: PathBuf::from(PROJECT),
        };
        let attempts = Rc::new(Cell::new(0));
        let counted = Rc::clone(&attempts);
        let title = String::from("A chat");
        let info = ChatInfo::new(CHAT.into(), PROJECT.into(), settings.provider(), title);
        let mut view = Client::new(
            place,
            AgentProfilesConfig::default(),
            ToldSettings::default(),
            (goal, settings),
            wishes,
            Box::new(move |attempt| {
                counted.set(attempt);
                Ok(())
            }),
        );
        view.connect();
        Self {
            view,
            info,
            said: Arc::default(),
            attempts,
            batch: 0,
        }
    }

    /// A new chat with `provider` in Ask, connected and ready. What was said so far is forgotten.
    pub(crate) fn ready(provider: ProviderId) -> Self {
        let mut rig = Self::new(
            Goal::New,
            ChatSettings::new(provider, Some(ChatMode::Ask), None, None),
        );
        rig.connect();
        rig.loads(false);
        rig.starts();
        rig.runs();
        rig.commands();
        rig
    }

    /// Shows the client from now on.
    pub(crate) fn shown_by<V>(self, show: impl FnOnce(Client) -> V) -> Rig<V> {
        Rig {
            view: show(self.view),
            info: self.info,
            said: self.said,
            attempts: self.attempts,
            batch: self.batch,
        }
    }
}

impl<V: Shows> Rig<V> {
    pub(crate) fn attempts(&self) -> u64 {
        self.attempts.get()
    }

    pub(crate) fn hear(&mut self, event: LinkEvent) {
        let attempt = self.attempts();
        self.view.client().hear(LinkMessage { attempt, event });
        self.view.heard();
    }

    /// There is a manager.
    pub(crate) fn connect(&mut self) {
        self.batch = 0;
        self.said = Arc::default();
        let line = Line(Arc::clone(&self.said));
        self.hear(LinkEvent::Line(Box::new(line), Env::default()));
        self.hear(LinkEvent::Event(LineEvent::Connected));
    }

    pub(crate) fn ends(&mut self, end: LineEnd) {
        self.hear(LinkEvent::Event(LineEvent::Ended(end)));
    }

    pub(crate) fn tell(&mut self, changes: Vec<Change>, replies: Vec<Reply>) {
        self.batch += 1;
        let batch = Batch {
            number: self.batch,
            first: self.batch == 1,
            changes,
            replies,
        };
        self.hear(LinkEvent::Event(LineEvent::Said(FromLogic::Changes(batch))));
    }

    /// The chats of the project are loaded, and the chat is one of them if it `is_there`.
    pub(crate) fn loads(&mut self, is_there: bool) {
        let mut changes = vec![Change::Project {
            project: PROJECT.into(),
            change: ProjectChange::Loaded {
                state: StoreLoadState::Loaded,
                error: None,
            },
        }];
        if is_there {
            changes.push(self.chat_change(ChatChange::New(Box::new(self.info.clone()))));
        }
        self.tell(changes, Vec::new());
    }

    /// The chat the client asked for was started.
    pub(crate) fn starts(&mut self) {
        for (request, command) in self.commands() {
            if matches!(command, Command::Start { .. }) {
                let new = ChatChange::New(Box::new(self.info.clone()));
                let new = self.chat_change(new);
                self.tell(vec![new], vec![done(request, Answer::Chat(CHAT.into()))]);
            }
        }
        self.says(Vec::new());
    }

    /// The agent runs and waits for messages.
    pub(crate) fn runs(&mut self) {
        self.change(|info| {
            info.hub_connected = true;
            info.run_state = AgentRunState::Idle;
            info.remote_session_id = Some(String::from("s"));
        });
    }

    /// The agent works on a message.
    pub(crate) fn works(&mut self) {
        self.change(|info| {
            info.run_state = AgentRunState::Working;
            info.turn_started_at = Some(Instant::now());
        });
    }

    /// The agent is done with it.
    pub(crate) fn rests(&mut self) {
        self.change(|info| {
            info.run_state = AgentRunState::Idle;
            info.turn_started_at = None;
        });
    }

    /// The same, but nobody tells the client.
    pub(crate) fn rests_later(&mut self) {
        self.info.run_state = AgentRunState::Idle;
        self.info.turn_started_at = None;
    }

    /// The agent asks, the first one now and the others after it.
    pub(crate) fn asks(&mut self, requests: Vec<PermissionRequest>) {
        self.change(|info| {
            let mut requests = VecDeque::from(requests);
            info.pending_permission = requests.pop_front();
            info.queued_permissions = requests;
        });
    }

    pub(crate) fn change(&mut self, change: impl FnOnce(&mut ChatInfo)) {
        let old = self.info.clone();
        change(&mut self.info);
        let changes = ChatChange::Info(self.info.changes_since(&old));
        let changes = vec![self.chat_change(changes)];
        self.tell(changes, Vec::new());
    }

    /// The whole transcript.
    pub(crate) fn says(&mut self, messages: Vec<ChatMessage>) {
        let messages = messages.into_iter().map(Arc::new).collect();
        let change = self.chat_change(ChatChange::Transcript(messages));
        self.tell(vec![change], Vec::new());
    }

    pub(crate) fn chat_change(&self, change: ChatChange) -> Change {
        Change::Chat {
            project: PROJECT.into(),
            chat_id: self.info.chat_id.clone(),
            change,
        }
    }

    pub(crate) fn answer(&mut self, request: u64, outcome: Outcome) {
        self.tell(Vec::new(), vec![Reply { request, outcome }]);
    }

    /// What the client asked for since the last time.
    pub(crate) fn commands(&self) -> Vec<(u64, Command)> {
        let said = std::mem::take(&mut *self.said.lock().unwrap_or_else(PoisonError::into_inner));
        let commands = said.into_iter().filter_map(|message| match message {
            ToLogic::Request { number, command } => Some((number, command)),
            _ => None,
        });
        commands.collect()
    }

    /// What it wanted from the chat since the last time.
    pub(crate) fn numbered_actions(&self) -> Vec<(u64, ChatAction)> {
        let commands = self.commands().into_iter();
        let actions = commands.filter_map(|(number, command)| match command {
            Command::Chat { action, .. } => Some((number, action)),
            _ => None,
        });
        actions.collect()
    }

    pub(crate) fn actions(&self) -> Vec<ChatAction> {
        let actions = self.numbered_actions().into_iter();
        actions.map(|(_, action)| action).collect()
    }

    /// The messages it sent since the last time.
    pub(crate) fn sent(&self) -> Vec<String> {
        let actions = self.actions().into_iter();
        let texts = actions.filter_map(|action| match action {
            ChatAction::Send { text, .. } => Some(text),
            _ => None,
        });
        texts.collect()
    }
}

pub(crate) const fn done(request: u64, answer: Answer) -> Reply {
    Reply {
        request,
        outcome: Outcome::Done(answer),
    }
}

pub(crate) fn message(id: u64, role: ChatMessageRole, text: &str) -> ChatMessage {
    ChatMessage {
        id,
        role,
        text: text.to_owned(),
        thinking: String::new(),
        tool_calls: Vec::new(),
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: false,
        created_at_secs: None,
        provider: None,
        answer_start: None,
    }
}

pub(crate) fn user(id: u64, text: &str) -> ChatMessage {
    message(id, ChatMessageRole::User, text)
}

pub(crate) fn assistant(id: u64, text: &str) -> ChatMessage {
    message(id, ChatMessageRole::Assistant, text)
}

/// A request to run a command, which can be allowed once or rejected.
pub(crate) fn permission(id: &str, title: &str) -> PermissionRequest {
    let option = |id: &str, label: &str, kind| PermissionOption {
        option_id: id.to_owned(),
        label: label.to_owned(),
        kind,
    };
    PermissionRequest {
        request_id: id.to_owned(),
        title: title.to_owned(),
        detail: String::from("details"),
        tool_name: Some(String::from("run_command")),
        command: Some(String::from("ls -la")),
        file_path: None,
        crosses_sandbox_boundary: false,
        mcp_server: None,
        options: vec![
            option("allow_once", "Allow once", PermissionOptionKind::AllowOnce),
            option("reject_once", "Reject", PermissionOptionKind::RejectOnce),
        ],
    }
}

pub(crate) fn plan(id: &str, name: &str) -> AgentPlan {
    AgentPlan {
        request_id: id.to_owned(),
        tool_call_id: String::new(),
        name: Some(name.to_owned()),
        overview: None,
        plan_markdown: String::from("Step 1"),
        todos: Vec::new(),
        phases: Vec::new(),
        decision: PlanDecision::Pending,
    }
}

pub(crate) fn allowed(request_id: &str, option_id: &str) -> ChatAction {
    ChatAction::AnswerPermission {
        request_id: request_id.to_owned(),
        option_id: option_id.to_owned(),
    }
}

pub(crate) fn decided(request_id: &str, accepted: bool) -> ChatAction {
    ChatAction::AnswerPlan {
        request_id: request_id.to_owned(),
        accepted,
        reason: None,
    }
}
