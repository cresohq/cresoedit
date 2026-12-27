use std::cell::RefCell;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender as PhoneSender, bounded, unbounded};
use creso_remote::{
    LiveCaller, LiveClientMessage, LiveFrame, LiveProblem, LiveServerMessage, LiveSpeaker,
    LiveStart, LiveState,
};
use creso_speech::VoiceModelFiles;
use serde_json::json;

use super::agent::Agent;
use super::{AgentInput, Input, LiveCalls, Parts, Speak};
use crate::ear::{Ear, Recognize};
use crate::read_aloud::{Listener, ReadingEnd};
use crate::test_desk::{Desk, Failure, PROJECT, asks, chat};
use crate::tools::Tools;
use crate::voice::test_server::VoiceServer;
use crate::voice::{VoiceClient, VoiceEvent};

const WAIT: Duration = Duration::from_secs(10);

/// An agent that does what the prompt says, as `tool {arguments}`, and repeats everything else.
struct FakeAgent {
    tools: Arc<Tools>,
    inputs: Sender<Input>,
}

impl Agent for FakeAgent {
    fn prompt(&self, prompt: String) {
        let send = |input| {
            let _ = self.inputs.send(Input::Agent(input));
        };
        if prompt == "die" {
            return send(AgentInput::Gone(String::from("crashed")));
        }
        let said = match prompt.split_once(' ') {
            Some((tool, arguments)) if tool.starts_with("live_") => {
                send(AgentInput::Tool);
                let arguments = serde_json::from_str(arguments).unwrap_or_default();
                self.tools.call(tool, &arguments).text().to_owned()
            }
            _ => format!("You said {prompt}."),
        };
        send(AgentInput::Text(said));
        send(AgentInput::Done);
    }

    fn cancel(&self) {
        let _ = self.inputs.send(Input::Agent(AgentInput::Done));
    }
}

/// A voice that needs no time.
struct FakeVoice(Mutex<Sender<Input>>);

impl Speak for FakeVoice {
    fn say(&self, turn: u32, _: String, _: bool) {
        let inputs = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for event in [
            VoiceEvent::Sound {
                turn,
                pcm: vec![0; 480],
            },
            VoiceEvent::Spoken { turn },
        ] {
            let _ = inputs.send(Input::Voice(event));
        }
    }

    fn begin(&self, _: u32) {}
}

/// Understands the number of samples.
struct FakeEar;

impl Recognize for FakeEar {
    fn prepare(&self) {}

    fn recognize(&self, samples: &[i16]) -> Result<String, String> {
        Ok(format!("{} samples", samples.len()))
    }

    fn release(&self) {}
}

struct Phone {
    say: PhoneSender<LiveClientMessage>,
    heard: Receiver<LiveFrame>,
    /// The request the voice asked about last.
    asked: RefCell<Option<String>>,
}

impl Phone {
    /// A phone and the request it makes, for the call `call_id` or a new one.
    fn new(device: &str, call_id: Option<String>) -> (Self, LiveCaller) {
        let (say, incoming) = bounded(16);
        let (outgoing, heard) = unbounded();
        let caller = LiveCaller {
            device_id: device.to_owned(),
            start: LiveStart {
                call_id,
                ..LiveStart::default()
            },
            incoming,
            outgoing,
        };
        let asked = RefCell::default();
        (Self { say, heard, asked }, caller)
    }

    fn says(&self, text: &str) -> Result<(), Failure> {
        self.says_with(text, false)
    }

    fn says_with(&self, text: &str, recorded: bool) -> Result<(), Failure> {
        let (text, answers) = (text.to_owned(), self.asked.take());
        Ok(self.say.try_send(LiveClientMessage::Say {
            text,
            answers,
            recorded,
        })?)
    }

    /// Waits for a message `wanted` finds something in.
    fn wait<T>(
        &self,
        mut wanted: impl FnMut(&LiveServerMessage) -> Option<T>,
    ) -> Result<T, Failure> {
        let started = Instant::now();
        let mut last = None;
        while started.elapsed() < WAIT {
            match self.heard.try_recv() {
                Ok(LiveFrame::Message(message)) => {
                    if let LiveServerMessage::Asking { id } = &message {
                        self.asked.replace(Some(id.clone()));
                    }
                    if let Some(found) = wanted(&message) {
                        return Ok(found);
                    }
                    last = Some(message);
                }
                Ok(LiveFrame::Sound { .. }) => {}
                Err(async_channel::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(async_channel::TryRecvError::Closed) => return Err("the call ended".into()),
            }
        }
        Err(format!("nothing came after {last:?}").into())
    }

    fn wait_for_line(&self, from: LiveSpeaker, part: &str) -> Result<String, Failure> {
        self.wait(|message| match message {
            LiveServerMessage::Line { who, text, .. } if *who == from && text.contains(part) => {
                Some(text.clone())
            }
            _ => None,
        })
    }

    fn wait_until_listening(&self) -> Result<(), Failure> {
        self.wait(|message| match message {
            LiveServerMessage::State { state, .. } => {
                (*state == LiveState::Listening).then_some(())
            }
            _ => None,
        })
    }

    fn call_id(&self) -> Result<String, Failure> {
        self.wait(|message| match message {
            LiveServerMessage::Started { call_id, .. } => Some(call_id.clone()),
            _ => None,
        })
    }

    /// Waits until the call has closed the connection.
    fn wait_for_end(&self) -> Result<(), Failure> {
        self.wait(|message| (*message == LiveServerMessage::Ended).then_some(()))
    }
}

fn call(calls: &LiveCalls, desk: &Desk, caller: LiveCaller) {
    call_with(calls, desk, caller, vec![AgentInput::Ready]);
}

/// Starts a call whose agent reports `first` when it starts.
fn call_with(calls: &LiveCalls, desk: &Desk, caller: LiveCaller, first: Vec<AgentInput>) {
    let agent = String::from("Fake");
    calls.start_with(
        caller,
        desk.bridge.clone(),
        agent,
        true,
        move |inputs, bridge, _| {
            let watch = Arc::default();
            let asks = inputs.clone();
            let tools = Arc::new(Tools::new(
                bridge.clone(),
                Arc::clone(&watch),
                Vec::new,
                Box::new(move |request| {
                    let _ = asks.send(Input::Ask(Box::new(request)));
                }),
            ));
            let _ = inputs.send(Input::Voice(VoiceEvent::Ready));
            for input in first {
                let _ = inputs.send(Input::Agent(input));
            }
            Ok(Parts {
                agent: Box::new(FakeAgent {
                    tools,
                    inputs: inputs.clone(),
                }),
                speaker: Box::new(FakeVoice(Mutex::new(inputs.clone()))),
                ear: Ear::start(Box::new(FakeEar), inputs.clone()).ok(),
                watch,
            })
        },
    );
}

#[test]
fn a_call_goes_on_after_a_lost_connection() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let (phone, caller) = Phone::new("phone", None);
    assert!(calls.resume(caller.clone()).is_some());
    call(&calls, &desk, caller);
    let id = phone.call_id()?;
    phone.wait_until_listening()?;
    phone.says("hello")?;
    phone.wait_for_line(LiveSpeaker::Agent, "You said hello.")?;
    drop(phone);

    let (other, caller) = Phone::new("tablet", Some(id.clone()));
    assert!(
        calls.resume(caller).is_some(),
        "it is not the tablet's call"
    );
    assert!(calls.is_busy());
    drop(other);

    let (phone, caller) = Phone::new("phone", Some(id.clone()));
    assert!(calls.resume(caller).is_none());
    assert_eq!(phone.call_id()?, id);
    phone.wait_for_line(LiveSpeaker::You, "hello")?;
    phone.says("again")?;
    phone.wait_for_line(LiveSpeaker::Agent, "again")?;
    phone.say.try_send(LiveClientMessage::HangUp)?;
    phone.wait_for_end()?;
    while calls.is_busy() {
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

#[test]
fn the_computer_writes_down_what_the_phone_recorded() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    phone.wait_until_listening()?;
    let sound = || -> Result<(), Failure> {
        let message = LiveClientMessage::Sound(vec![0; 6]);
        Ok(phone.say.try_send(message)?)
    };
    sound()?;
    let quiet = LiveClientMessage::Hearing { active: false };
    phone.say.try_send(quiet)?;
    sound()?;
    sound()?;
    phone.says_with("six sandals", true)?;
    phone.wait_for_line(LiveSpeaker::You, "six sandals")?;
    phone.wait_for_line(LiveSpeaker::You, "6 samples")?;
    phone.wait_for_line(LiveSpeaker::Agent, "You said 6 samples.")?;
    phone.wait_until_listening()?;
    // The recognition of the phone used the microphone itself.
    sound()?;
    phone.says("hello")?;
    phone.wait_for_line(LiveSpeaker::Agent, "You said hello.")?;
    calls.stop();
    phone.wait_for_end()
}

#[test]
fn a_call_ends_when_its_agent_never_starts() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let (phone, caller) = Phone::new("phone", None);
    call_with(&calls, &desk, caller, Vec::new());
    let problem = phone.wait(|message| match message {
        LiveServerMessage::Failed { problem, .. } => Some(*problem),
        _ => None,
    })?;
    assert_eq!(problem, LiveProblem::Agent);
    phone.wait_for_end()
}

#[test]
fn an_agent_that_cannot_start_says_why() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let (phone, caller) = Phone::new("phone", None);
    let first = ["Sign in first.", "The agent stopped."].map(String::from);
    let [reason, end] = first;
    call_with(
        &calls,
        &desk,
        caller,
        vec![AgentInput::Failed(reason), AgentInput::Gone(end)],
    );
    let message = phone.wait(|message| match message {
        LiveServerMessage::Failed { message, .. } => Some(message.clone()),
        _ => None,
    })?;
    assert_eq!(message, "Sign in first.");
    phone.wait_for_end()
}

#[test]
fn a_new_call_of_the_same_phone_replaces_the_old_one() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let (old, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    old.wait_until_listening()?;
    let (new, caller) = Phone::new("phone", None);
    let caller = calls.resume(caller).ok_or("it wants a new call")?;
    assert!(!calls.is_busy());
    call(&calls, &desk, caller);
    old.wait_for_end()?;
    new.wait_until_listening()?;
    assert!(calls.is_busy(), "the end of the old call left the new one");
    calls.stop();
    new.wait_for_end()
}

#[test]
fn the_agent_hands_out_work_and_the_user_answers_by_voice() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    // New chats use the agent of the newest one.
    desk.set_chats(vec![chat("old", "idle", &[])?])?;
    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    phone.wait_until_listening()?;
    let start = json!({ "project_id": PROJECT, "message": "Fix it" });
    phone.says(&format!("live_start_chat {start}"))?;
    phone.wait_for_line(LiveSpeaker::Agent, "new-1")?;

    let running = chat("new-1", "waiting_for_approval", &[("User", "Fix it")])?;
    desk.set_chats(vec![asks(running, "cargo test")?])?;
    phone.wait_for_line(LiveSpeaker::Host, "cargo test")?;
    phone.wait_until_listening()?;
    phone.says("Yes, please")?;
    phone.wait_for_line(LiveSpeaker::Host, "allowed")?;
    let messages = [("User", "Fix it"), ("Assistant", "All fixed")];
    desk.set_chats(vec![chat("new-1", "idle", &messages)?])?;
    phone.wait_for_line(LiveSpeaker::Agent, "All fixed")?;
    assert_eq!(
        desk.commands(),
        ["create Codex: Fix it", "respond new-1: yes"]
    );
    calls.stop();
    Ok(())
}

#[test]
fn a_refused_project_change_does_not_end_the_call() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    phone.wait_until_listening()?;
    phone.says(r#"live_create_project {"name":"weather"}"#)?;
    phone.wait_for_line(LiveSpeaker::Agent, "Not allowed.")?;
    phone.says("hello")?;
    phone.wait_for_line(LiveSpeaker::Agent, "hello")?;
    calls.stop();
    Ok(())
}

#[test]
fn an_agent_that_dies_ends_the_call_with_a_reason() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    phone.wait_until_listening()?;
    phone.says("die")?;
    let problem = phone.wait(|message| match message {
        LiveServerMessage::Failed { problem, .. } => Some(*problem),
        _ => None,
    })?;
    assert_eq!(problem, LiveProblem::Agent);
    phone.wait_for_end()
}

#[test]
fn a_conversation_is_kept_and_goes_on_in_a_later_call() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let store = desk.bridge.live_conversations();
    let hang_up = |phone: &Phone| -> Result<(), Failure> {
        phone.say.try_send(LiveClientMessage::HangUp)?;
        phone.wait_for_end()?;
        while calls.is_busy() {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    };
    let (silent, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    silent.wait_until_listening()?;
    hang_up(&silent)?;
    assert!(store.list().conversations.is_empty(), "nothing was said");

    for said in ["shop", "blog"] {
        let (phone, caller) = Phone::new("phone", None);
        call(&calls, &desk, caller);
        phone.wait_until_listening()?;
        phone.says(said)?;
        phone.wait_for_line(LiveSpeaker::Agent, said)?;
        hang_up(&phone)?;
    }
    let list = store.list().conversations;
    assert_eq!(list.len(), 2);
    let shop = list.iter().find(|one| one.title == "shop");
    let shop = shop.ok_or("not saved")?.id.clone();

    let (phone, mut caller) = Phone::new("phone", None);
    caller.start.conversation_id = Some(shop.clone());
    call(&calls, &desk, caller);
    phone.wait_for_line(LiveSpeaker::Agent, "You said shop.")?;
    phone.wait_until_listening()?;
    phone.says("more")?;
    phone.wait_for_line(LiveSpeaker::Agent, "You said more.")?;
    hang_up(&phone)?;
    assert_eq!(store.list().conversations.len(), 2);
    let texts: Vec<String> = store
        .load(&shop)
        .ok_or("gone")?
        .lines
        .into_iter()
        .map(|line| line.text)
        .collect();
    assert!(texts.concat().contains("shop") && texts.concat().ends_with("You said more."));
    Ok(())
}

#[test]
fn a_call_that_replaces_another_one_continues_its_conversation() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let (old, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    let conversation = old.wait(|message| match message {
        LiveServerMessage::Started {
            conversation_id, ..
        } => Some(conversation_id.clone()),
        _ => None,
    })?;
    old.wait_until_listening()?;
    old.says("shop")?;
    old.wait_for_line(LiveSpeaker::Agent, "You said shop.")?;
    let (new, mut caller) = Phone::new("phone", None);
    caller.start.conversation_id = Some(conversation);
    let caller = calls.resume(caller).ok_or("it wants a new call")?;
    call(&calls, &desk, caller);
    new.wait_for_line(LiveSpeaker::Agent, "You said shop.")?;
    calls.stop();
    new.wait_for_end()
}

/// Reports how reading a reply ended.
struct Reader(std::sync::mpsc::Sender<ReadingEnd>);

impl Listener for Reader {
    fn sound(&mut self, _: Vec<u8>) -> Result<(), String> {
        Ok(())
    }

    fn ended(self: Box<Self>, end: ReadingEnd) {
        let _ = self.0.send(end);
    }
}

#[test]
fn a_call_comes_before_reading_a_reply() -> Result<(), Failure> {
    let desk = Desk::new()?;
    let calls = LiveCalls::default();
    let server = VoiceServer::start("me", 960_000)?;
    let client = VoiceClient::new(server.port, String::from("me"));
    let (ends, ended) = std::sync::mpsc::channel();
    let reader = Box::new(Reader(ends.clone()));
    calls
        .reader
        .start("This is a reply.", move || Ok(client), reader);
    assert!(calls.reader.is_reading());

    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    assert_eq!(ended.recv_timeout(WAIT)?, ReadingEnd::Stopped);

    let files = VoiceModelFiles {
        talker: "none".into(),
        codec: "none".into(),
    };
    let reader = Box::new(Reader(ends));
    calls.read_aloud("This is a reply.", "none".into(), files, reader);
    assert_eq!(ended.recv_timeout(WAIT)?, ReadingEnd::InCall);
    calls.end_call();
    phone.wait_for_end()
}
