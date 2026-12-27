//! Runs a call on a thread of its own: connects the phone, the agent, the voice, and the tools.

mod agent;
#[cfg(test)]
mod tests;

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Sender as PhoneSender;
use creso_agents::SessionLaunchSpec;
use creso_remote::{
    LiveCaller, LiveClientMessage, LiveConversation, LiveFrame, LiveProblem, LiveRequest,
    LiveServerMessage, LiveSpeaker, RemoteBridge,
};
use creso_speech::{VOICES, VoiceModelFiles};
use tracing::{info, warn};

use crate::brief;
use crate::call::{Action, Call, CallInfo};
use crate::ear::{Ear, SpeechModel, Whisper};
use crate::phrases::Language;
use crate::read_aloud::Reader;
use crate::tools::{Tools, saved_projects};
use crate::voice::{Speaker, VoiceEngine, VoiceEvent};
use crate::watch::{self, Notice, Watch};
use agent::{Agent, HubAgent};

/// Longest wait between two looks at the clock.
const TICK: Duration = Duration::from_millis(250);
/// Time between two looks at the chats.
const WATCH_INTERVAL: Duration = Duration::from_secs(1);
/// Time between two saves of the conversation while it goes on.
const SAVE_INTERVAL: Duration = Duration::from_secs(5);
/// How long a new call waits until the one it replaces has saved its conversation.
const REPLACE_LIMIT: Duration = Duration::from_secs(5);
/// Letters of the name of a new conversation.
const ID_LETTERS: usize = 32;
/// How long a call goes on without its phone.
const OFFLINE_LIMIT: Duration = Duration::from_secs(30);
/// How long an agent may take to start; its first start on a computer can be slow.
const START_LIMIT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 90 });

/// Something that happened to a call.
pub(crate) enum Input {
    /// A phone connected, the first time or again.
    Phone(Box<LiveCaller>),
    /// A message from the connection with this number.
    Message(u32, LiveClientMessage),
    /// The connection with this number is gone.
    Lost(u32),
    Agent(AgentInput),
    Voice(VoiceEvent),
    /// What the user said in this line was written down, or could not be.
    Understood {
        line: u32,
        text: Option<String>,
    },
    /// The agent wants the user to be asked about this.
    Ask(Box<LiveRequest>),
    /// Ends the call.
    End,
}

/// What the agent of the call did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AgentInput {
    Ready,
    Text(String),
    /// It uses another tool.
    Tool,
    /// It works on.
    Alive,
    Done,
    /// The running turn failed.
    Failed(String),
    /// The agent is gone and cannot be used any more.
    Gone(String),
}

/// What a new call needs besides the phone.
#[derive(Debug, Clone)]
pub struct CallSetup {
    /// Chats, projects, and the way to the desktop.
    pub bridge: RemoteBridge,
    /// The agent to talk to. Its tools and instructions are added here.
    pub agent: SessionLaunchSpec,
    /// Name of the agent on the phone.
    pub agent_name: String,
    /// The program that speaks.
    pub voice_program: std::path::PathBuf,
    /// The model it uses.
    pub voice_files: VoiceModelFiles,
    /// Writes down what the user says (`None` = the phone does).
    pub speech_model: Option<SpeechModel>,
}

struct Current {
    call_id: String,
    device_id: String,
    inputs: Sender<Input>,
}

/// The one call this computer can be in, the one reply it can read aloud, and the voice both use.
#[derive(Default)]
pub struct LiveCalls {
    pub(crate) engine: Arc<VoiceEngine>,
    pub(crate) reader: Reader,
    current: Arc<Mutex<Option<Current>>>,
    /// Held by a call until its conversation is saved.
    saving: Arc<Mutex<()>>,
}

impl std::fmt::Debug for LiveCalls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveCalls")
            .field("in_call", &self.lock().is_some())
            .finish_non_exhaustive()
    }
}

impl LiveCalls {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Current>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hands a phone that was in the running call back to it. Returns the phone when it wants a
    /// new call; one it still had is ended then.
    #[must_use]
    pub fn resume(&self, caller: LiveCaller) -> Option<LiveCaller> {
        let mut current = self.lock();
        let Some(call) = current
            .as_ref()
            .filter(|call| call.device_id == caller.device_id)
        else {
            return Some(caller);
        };
        if caller.start.call_id.as_ref() == Some(&call.call_id) {
            match call.inputs.send(Input::Phone(Box::new(caller))) {
                Ok(()) => return None,
                Err(gone) => {
                    current.take();
                    return match gone.0 {
                        Input::Phone(caller) => Some(*caller),
                        _ => None,
                    };
                }
            }
        }
        let _ = call.inputs.send(Input::End);
        current.take();
        Some(caller)
    }

    /// Whether another device is in a call.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.lock().is_some()
    }

    /// Starts a call for `caller`. Ask [`Self::resume`] and [`Self::is_busy`] first.
    pub fn start(&self, caller: LiveCaller, setup: CallSetup) {
        let engine = Arc::clone(&self.engine);
        let voice = chosen_voice(caller.start.voice.as_deref());
        let language = Language::from_tag(&caller.start.language);
        let (program, files) = (setup.voice_program.clone(), setup.voice_files.clone());
        let model = setup.speech_model;
        let whisper = model.map(|model| Whisper::new(model, &caller.start.language));
        self.start_with(
            caller,
            setup.bridge,
            setup.agent_name,
            whisper.is_some(),
            move |inputs, bridge, conversation| {
                let watch: Arc<Mutex<Watch>> = Arc::default();
                let asks = inputs.clone();
                let tools = Tools::new(
                    bridge.clone(),
                    Arc::clone(&watch),
                    saved_projects,
                    Box::new(move |request| {
                        let _ = asks.send(Input::Ask(Box::new(request)));
                    }),
                );
                let agent = HubAgent::start(
                    setup.agent,
                    brief::brief(language, &conversation.lines),
                    tools,
                    inputs,
                )?;
                let voices = inputs.clone();
                // Held until the speaker's thread ends.
                let used = Arc::new(engine.hold());
                let slow = Arc::clone(&used);
                let speaker = Speaker::new(
                    voice,
                    language,
                    move || used.start(&program, &files),
                    move |event| {
                        if event == VoiceEvent::TooSlow {
                            slow.give_up();
                        }
                        let _ = voices.send(Input::Voice(event));
                    },
                )
                .map_err(|err| err.to_string())?;
                Ok(Parts {
                    agent: Box::new(agent),
                    speaker: Box::new(speaker),
                    ear: whisper.and_then(|whisper| {
                        Ear::start(Box::new(whisper), inputs.clone())
                            .inspect_err(|err| warn!(%err, "Could not start to write down speech"))
                            .ok()
                    }),
                    watch,
                })
            },
        );
    }

    /// Starts a call whose agent and voice come from `parts`, which runs on the call's thread. With
    /// `takes_sound`, the phone sends what the user says also as sound.
    fn start_with(
        &self,
        caller: LiveCaller,
        bridge: RemoteBridge,
        agent_name: String,
        takes_sound: bool,
        parts: impl FnOnce(&Sender<Input>, &RemoteBridge, &LiveConversation) -> Result<Parts, String>
        + Send
        + 'static,
    ) {
        let phone = caller.outgoing.clone();
        let new_id = creso_agents::creso_mcp::transport::generate_token;
        let (call_id, new_conversation) = match (new_id(), new_id()) {
            (Ok(call), Ok(conversation)) => (call, conversation),
            (Err(err), _) | (_, Err(err)) => {
                return refuse(&phone, LiveProblem::Agent, &err.to_string());
            }
        };
        let (inputs, received) = channel();
        {
            let mut current = self.lock();
            // Another phone may have been faster since the caller asked.
            if current.is_some() {
                drop(current);
                return refuse(&phone, LiveProblem::Busy, "Another device is in a call.");
            }
            *current = Some(Current {
                call_id: call_id.clone(),
                device_id: caller.device_id.clone(),
                inputs: inputs.clone(),
            });
        }
        // The voice speaks one sentence at a time, so a reply that is read would delay the call.
        self.reader.stop();
        let current = Arc::clone(&self.current);
        let saving = Arc::clone(&self.saving);
        let started = thread::Builder::new()
            .name(String::from("creso-live"))
            .spawn(move || {
                let is_mine = wait_for(&saving);
                let saved = caller.start.conversation_id.as_deref();
                let conversation = saved
                    .and_then(|id| bridge.live_conversations().load(id))
                    .unwrap_or_else(|| {
                        let id = new_conversation.chars().take(ID_LETTERS).collect();
                        LiveConversation::new(id)
                    });
                let info = CallInfo {
                    call_id: call_id.clone(),
                    conversation_id: conversation.id.clone(),
                    agent: agent_name,
                    voice: chosen_voice(caller.start.voice.as_deref()),
                    voices: VOICES.iter().map(|voice| (*voice).to_owned()).collect(),
                    takes_sound,
                };
                info!(agent = %info.agent, "Live call started");
                let mut session = Session::new(info, caller, bridge, inputs, conversation);
                match parts(&session.inputs, &session.bridge, &session.conversation) {
                    Ok(mut parts) => {
                        session.ear = parts.ear.take();
                        session.go_on(&parts);
                        session.run(&received, &parts);
                        session.save(&parts);
                        // Ending the agent takes a while.
                        drop(is_mine);
                    }
                    Err(message) => session.fail(LiveProblem::Agent, message),
                }
                session.end();
                let mut current = current.lock().unwrap_or_else(PoisonError::into_inner);
                // Another call may have taken its place.
                current.take_if(|call| call.call_id == call_id);
                info!("Live call ended");
            });
        if let Err(err) = started {
            warn!(%err, "Could not start a Live call");
            self.lock().take();
            refuse(&phone, LiveProblem::Agent, &err.to_string());
        }
    }

    /// How fast the voice talks in calls and when it reads aloud, in percent of its own tempo.
    /// Sentences it has not begun yet follow a change.
    pub fn set_voice_speed(&self, percent: u16) {
        self.engine.tempo.set(percent);
    }

    /// Ends the running call because the companion stops, and frees the voice unless it reads.
    pub fn end_call(&self) {
        let call = self.lock().take();
        if let Some(call) = call {
            let _ = call.inputs.send(Input::End);
        }
        if !self.reader.is_reading() {
            self.engine.stop();
        }
    }

    /// Ends everything that is said and frees the voice.
    pub fn stop(&self) {
        self.reader.stop();
        self.end_call();
    }
}

/// Waits for `lock`, but not forever: a call that hangs must not keep the next one from starting.
fn wait_for(lock: &Mutex<()>) -> Option<std::sync::MutexGuard<'_, ()>> {
    let started = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) if started.elapsed() > REPLACE_LIMIT => {
                warn!("The last Live call has not ended yet");
                return None;
            }
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// Tells a phone why it cannot have a call.
pub fn refuse(phone: &PhoneSender<LiveFrame>, problem: LiveProblem, message: &str) {
    for message in [
        LiveServerMessage::Failed {
            problem,
            message: message.to_owned(),
        },
        LiveServerMessage::Ended,
    ] {
        let _ = phone.try_send(LiveFrame::Message(message));
    }
}

pub(crate) fn chosen_voice(wanted: Option<&str>) -> String {
    VOICES
        .iter()
        .find(|voice| Some(**voice) == wanted)
        .or_else(|| VOICES.first())
        .map_or_else(String::new, |voice| (*voice).to_owned())
}

/// Speaks sentences.
trait Speak: Send {
    fn say(&self, turn: u32, text: String, joins: bool);
    fn begin(&self, turn: u32);
}

impl Speak for Speaker {
    fn say(&self, turn: u32, text: String, joins: bool) {
        Self::say(self, turn, text, joins);
    }

    fn begin(&self, turn: u32) {
        Self::begin(self, turn);
    }
}

/// What a call works with. Dropping it ends the agent and, after a while, the voice.
struct Parts {
    agent: Box<dyn Agent>,
    speaker: Box<dyn Speak>,
    /// Taken over by the session.
    ear: Option<Ear>,
    watch: Arc<Mutex<Watch>>,
}

fn lock(watch: &Mutex<Watch>) -> std::sync::MutexGuard<'_, Watch> {
    watch.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Session {
    call: Call,
    bridge: RemoteBridge,
    inputs: Sender<Input>,
    ear: Option<Ear>,
    /// The phone, while it is connected.
    phone: Option<PhoneSender<LiveFrame>>,
    /// Number of the newest connection.
    connection: u32,
    offline_since: Option<Instant>,
    /// What the agent reported before it was ready.
    start_error: Option<String>,
    conversation: LiveConversation,
    /// Whether the conversation has a file, which the user may delete meanwhile.
    is_saved: bool,
    saved_at: Instant,
}

impl Session {
    fn new(
        info: CallInfo,
        caller: LiveCaller,
        bridge: RemoteBridge,
        inputs: Sender<Input>,
        conversation: LiveConversation,
    ) -> Self {
        let now = Instant::now();
        let language = Language::from_tag(&caller.start.language);
        let mut session = Self {
            call: Call::new(info, language, conversation.lines.clone(), now),
            bridge,
            inputs,
            ear: None,
            phone: None,
            connection: 0,
            offline_since: None,
            start_error: None,
            is_saved: !conversation.lines.is_empty(),
            conversation,
            saved_at: now,
        };
        session.connect(caller);
        session
    }

    fn connect(&mut self, caller: LiveCaller) {
        self.connection = self.connection.wrapping_add(1);
        let (connection, inputs) = (self.connection, self.inputs.clone());
        let incoming = caller.incoming;
        let reader = thread::Builder::new()
            .name(String::from("creso-live-phone"))
            .spawn(move || {
                while let Ok(message) = incoming.recv_blocking() {
                    if inputs.send(Input::Message(connection, message)).is_err() {
                        return;
                    }
                }
                let _ = inputs.send(Input::Lost(connection));
            });
        if let Err(err) = reader {
            warn!(%err, "Could not listen to the phone of a Live call");
            let _ = self.inputs.send(Input::Lost(connection));
        }
        self.phone = Some(caller.outgoing);
        self.offline_since = None;
    }

    fn run(&mut self, received: &Receiver<Input>, parts: &Parts) {
        let started = Instant::now();
        let mut watched = started;
        self.poll_chats(parts);
        self.act(parts);
        loop {
            match received.recv_timeout(TICK) {
                Ok(input) => {
                    if !self.take(input) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            if self
                .offline_since
                .is_some_and(|since| now.duration_since(since) > OFFLINE_LIMIT)
            {
                info!("Live call given up: the phone did not come back");
                return;
            }
            if self.call.is_waiting_for_agent() && now.duration_since(started) > START_LIMIT {
                let message = self.start_error.take().unwrap_or_else(|| {
                    String::from("The agent did not start. Check it in a chat on the computer.")
                });
                return self.fail(LiveProblem::Agent, message);
            }
            if now.duration_since(watched) >= WATCH_INTERVAL {
                watched = now;
                self.poll_chats(parts);
            }
            self.call.tick(now);
            self.act(parts);
            if now.duration_since(self.saved_at) >= SAVE_INTERVAL && self.call.take_unsaved() {
                self.saved_at = now;
                self.save(parts);
            }
        }
    }

    /// Takes over what the last call of the conversation left open.
    fn go_on(&mut self, parts: &Parts) {
        let watched = std::mem::take(&mut self.conversation.watched);
        lock(&parts.watch).follow(watched);
        for news in std::mem::take(&mut self.conversation.news) {
            self.call.add_news(news);
        }
    }

    /// Saves the conversation once the user said something, unless they deleted it meanwhile.
    fn save(&mut self, parts: &Parts) {
        let store = self.bridge.live_conversations();
        let lines = self.call.lines();
        let is_empty = !lines.iter().any(|line| line.who == LiveSpeaker::You);
        if is_empty || (self.is_saved && !store.contains(&self.conversation.id)) {
            return;
        }
        self.conversation.lines = lines;
        self.conversation.watched = lock(&parts.watch).followed();
        self.conversation.news = self.call.untold_news();
        self.conversation.agent = self.call.agent_name().to_owned();
        match store.save(&mut self.conversation) {
            Ok(()) => self.is_saved = true,
            Err(err) => warn!(%err, "Could not save a Live conversation"),
        }
    }

    /// Passes `input` on to the call. Returns `false` when the call is over.
    fn take(&mut self, input: Input) -> bool {
        let now = Instant::now();
        match input {
            Input::Phone(caller) => {
                self.connect(*caller);
                self.forget_sound();
                self.call.reconnected();
            }
            Input::Message(connection, message) if connection == self.connection => match message {
                LiveClientMessage::Say {
                    text,
                    answers,
                    recorded,
                } => self.user_said(&text, answers, recorded, now),
                LiveClientMessage::Sound(pcm) => {
                    if let Some(ear) = &mut self.ear {
                        ear.add(&pcm);
                    }
                }
                LiveClientMessage::Hearing { active } => {
                    if !active {
                        self.forget_sound();
                    }
                    self.call.hearing(active, now);
                }
                LiveClientMessage::Interrupt => self.call.interrupt(now),
                LiveClientMessage::Hold { active } => self.call.hold(active, now),
                LiveClientMessage::HangUp => return false,
                LiveClientMessage::Ping => self.send(LiveServerMessage::Pong),
                LiveClientMessage::Start(_) | LiveClientMessage::Unknown => {}
            },
            Input::Lost(connection) if connection == self.connection => {
                self.phone = None;
                self.offline_since = Some(now);
                self.call.disconnected();
            }
            // From a connection that was replaced.
            Input::Message(..) | Input::Lost(_) => {}
            Input::Agent(AgentInput::Ready) => self.call.agent_ready(now),
            Input::Agent(AgentInput::Text(delta)) => self.call.agent_text(&delta),
            Input::Agent(AgentInput::Tool) => self.call.agent_uses_tool(),
            Input::Agent(AgentInput::Alive) => self.call.agent_is_alive(),
            Input::Agent(AgentInput::Done) => self.call.agent_done(now),
            Input::Agent(AgentInput::Failed(message)) => {
                if self.call.is_waiting_for_agent() {
                    self.start_error = Some(message);
                } else {
                    self.call.agent_failed(&message, now);
                }
            }
            Input::Agent(AgentInput::Gone(message)) => {
                let message = self.start_error.take().unwrap_or(message);
                self.fail(LiveProblem::Agent, message);
                return false;
            }
            Input::Voice(VoiceEvent::TooSlow) => {
                self.fail(LiveProblem::TooSlow, String::new());
                return false;
            }
            Input::Voice(VoiceEvent::Failed(message)) => {
                self.fail(LiveProblem::Voice, message);
                return false;
            }
            Input::Voice(event) => self.call.voice(event, now),
            Input::Understood { line, text } => self.call.understood(line, text.as_deref(), now),
            Input::Ask(request) => self.call.ask_about(*request),
            Input::End => return false,
        }
        true
    }

    /// Has the computer write down what the user said when there is sound of it.
    fn user_said(&mut self, text: &str, answers: Option<String>, recorded: bool, now: Instant) {
        let recording = self.ear.as_mut().and_then(Ear::take);
        if let Some(ear) = &self.ear
            && let Some(recording) = recording
            && recorded
            && !text.trim().is_empty()
        {
            let limit = recording.limit();
            let line = self.call.user_spoke(text, answers, limit, now);
            ear.write_down(line, recording);
        } else {
            self.call.user_said(text, answers.as_deref(), now);
        }
    }

    fn forget_sound(&mut self) {
        if let Some(ear) = &mut self.ear {
            ear.clear();
        }
    }

    fn poll_chats(&mut self, parts: &Parts) {
        let notices = lock(&parts.watch).poll(&self.bridge);
        for notice in notices {
            match notice {
                Notice::Request(request) => self.call.add_request(request),
                Notice::Gone(id) => self.call.request_gone(&id),
                Notice::Ended {
                    project,
                    chat,
                    error,
                    last,
                } => {
                    let news = brief::chat_ended(&project, &chat, error.as_deref(), &last);
                    self.call.add_news(news);
                }
            }
        }
    }

    /// Does what the call asks for.
    fn act(&mut self, parts: &Parts) {
        loop {
            let actions = self.call.take_actions();
            if actions.is_empty() {
                return;
            }
            for action in actions {
                match action {
                    Action::Send(message) => self.send(message),
                    Action::Play { turn, pcm } => self.send_frame(LiveFrame::Sound { turn, pcm }),
                    Action::BeginTurn(turn) => parts.speaker.begin(turn),
                    Action::Say { turn, text, joins } => parts.speaker.say(turn, text, joins),
                    Action::Prompt(prompt) => parts.agent.prompt(prompt),
                    Action::Cancel => parts.agent.cancel(),
                    Action::Answer { request, accepted } => {
                        if watch::answer(&self.bridge, &request, accepted) {
                            self.call.request_answered(accepted);
                        } else {
                            self.call.request_not_answered();
                        }
                    }
                }
            }
        }
    }

    fn send(&self, message: LiveServerMessage) {
        self.send_frame(LiveFrame::Message(message));
    }

    fn send_frame(&self, frame: LiveFrame) {
        if let Some(phone) = &self.phone {
            // A full or closed connection shows up as lost.
            let _ = phone.try_send(frame);
        }
    }

    fn fail(&mut self, problem: LiveProblem, message: String) {
        warn!(?problem, %message, "Live call failed");
        for action in self.call.take_actions() {
            if let Action::Send(message) = action {
                self.send(message);
            }
        }
        self.send(LiveServerMessage::Failed { problem, message });
    }

    fn end(&mut self) {
        self.send(LiveServerMessage::Ended);
        // Closes the connection once everything is sent.
        self.phone = None;
    }
}
