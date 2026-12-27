//! Runs a call on a thread of its own: connects the phone, the agent, the voice, and the tools.

mod agent;
#[cfg(test)]
mod tests;

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Sender as PhoneSender;
use creso_agents::SessionLaunchSpec;
use creso_remote::{
    LiveCaller, LiveClientMessage, LiveFrame, LiveProblem, LiveRequest, LiveServerMessage,
    RemoteBridge,
};
use creso_speech::{VOICES, VoiceModelFiles};
use tracing::{info, warn};

use crate::brief;
use crate::call::{Action, Call, CallInfo};
use crate::phrases::Language;
use crate::tools::{Tools, saved_projects};
use crate::voice::{Speaker, VoiceEngine, VoiceEvent};
use crate::watch::{self, Notice, Watch};
use agent::{Agent, HubAgent};

/// Longest wait between two looks at the clock.
const TICK: Duration = Duration::from_millis(250);
/// Time between two looks at the chats.
const WATCH_INTERVAL: Duration = Duration::from_secs(1);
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
    Tool,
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
}

struct Current {
    call_id: String,
    device_id: String,
    inputs: Sender<Input>,
}

/// The one call this computer can be in, and the voice it keeps loaded for a while.
#[derive(Default)]
pub struct LiveCalls {
    engine: Arc<VoiceEngine>,
    current: Arc<Mutex<Option<Current>>>,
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
        self.start_with(
            caller,
            setup.bridge,
            setup.agent_name,
            move |inputs, bridge| {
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
                let agent = HubAgent::start(setup.agent, language, tools, inputs)?;
                let voices = inputs.clone();
                let used = Arc::clone(&engine);
                let speaker = Speaker::new(
                    voice,
                    language,
                    move || Ok(used.start(&program, &files)?.client.clone()),
                    move |event| {
                        let _ = voices.send(Input::Voice(event));
                    },
                )
                .map_err(|err| err.to_string())?;
                Ok(Parts {
                    agent: Box::new(agent),
                    speaker: Box::new(speaker),
                    watch,
                    released: Some(engine),
                })
            },
        );
    }

    /// Starts a call whose agent and voice come from `parts`, which runs on the call's thread.
    fn start_with(
        &self,
        caller: LiveCaller,
        bridge: RemoteBridge,
        agent_name: String,
        parts: impl FnOnce(&Sender<Input>, &RemoteBridge) -> Result<Parts, String> + Send + 'static,
    ) {
        let phone = caller.outgoing.clone();
        let call_id = match creso_agents::creso_mcp::transport::generate_token() {
            Ok(id) => id,
            Err(err) => return refuse(&phone, LiveProblem::Agent, &err.to_string()),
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
        let current = Arc::clone(&self.current);
        let started = thread::Builder::new()
            .name(String::from("creso-live"))
            .spawn(move || {
                let info = CallInfo {
                    call_id: call_id.clone(),
                    agent: agent_name,
                    voice: chosen_voice(caller.start.voice.as_deref()),
                    voices: VOICES.iter().map(|voice| (*voice).to_owned()).collect(),
                };
                info!(agent = %info.agent, "Live call started");
                let mut session = Session::new(info, caller, bridge, inputs);
                match parts(&session.inputs, &session.bridge) {
                    Ok(parts) => session.run(&received, &parts),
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

    /// Ends the running call and frees the voice, because CresoEdit or the companion stops.
    pub fn stop(&self) {
        let call = self.lock().take();
        if let Some(call) = call {
            let _ = call.inputs.send(Input::End);
        }
        self.engine.stop();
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

fn chosen_voice(wanted: Option<&str>) -> String {
    VOICES
        .iter()
        .find(|voice| Some(**voice) == wanted)
        .or_else(|| VOICES.first())
        .map_or_else(String::new, |voice| (*voice).to_owned())
}

/// Speaks sentences.
trait Speak: Send {
    fn say(&self, turn: u32, text: String);
    fn begin(&self, turn: u32);
}

impl Speak for Speaker {
    fn say(&self, turn: u32, text: String) {
        Self::say(self, turn, text);
    }

    fn begin(&self, turn: u32) {
        Self::begin(self, turn);
    }
}

/// What a call works with. Dropping it ends the agent and, after a while, the voice.
struct Parts {
    agent: Box<dyn Agent>,
    speaker: Box<dyn Speak>,
    watch: Arc<Mutex<Watch>>,
    released: Option<Arc<VoiceEngine>>,
}

impl Drop for Parts {
    fn drop(&mut self) {
        if let Some(engine) = &self.released {
            engine.release_later();
        }
    }
}

struct Session {
    call: Call,
    bridge: RemoteBridge,
    inputs: Sender<Input>,
    /// The phone, while it is connected.
    phone: Option<PhoneSender<LiveFrame>>,
    /// Number of the newest connection.
    connection: u32,
    offline_since: Option<Instant>,
    /// What the agent reported before it was ready.
    start_error: Option<String>,
}

impl Session {
    fn new(
        info: CallInfo,
        caller: LiveCaller,
        bridge: RemoteBridge,
        inputs: Sender<Input>,
    ) -> Self {
        let language = Language::from_tag(&caller.start.language);
        let mut session = Self {
            call: Call::new(info, language, Instant::now()),
            bridge,
            inputs,
            phone: None,
            connection: 0,
            offline_since: None,
            start_error: None,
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
        }
    }

    /// Passes `input` on to the call. Returns `false` when the call is over.
    fn take(&mut self, input: Input) -> bool {
        let now = Instant::now();
        match input {
            Input::Phone(caller) => {
                self.connect(*caller);
                self.call.reconnected();
            }
            Input::Message(connection, message) if connection == self.connection => match message {
                LiveClientMessage::Say { text, answers } => {
                    self.call.user_said(&text, answers.as_deref(), now);
                }
                LiveClientMessage::Hearing { active } => self.call.hearing(active, now),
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
            Input::Ask(request) => self.call.ask_about(*request),
            Input::End => return false,
        }
        true
    }

    fn poll_chats(&mut self, parts: &Parts) {
        let notices = parts
            .watch
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .poll(&self.bridge);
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
                    Action::Say { turn, text } => parts.speaker.say(turn, text),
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
