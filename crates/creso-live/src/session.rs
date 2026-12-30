//! Runs a call on a thread of its own: connects the phone, the chat, and the voice.

#[cfg(test)]
mod tests;

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::{Receiver as AnswerReceiver, Sender as PhoneSender, TryRecvError};
use creso_remote::{
    LiveCaller, LiveClientMessage, LiveFrame, LiveProblem, LiveServerMessage, PromptMentions,
    RemoteBridge, RemoteCommand, Reply, SendPromptError,
};
use creso_speech::{VOICES, VoiceModelFiles};
use tracing::{info, warn};

use crate::call::{Action, Call, CallInfo};
use crate::chat::{self, Chat, ChatEvent};
use crate::ear::{Ear, SpeechModel, Whisper};
use crate::phrases::Language;
use crate::read_aloud::Reader;
use crate::voice::{Speaker, VoiceEngine, VoiceEvent};

/// Longest wait between two looks at the clock and the chat.
const TICK: Duration = Duration::from_millis(20);
/// How long a call goes on without its phone.
const OFFLINE_LIMIT: Duration = Duration::from_secs(30);
/// How long the chat may take to be found.
const FIND_LIMIT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });

/// Shown by apps up to 1.1.0, which cannot say which chat they want.
const NEEDS_NEWER_APP: &str =
    "Update the phone app to use Live. Calls now start in a chat of a project.";
const CHAT_CLOSED: &str = "The chat is closed or in the archive. Open it on the computer first.";

/// Something that happened to a call.
pub(crate) enum Input {
    /// A phone connected, the first time or again.
    Phone(Box<LiveCaller>),
    /// A message from the connection with this number.
    Message(u32, LiveClientMessage),
    /// The connection with this number is gone.
    Lost(u32),
    Voice(VoiceEvent),
    /// What the user said in this line was written down, or could not be.
    Understood {
        line: u32,
        text: Option<String>,
    },
    /// Ends the call.
    End,
}

/// What a new call needs besides the phone.
#[derive(Debug, Clone)]
pub struct CallSetup {
    /// The chats, and the way to them.
    pub bridge: RemoteBridge,
    /// The program that speaks.
    pub voice_program: std::path::PathBuf,
    /// The model it uses.
    pub voice_files: VoiceModelFiles,
    /// Writes down what the user says (`None` = the phone does).
    pub speech_model: Option<SpeechModel>,
}

struct Current {
    call_id: String,
    workspace_id: String,
    chat_id: String,
    device_id: String,
    inputs: Sender<Input>,
}

/// The one call this computer can be in, the one reply it can read aloud, and the voice both use.
#[derive(Default)]
pub struct LiveCalls {
    pub(crate) engine: Arc<VoiceEngine>,
    pub(crate) reader: Reader,
    current: Arc<Mutex<Option<Current>>>,
    /// Who speaks; `None` is the default.
    voice: Mutex<Option<&'static str>>,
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
    /// new call; one it still had is ended then. An app that is too old for calls with a chat is
    /// refused.
    #[must_use]
    pub fn resume(&self, caller: LiveCaller) -> Option<LiveCaller> {
        if caller.start.chat().is_none() {
            refuse(&caller.outgoing, LiveProblem::Agent, NEEDS_NEWER_APP);
            return None;
        }
        let mut current = self.lock();
        let Some(call) = current
            .as_ref()
            .filter(|call| call.device_id == caller.device_id)
        else {
            return Some(caller);
        };
        if caller.start.call_id.as_ref() == Some(&call.call_id) {
            if caller.start.chat() != Some((&call.workspace_id, &call.chat_id)) {
                refuse(
                    &caller.outgoing,
                    LiveProblem::Chat,
                    "This call belongs to another chat.",
                );
                return None;
            }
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
        let voice = self.voice().to_owned();
        let language = Language::from_tag(&caller.start.language);
        let (program, files) = (setup.voice_program.clone(), setup.voice_files.clone());
        let model = setup.speech_model;
        let whisper = model.map(|model| Whisper::new(model, &caller.start.language));
        self.start_with(caller, setup.bridge, whisper.is_some(), move |inputs| {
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
                speaker: Box::new(speaker),
                ear: whisper.and_then(|whisper| {
                    Ear::start(Box::new(whisper), inputs.clone())
                        .inspect_err(|err| warn!(%err, "Could not start to write down speech"))
                        .ok()
                }),
            })
        });
    }

    /// Starts a call whose audio comes from `parts`, which runs on the call's thread. With
    /// `takes_sound`, the phone sends what the user says also as sound.
    fn start_with(
        &self,
        caller: LiveCaller,
        bridge: RemoteBridge,
        takes_sound: bool,
        parts: impl FnOnce(&Sender<Input>) -> Result<Parts, String> + Send + 'static,
    ) {
        let phone = caller.outgoing.clone();
        let Some((workspace_id, chat_id)) = caller.start.chat() else {
            return refuse(&phone, LiveProblem::Agent, NEEDS_NEWER_APP);
        };
        let chat = bridge.active_chat_detail(workspace_id, chat_id);
        // A new chat may show up a moment later.
        let agent = chat.map_or_default(|chat| chat.summary.provider_label);

        let call_id = match creso_agents::creso_mcp::transport::generate_token() {
            Ok(id) => id,
            Err(err) => return refuse(&phone, LiveProblem::Agent, &err.to_string()),
        };
        let chat = Chat::new(workspace_id.to_owned(), chat_id.to_owned(), call_id.clone());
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
                workspace_id: workspace_id.to_owned(),
                chat_id: chat_id.to_owned(),
                device_id: caller.device_id.clone(),
                inputs: inputs.clone(),
            });
        }
        // The voice speaks one sentence at a time, so a reply that is read would delay the call.
        self.reader.stop();
        let current = Arc::clone(&self.current);
        let started = thread::Builder::new()
            .name(String::from("creso-live"))
            .spawn(move || {
                let info = CallInfo {
                    call_id: call_id.clone(),
                    agent,
                    takes_sound,
                };
                info!(agent = %info.agent, "Live call started");
                let mut session = Session::new(info, caller, bridge, inputs, chat);
                match parts(&session.inputs) {
                    Ok(mut parts) => {
                        session.ear = parts.ear.take();
                        session.run(&received, &parts);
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

    /// Who speaks in calls and when a reply is read aloud, one of [`VOICES`], and how fast, in
    /// percent of the voice's own tempo. A name we do not know is the default. What is said at the
    /// moment keeps its voice; the speed also changes for sentences that have not begun yet.
    pub fn set_voice(&self, name: Option<&str>, percent: u16) {
        let known = VOICES.iter().copied().find(|voice| Some(*voice) == name);
        *self.voice.lock().unwrap_or_else(PoisonError::into_inner) = known;
        self.engine.tempo.set(percent);
    }

    pub(crate) fn voice(&self) -> &'static str {
        let chosen = *self.voice.lock().unwrap_or_else(PoisonError::into_inner);
        chosen
            .or_else(|| VOICES.first().copied())
            .unwrap_or_default()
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

/// What a call works with. Dropping it ends the voice after a while.
struct Parts {
    speaker: Box<dyn Speak>,
    /// Taken over by the session.
    ear: Option<Ear>,
}

/// A message whose way into the chat is not known yet.
struct Sending {
    text: String,
    answer: AnswerReceiver<Result<(), SendPromptError>>,
}

struct Session {
    call: Call,
    chat: Chat,
    is_found: bool,
    sending: Vec<Sending>,
    approvals: Vec<(bool, AnswerReceiver<Result<(), String>>)>,
    bridge: RemoteBridge,
    inputs: Sender<Input>,
    ear: Option<Ear>,
    /// The phone, while it is connected.
    phone: Option<PhoneSender<LiveFrame>>,
    /// Number of the newest connection.
    connection: u32,
    offline_since: Option<Instant>,
}

impl Session {
    fn new(
        info: CallInfo,
        caller: LiveCaller,
        bridge: RemoteBridge,
        inputs: Sender<Input>,
        chat: Chat,
    ) -> Self {
        let now = Instant::now();
        let language = Language::from_tag(&caller.start.language);
        let mut session = Self {
            call: Call::new(info, language, now),
            chat,
            is_found: false,
            sending: Vec::new(),
            approvals: Vec::new(),
            bridge,
            inputs,
            ear: None,
            phone: None,
            connection: 0,
            offline_since: None,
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
        loop {
            let now = Instant::now();
            if !self.follow_chat(now) {
                return;
            }
            self.check_sending(now);
            if !self.is_found && now.duration_since(started) > FIND_LIMIT {
                return self.fail(LiveProblem::Chat, String::from(CHAT_CLOSED));
            }
            if self
                .offline_since
                .is_some_and(|since| now.duration_since(since) > OFFLINE_LIMIT)
            {
                info!("Live call given up: the phone did not come back");
                return;
            }
            self.call.tick(now);
            self.act(parts);
            match received.recv_timeout(TICK) {
                Ok(input) => {
                    if !self.take(input) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Tells the call what happened in the chat. Returns `false` when the chat is gone.
    fn follow_chat(&mut self, now: Instant) -> bool {
        for event in self.chat.look(&self.bridge, now) {
            match event {
                ChatEvent::Gone if self.is_found => {
                    self.fail(LiveProblem::Chat, String::from(CHAT_CLOSED));
                    return false;
                }
                ChatEvent::Joined { .. } => self.is_found = true,
                _ => {}
            }
            self.call.chat(event, now);
        }
        true
    }

    /// Sends what the user said like a message typed on the phone.
    fn send_prompt(&mut self, text: String, now: Instant) {
        let (reply, answer) = Reply::new();
        let sent = self.bridge.send_command(RemoteCommand::SendPrompt {
            workspace_id: self.chat.workspace_id.clone(),
            chat_id: self.chat.id.clone(),
            prompt: text.clone(),
            images: Vec::new(),
            mentions: PromptMentions::default(),
            reply: Some(reply),
        });
        match sent {
            Ok(()) => self.sending.push(Sending { text, answer }),
            Err(message) => self.call.not_sent(&text, &message, now),
        }
    }

    fn check_sending(&mut self, now: Instant) {
        let call = &mut self.call;
        self.approvals.retain(|(accepted, answer)| {
            match answer.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Ok(Ok(())) => call.request_answered(*accepted),
                Ok(Err(_)) | Err(TryRecvError::Closed) => call.request_not_answered(),
            }
            false
        });
        self.sending.retain(|sending| {
            let problem = match sending.answer.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Ok(Ok(())) => return false,
                Ok(Err(problem)) => problem.message(),
                Err(TryRecvError::Closed) => String::from("The message did not reach the chat."),
            };
            warn!(%problem, "A message of a Live call was not sent");
            call.not_sent(&sending.text, &problem, now);
            false
        });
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
                LiveClientMessage::StopWork => self.call.stop_work(now),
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
                    Action::Prompt(text) => self.send_prompt(text, Instant::now()),
                    Action::Cancel => self.stop_work(),
                    Action::Answer { request, accepted } => {
                        if let Some(answer) = chat::answer(&self.bridge, &request, accepted) {
                            self.approvals.push((accepted, answer));
                        } else {
                            self.call.request_not_answered();
                        }
                    }
                }
            }
        }
    }

    fn stop_work(&self) {
        let stopped = self.bridge.send_command(RemoteCommand::CancelTurn {
            workspace_id: self.chat.workspace_id.clone(),
            chat_id: self.chat.id.clone(),
        });
        if let Err(message) = stopped {
            warn!(%message, "Could not stop the work of the chat in a Live call");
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
