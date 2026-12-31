use std::cell::RefCell;
use std::sync::mpsc::Sender;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender as PhoneSender, bounded, unbounded};
use creso_remote::{
    LiveCaller, LiveClientMessage, LiveFrame, LiveProblem, LiveServerMessage, LiveSpeaker,
    LiveStart, LiveState,
};
use creso_speech::VoiceModelFiles;

use super::{Input, LiveCalls, Parts, Speak};
use crate::ear::{Ear, Recognize};
use crate::read_aloud::{Listener, ReadingEnd};
use crate::test_desk::{Desk, Failure, PROJECT, asks, chat, uses};
use crate::voice::test_server::VoiceServer;
use crate::voice::{VoiceClient, VoiceEvent};

const WAIT: Duration = Duration::from_secs(60);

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
                workspace_id: Some(PROJECT.to_owned()),
                chat_id: Some(String::from("a")),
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

    fn problem(&self) -> Result<(LiveProblem, String), Failure> {
        self.wait(|message| match message {
            LiveServerMessage::Failed { problem, message } => Some((*problem, message.clone())),
            _ => None,
        })
    }

    fn hang_up(&self, calls: &LiveCalls) -> Result<(), Failure> {
        self.say.try_send(LiveClientMessage::HangUp)?;
        self.wait_for_end()?;
        while calls.is_busy() {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    /// Waits until the call has closed the connection.
    fn wait_for_end(&self) -> Result<(), Failure> {
        self.wait(|message| (*message == LiveServerMessage::Ended).then_some(()))
    }
}

/// Starts a call. Its voice is ready at once.
fn call(calls: &LiveCalls, desk: &Desk, caller: LiveCaller) {
    calls.start_with(caller, desk.bridge.clone(), true, move |inputs| {
        let _ = inputs.send(Input::Voice(VoiceEvent::Ready));
        Ok(Parts {
            speaker: Box::new(FakeVoice(Mutex::new(inputs.clone()))),
            ear: Ear::start(Box::new(FakeEar), inputs.clone()).ok(),
        })
    });
}

type Messages<'a> = &'a [(&'a str, &'a str)];

/// The only chat of the desktop, called "a".
fn set(desk: &Desk, state: &str, messages: Messages<'_>) -> Result<(), Failure> {
    desk.set_chats(&[chat("a", state, messages)?])
}

fn wait_for_command(desk: &Desk, command: &str) -> Result<(), Failure> {
    let started = Instant::now();
    while !desk.commands().iter().any(|done| done == command) {
        if started.elapsed() > WAIT {
            return Err(format!("{command} is not in {:?}", desk.commands()).into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

#[test]
fn what_is_said_becomes_a_message_of_the_chat() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let before = [("User", "Hi"), ("Assistant", "Hello")];
    set(&desk, "idle", &before)?;
    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    phone.wait_until_listening()?;
    phone.says("Fix it")?;
    wait_for_command(&desk, "send a: Fix it")?;
    let asked = [before.as_slice(), &[("User", "Fix it")]].concat();
    set(&desk, "working", &asked)?;
    let replied = [asked.as_slice(), &[("Assistant", "I fixed it.")]].concat();
    set(&desk, "idle", &replied)?;
    phone.wait_for_line(LiveSpeaker::Agent, "I fixed it.")?;

    // Typed in between.
    let typed = [("User", "Thanks"), ("Assistant", "You are welcome.")];
    set(&desk, "idle", &[replied.as_slice(), &typed].concat())?;
    phone.wait_for_line(LiveSpeaker::You, "Thanks")?;
    phone.wait_for_line(LiveSpeaker::Agent, "You are welcome.")?;
    phone.hang_up(&calls)?;
    assert_eq!(desk.commands(), ["send a: Fix it"]);
    Ok(())
}

#[test]
fn a_call_goes_on_after_a_lost_connection_and_so_does_the_work() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    set(&desk, "idle", &[])?;
    let (phone, caller) = Phone::new("phone", None);
    assert!(calls.resume(caller.clone()).is_some());
    call(&calls, &desk, caller);
    let id = phone.call_id()?;
    phone.wait_until_listening()?;
    phone.says("Fix it")?;
    wait_for_command(&desk, "send a: Fix it")?;
    set(&desk, "working", &[("User", "Fix it")])?;
    drop(phone);

    let (other, caller) = Phone::new("tablet", Some(id.clone()));
    assert!(
        calls.resume(caller).is_some(),
        "it is not the tablet's call"
    );
    assert!(calls.is_busy());
    drop(other);

    let (wrong, mut caller) = Phone::new("phone", Some(id.clone()));
    caller.start.chat_id = Some(String::from("b"));
    assert!(calls.resume(caller).is_none());
    assert_eq!(wrong.problem()?.0, LiveProblem::Chat);

    let done = [("User", "Fix it"), ("Assistant", "All fixed.")];
    set(&desk, "idle", &done)?;
    let (phone, caller) = Phone::new("phone", Some(id.clone()));
    assert!(calls.resume(caller).is_none());
    assert_eq!(phone.call_id()?, id);
    phone.wait_for_line(LiveSpeaker::You, "Fix it")?;
    phone.wait_for_line(LiveSpeaker::Agent, "All fixed.")?;
    phone.hang_up(&calls)?;
    assert_eq!(desk.commands(), ["send a: Fix it"], "nothing is stopped");
    Ok(())
}

#[test]
fn hanging_up_and_interrupting_leave_the_work_alone() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let working = chat("a", "working", &[("User", "Fix it"), ("Assistant", "Now")])?;
    desk.set_chats(&[uses(working, &["Edit"])?])?;
    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    phone.wait_for_line(LiveSpeaker::Host, "still working")?;
    phone.say.try_send(LiveClientMessage::Interrupt)?;
    phone.wait_until_listening()?;
    phone.hang_up(&calls)?;
    assert!(desk.commands().is_empty(), "{:?}", desk.commands());

    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    phone.wait_for_line(LiveSpeaker::Host, "still working")?;
    phone.say.try_send(LiveClientMessage::StopWork)?;
    wait_for_command(&desk, "cancel a")?;
    calls.stop();
    Ok(())
}

#[test]
fn a_message_that_does_not_reach_the_chat_is_reported() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    set(&desk, "idle", &[])?;
    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    phone.wait_until_listening()?;
    phone.says("refuse this")?;
    phone.wait_for_line(LiveSpeaker::Host, "no longer open")?;
    phone.wait_until_listening()?;
    calls.stop();
    Ok(())
}

#[test]
fn the_computer_writes_down_what_the_phone_recorded() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    set(&desk, "idle", &[])?;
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
    wait_for_command(&desk, "send a: 6 samples")?;
    // The recognition of the phone used the microphone itself.
    sound()?;
    phone.says("hello")?;
    wait_for_command(&desk, "send a: hello")?;
    calls.stop();
    phone.wait_for_end()
}

#[test]
fn a_call_needs_an_open_chat() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    assert_eq!(phone.problem()?.0, LiveProblem::Chat);
    phone.wait_for_end()?;

    // Apps up to 1.1.0 name no chat.
    let (phone, mut caller) = Phone::new("phone", None);
    caller.start.chat_id = None;
    assert!(calls.resume(caller).is_none());
    let (problem, message) = phone.problem()?;
    assert_eq!(problem, LiveProblem::Agent, "they know this one");
    assert!(message.contains("Update the phone app"), "{message}");
    phone.wait_for_end()?;

    // It is archived during the call.
    set(&desk, "idle", &[])?;
    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    phone.wait_until_listening()?;
    desk.set_chats(&[])?;
    assert_eq!(phone.problem()?.0, LiveProblem::Chat);
    phone.wait_for_end()
}

#[test]
fn a_new_call_of_the_same_phone_replaces_the_old_one() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    set(&desk, "idle", &[])?;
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
fn the_chat_asks_and_the_user_answers_by_voice() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let messages = [("User", "Test it")];
    let asking = chat("a", "waiting_for_approval", &messages)?;
    // Another chat that waits is not the business of this call.
    let other = asks(chat("b", "waiting_for_approval", &[])?, "cargo build")?;
    desk.set_chats(&[asks(asking, "cargo test")?, other])?;
    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    phone.wait_for_line(LiveSpeaker::Host, "cargo test")?;
    phone.wait_until_listening()?;
    phone.says("Yes, please")?;
    phone.wait_for_line(LiveSpeaker::Host, "allowed")?;
    let done = [("User", "Test it"), ("Assistant", "All green.")];
    set(&desk, "idle", &done)?;
    phone.wait_for_line(LiveSpeaker::Agent, "All green.")?;
    calls.stop();
    assert_eq!(desk.commands(), ["respond a: yes"]);
    Ok(())
}

#[test]
fn the_voice_waits_for_the_manager_to_accept_an_answer() -> Result<(), Failure> {
    let (desk, calls) = (Desk::new()?, LiveCalls::default());
    let mut asking = asks(chat("a", "waiting_for_approval", &[])?, "cargo test")?;
    asking
        .pending_permission
        .as_mut()
        .ok_or("no permission")?
        .request_id = "expired".into();
    desk.set_chats(&[asking])?;
    let (phone, caller) = Phone::new("phone", None);
    call(&calls, &desk, caller);
    phone.wait_for_line(LiveSpeaker::Host, "cargo test")?;
    phone.wait_until_listening()?;
    phone.says("Yes")?;
    phone.wait_for_line(LiveSpeaker::Host, "Please look at your phone")?;
    calls.stop();
    Ok(())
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
    set(&desk, "idle", &[])?;
    let calls = LiveCalls::default();
    let server = VoiceServer::start("me", 960_000)?;
    let client = VoiceClient::new(server.port, String::from("me"));
    let (ends, ended) = std::sync::mpsc::channel();
    let reader = Box::new(Reader(ends.clone()));
    calls.reader.start(
        ("This is a reply.", "serena"),
        0,
        move || Ok(client),
        reader,
    );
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

#[test]
fn calls_and_reading_share_the_chosen_voice() {
    let calls = LiveCalls::default();
    assert_eq!(calls.voice(), "serena");
    calls.set_voice(Some("ryan"), 100);
    assert_eq!(calls.voice(), "ryan");
    calls.set_voice(Some("nobody"), 100);
    assert_eq!(calls.voice(), "serena", "an unknown name is the default");
}
