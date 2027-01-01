//! The connection against a real Remote Companion. What the other chat manager would say comes
//! from the test.

use std::error::Error;
use std::time::Duration;

use async_channel::Receiver;
use creso_remote::{
    ComputerCaller, RemoteBridge, RemoteCommand, RemoteServerConfig, RemoteServerHandle,
};

use super::super::{Address, PairError, PairingLink, Token, Visitor, pair, sign_out};
use super::{ComputerEvent, ComputerLine, ComputerState, connect};
use crate::protocol::{
    Answer, Batch, ChatAction, Command, Enters, FromComputer, Outcome, Reply, SpokenVersion,
    ToComputer, ToLogic, Welcome,
};
use crate::words::ChatError;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const SOON: Duration = Duration::from_secs(20);

fn laptop() -> Visitor {
    Visitor {
        label: "Laptop".into(),
        id: None,
    }
}

/// Waits for the next one, but not for ever.
fn next<T: Send + 'static>(from: &Receiver<T>) -> TestResult<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    let next = runtime.block_on(async { tokio::time::timeout(SOON, from.recv()).await });
    Ok(next??)
}

/// Another computer with a Remote Companion.
struct Other {
    bridge: RemoteBridge,
    server: Option<RemoteServerHandle>,
    port: u16,
    _folder: tempfile::TempDir,
}

/// The side of the other computer in one connection.
struct Side {
    caller: ComputerCaller,
    enters: Enters,
}

impl Other {
    fn new() -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let bridge = RemoteBridge::new(folder.path().join("devices.json"), true);
        let mut other = Self {
            bridge,
            server: None,
            port: 0,
            _folder: folder,
        };
        other.start()?;
        Ok(other)
    }

    fn start(&mut self) -> TestResult {
        let config = RemoteServerConfig {
            bind_addr: "127.0.0.1".into(),
            port: self.port,
            public_url: None,
            smart_relay: None,
        };
        let server = RemoteServerHandle::start(&config, self.bridge.clone())?;
        self.port = server.bound_addr().port();
        self.server = Some(server);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(server) = self.server.take() {
            server.stop();
        }
    }

    fn address(&self) -> TestResult<Address> {
        Ok(PairingLink::read(&format!("127.0.0.1:{}", self.port))?.address)
    }

    fn paired(&self) -> TestResult<Token> {
        let code = self.bridge.start_pairing()?.code;
        Ok(pair(&self.address()?, &code, &laptop())?.token)
    }

    fn connect(&self, token: Token) -> TestResult<(ComputerLine, Receiver<ComputerEvent>)> {
        Ok(connect("a1", self.address()?, token)?)
    }

    /// Waits until the computer connects and says who it is.
    fn side(&self) -> TestResult<Side> {
        let RemoteCommand::OpenComputer(caller) = next(&self.bridge.command_receiver())? else {
            return Err("something else than a computer".into());
        };
        let FromComputer::Enter(enters) = serde_json::from_str(&next(&caller.incoming)?)? else {
            return Err("no greeting".into());
        };
        Ok(Side { caller, enters })
    }
}

impl Side {
    fn welcome(&self, heard: Option<u64>, done: Vec<u64>) -> TestResult {
        self.say(&ToComputer::Welcome(Welcome {
            version: SpokenVersion::own(),
            heard,
            done,
        }))
    }

    fn say(&self, message: &ToComputer) -> TestResult {
        let text = serde_json::to_string(message)?;
        Ok(self.caller.outgoing.send_blocking(text)?)
    }

    /// The number and the request that arrive next.
    fn request(&self) -> TestResult<(u64, u64)> {
        match serde_json::from_str(&next(&self.caller.incoming)?)? {
            FromComputer::Says {
                n,
                says: ToLogic::Request { number, .. },
            } => Ok((n, number)),
            other => Err(format!("{other:?}").into()),
        }
    }

    fn answer(&self, batch: u64, request: u64) -> TestResult {
        self.say(&ToComputer::Changes(Batch {
            number: batch,
            first: batch == 1,
            changes: Vec::new(),
            replies: vec![Reply {
                request,
                outcome: Outcome::from(Ok(Answer::Nothing)),
            }],
        }))
    }
}

fn request(number: u64) -> ToLogic {
    ToLogic::Request {
        number,
        command: Command::RefreshCredits,
    }
}

/// The next state, and what was settled before it.
fn state(events: &Receiver<ComputerEvent>) -> TestResult<(ComputerState, Vec<Settled>)> {
    let mut settled = Vec::new();
    loop {
        match next(events)? {
            ComputerEvent::State(state) => return Ok((state, settled)),
            ComputerEvent::Settled(requests) => settled.extend(requests),
            ComputerEvent::Said(_)
            | ComputerEvent::Path(_)
            | ComputerEvent::Renewed(_)
            | ComputerEvent::Ended => {}
        }
    }
}

type Settled = (u64, Result<(), ChatError>);

fn settled(events: &Receiver<ComputerEvent>) -> TestResult<Vec<Settled>> {
    loop {
        if let ComputerEvent::Settled(requests) = next(events)? {
            return Ok(requests);
        }
    }
}

#[test]
fn pairing_works_once_and_the_other_side_can_end_it() -> TestResult {
    let mut other = Other::new()?;
    let address = other.address()?;
    let code = other.bridge.start_pairing()?.code;
    assert_eq!(
        pair(&address, "0000-0000", &laptop()),
        Err(PairError::WrongCode)
    );
    let token = pair(&address, &code, &laptop())?.token;
    assert!(!format!("{token:?}").contains(&token.expose()));
    assert_eq!(pair(&address, &code, &laptop()), Err(PairError::WrongCode));
    let devices = other.bridge.list_devices();
    let [device] = devices.as_slice() else {
        return Err(format!("{devices:?}").into());
    };
    assert_eq!(device.label, "Laptop");

    let (_line, events) = other.connect(token.clone())?;
    assert_eq!(state(&events)?.0, ComputerState::Connecting);
    let side = other.side()?;
    side.welcome(None, Vec::new())?;
    assert_eq!(state(&events)?.0, ComputerState::Connected);
    assert!(other.bridge.revoke_device(&device.id)?);
    assert_eq!(state(&events)?.0, ComputerState::Revoked);
    assert!(matches!(next(&events)?, ComputerEvent::Ended));
    assert!(next(&events).is_err(), "nothing is tried any more");

    // A token that ended earlier.
    let (_line, events) = other.connect(token)?;
    assert_eq!(state(&events)?.0, ComputerState::Connecting);
    assert_eq!(state(&events)?.0, ComputerState::Revoked);
    assert!(matches!(next(&events)?, ComputerEvent::Ended));

    // One that it never knew: another computer may have the address now.
    let (_line, events) = other.connect(Token::new("unknown").ok_or("no token")?)?;
    assert_eq!(state(&events)?.0, ComputerState::Connecting);
    assert_eq!(state(&events)?.0, ComputerState::Revoked);
    assert!(next(&events).is_err());

    // Removing the computer here signs it out there.
    let token = other.paired()?;
    assert!(sign_out(&address, &token));
    assert_eq!(other.bridge.list_devices().len(), 0);
    other.stop();
    assert!(!sign_out(&address, &token));
    assert!(matches!(
        pair(&address, "1", &laptop()),
        Err(PairError::NotReachable(_))
    ));
    Ok(())
}

/// The next `count` requests that are answered.
fn answered(events: &Receiver<ComputerEvent>, count: usize) -> TestResult<Vec<u64>> {
    let mut answers = Vec::new();
    while answers.len() < count {
        match next(events)? {
            ComputerEvent::Said(batch) => {
                answers.extend(batch.replies.into_iter().map(|reply| reply.request));
            }
            ComputerEvent::Settled(settled) => return Err(format!("{settled:?}").into()),
            ComputerEvent::State(_)
            | ComputerEvent::Path(_)
            | ComputerEvent::Renewed(_)
            | ComputerEvent::Ended => {}
        }
    }
    Ok(answers)
}

#[test]
fn what_did_not_arrive_is_sent_again_once() -> TestResult {
    let mut other = Other::new()?;
    let (line, events) = other.connect(other.paired()?)?;
    // Said before there is a connection: it waits.
    line.say(request(1));
    let side = other.side()?;
    assert!(side.enters.unanswered.is_empty(), "it was not sent");
    side.welcome(None, Vec::new())?;
    let first = side.request()?;
    assert_eq!(first.1, 1);
    side.answer(1, 1)?;
    // Otherwise the end of the connection may overtake it.
    let mut answers = answered(&events, 1)?;
    line.say(request(2));
    line.say(request(3));
    let (second, third) = (side.request()?, side.request()?);
    assert_eq!((second.1, third.1), (2, 3));
    drop(side);
    other.stop();
    other.start()?;

    // The other side names the second as the last one it has.
    line.try_now();
    let side = other.side()?;
    assert_eq!(side.enters.got, 1);
    assert_eq!(side.enters.unanswered, [2, 3]);
    side.welcome(Some(second.0), Vec::new())?;
    assert_eq!(side.request()?, third, "with the number it had");
    side.answer(2, 2)?;
    side.answer(3, 3)?;
    answers.extend(answered(&events, 2)?);
    assert_eq!(answers, [1, 2, 3]);
    drop(line);
    let goodbye = serde_json::from_str::<FromComputer>(&next(&side.caller.incoming)?)?;
    assert_eq!(goodbye, FromComputer::Leaves);
    Ok(())
}

#[test]
fn a_computer_that_starts_anew_settles_what_was_on_its_way() -> TestResult {
    let mut other = Other::new()?;
    let (line, events) = other.connect(other.paired()?)?;
    let side = other.side()?;
    side.welcome(None, Vec::new())?;
    line.say(request(1));
    line.say(request(2));
    side.request()?;
    side.request()?;
    drop(side);
    other.stop();
    other.start()?;
    let side = other.side()?;
    side.welcome(None, vec![1])?;
    assert_eq!(
        settled(&events)?,
        [(1, Ok(())), (2, Err(ChatError::ComputerLost))]
    );
    assert_eq!(state(&events)?.0, ComputerState::Connected);
    Ok(())
}

#[test]
fn while_nothing_answers_requests_come_back_at_once() -> TestResult {
    let mut other = Other::new()?;
    let token = other.paired()?;
    other.stop();
    let (line, events) = other.connect(token)?;
    line.say(request(1));
    assert_eq!(state(&events)?.0, ComputerState::Connecting);
    assert!(matches!(state(&events)?.0, ComputerState::NotReachable(_)));
    let refused = Err(ChatError::ComputerNotReachable);
    assert_eq!(settled(&events)?, [(1, refused.clone())]);
    // The other computer waits for the end of an edit, so it hears of that later.
    line.say(ToLogic::Request {
        number: 7,
        command: Command::Chat {
            project: "computer://a1//p".into(),
            chat_id: "c".into(),
            action: ChatAction::HoldQueued {
                viewer: 1,
                id: None,
            },
        },
    });
    line.say(request(2));
    assert_eq!(settled(&events)?, [(2, refused)]);

    other.start()?;
    line.try_now();
    let side = other.side()?;
    side.welcome(None, Vec::new())?;
    line.say(request(3));
    assert_eq!(side.request()?.1, 7);
    assert_eq!(side.request()?.1, 3, "nothing of the others");
    Ok(())
}

/// A request with a lot of text.
fn long(number: u64, bytes: usize) -> ToLogic {
    ToLogic::Request {
        number,
        command: Command::Chat {
            project: "computer://a1//p".into(),
            chat_id: "c".into(),
            action: ChatAction::Rename {
                title: "x".repeat(bytes),
            },
        },
    }
}

#[test]
fn a_message_that_is_too_long_is_refused_and_the_connection_stays() -> TestResult {
    let other = Other::new()?;
    let (line, events) = other.connect(other.paired()?)?;
    let side = other.side()?;
    side.welcome(None, Vec::new())?;
    line.say(long(1, creso_remote::MOST_COMPUTER_BYTES));
    assert_eq!(settled(&events)?, [(1, Err(ChatError::TooLarge))]);
    line.say(request(2));
    assert_eq!(side.request()?.1, 2);
    Ok(())
}

#[test]
fn both_sides_can_send_a_lot_at_the_same_time() -> TestResult {
    let other = Other::new()?;
    let (line, events) = other.connect(other.paired()?)?;
    let side = other.side()?;
    side.welcome(None, Vec::new())?;
    assert_eq!(state(&events)?.0, ComputerState::Connecting);
    assert_eq!(state(&events)?.0, ComputerState::Connected);
    let bytes = 40 * 1024 * 1024;
    line.say(long(1, bytes));
    side.say(&ToComputer::Changes(Batch {
        number: 1,
        first: true,
        changes: Vec::new(),
        replies: vec![Reply {
            request: 9,
            outcome: Outcome::from(Err(ChatError::Message("x".repeat(bytes)))),
        }],
    }))?;
    assert!(matches!(next(&events)?, ComputerEvent::Said(_)));
    assert_eq!(side.request()?.1, 1);
    Ok(())
}

#[test]
fn another_version_is_named_as_the_one_to_update() -> TestResult {
    let answers = [
        (
            r#"{"welcome":{"protocol":99,"release":"9.0.0","new":1}}"#,
            true,
            Some("9.0.0"),
        ),
        (
            r#"{"welcome":{"protocol":0,"release":"4.7.0"}}"#,
            false,
            Some("4.7.0"),
        ),
        ("something else", false, None),
    ];
    for (answer, this, release) in answers {
        let other = Other::new()?;
        let (_line, events) = other.connect(other.paired()?)?;
        let side = other.side()?;
        side.caller.outgoing.try_send(answer.to_owned())?;
        assert_eq!(state(&events)?.0, ComputerState::Connecting);
        let expected = ComputerState::NeedsUpdate {
            this,
            release: release.map(str::to_owned),
        };
        assert_eq!(state(&events)?.0, expected, "{answer}");
    }
    Ok(())
}
