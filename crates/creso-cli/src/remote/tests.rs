//! What the terminal says, with a manager that answers at once and as told.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use creso_chats_client::connection::{LineEnd, LineEvent};
use creso_chats_client::protocol::{
    Answer, Batch, Change, Command, EditorState, Env, FromLogic, Outcome, Reply, ToLogic,
};
use creso_remote::PairedDeviceInfo;

use super::*;
use crate::link::{LinkEvent, LinkMessage, Speaks};

/// What the manager does when it is asked for something.
type Behaves = fn(&PhoneCommand) -> Vec<Does>;

enum Does {
    Tells(PhoneStatus),
    /// It answers, or refuses.
    Answers(Result<(), &'static str>),
    Ends(LineEnd),
    /// The user presses Ctrl+C.
    Signal,
}

struct Manager {
    attempt: u64,
    behaves: Behaves,
    happens: mpsc::Sender<Happened>,
    batch: Mutex<u64>,
    asked: Arc<Mutex<Vec<PhoneCommand>>>,
}

impl Manager {
    fn event(&self, event: LinkEvent) {
        let attempt = self.attempt;
        let message = Happened::Link(Box::new(LinkMessage { attempt, event }));
        let _ = self.happens.send(message);
    }

    fn batch(&self, changes: Vec<Change>, replies: Vec<Reply>) {
        let mut number = self.batch.lock().unwrap_or_else(PoisonError::into_inner);
        *number += 1;
        let batch = Batch {
            number: *number,
            first: *number == 1,
            changes,
            replies,
        };
        let said = FromLogic::Changes(batch);
        self.event(LinkEvent::Event(LineEvent::Said(said)));
    }
}

impl Speaks for Manager {
    fn say(&self, message: ToLogic) {
        let ToLogic::Request {
            number,
            command: Command::Phone(command),
        } = message
        else {
            return;
        };
        for does in (self.behaves)(&command) {
            match does {
                Does::Tells(status) => self.batch(vec![Change::Phone(status)], Vec::new()),
                Does::Answers(result) => {
                    let outcome = match result {
                        Ok(()) => Outcome::Done(Answer::Nothing),
                        Err(why) => Outcome::Failed(why.into()),
                    };
                    let request = number;
                    self.batch(Vec::new(), vec![Reply { request, outcome }]);
                }
                Does::Ends(end) => self.event(LinkEvent::Event(LineEvent::Ended(end))),
                Does::Signal => {
                    let _ = self.happens.send(Happened::Signal);
                }
            }
        }
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        asked.push(command);
    }

    fn change_now(&self) {}
}

impl Drop for Manager {
    fn drop(&mut self) {
        self.event(LinkEvent::Closed);
    }
}

struct Ran {
    result: Result<(), String>,
    output: String,
    asked: Vec<PhoneCommand>,
}

/// Runs `command`; each connection finds the next of `managers`.
fn run(command: &RemoteCommand, remote: RemoteAccessConfig, managers: &[Behaves]) -> Ran {
    run_where(true, command, remote, managers)
}

/// [`run`] where the manager goes on without a program, or not.
fn run_where(
    goes_on_alone: bool,
    command: &RemoteCommand,
    remote: RemoteAccessConfig,
    managers: &[Behaves],
) -> Ran {
    let settings = || {
        Ok(RemoteAccessConfig {
            allow_approvals: false,
            ..on()
        })
    };
    run_reading(Box::new(settings), goes_on_alone, command, remote, managers)
}

/// [`run_where`] with what the settings file says each time it is read again.
fn run_reading(
    read_settings: Box<dyn FnMut() -> Result<RemoteAccessConfig, String>>,
    goes_on_alone: bool,
    command: &RemoteCommand,
    remote: RemoteAccessConfig,
    managers: &[Behaves],
) -> Ran {
    let (tx, rx) = mpsc::channel();
    let asked: Arc<Mutex<Vec<PhoneCommand>>> = Arc::default();
    let heard = Arc::clone(&asked);
    let mut managers: VecDeque<Behaves> = managers.iter().copied().collect();
    let connect: Connect = Box::new(move |attempt| {
        let behaves = managers.pop_front().ok_or(io::ErrorKind::NotFound)?;
        let manager = Manager {
            attempt,
            behaves,
            happens: tx.clone(),
            batch: Mutex::default(),
            asked: Arc::clone(&heard),
        };
        let line = LinkEvent::Line(Box::new(manager), Env::default());
        let _ = tx.send(Happened::Link(Box::new(LinkMessage {
            attempt,
            event: line,
        })));
        let up = LinkEvent::Event(LineEvent::Connected);
        let _ = tx.send(Happened::Link(Box::new(LinkMessage { attempt, event: up })));
        Ok(())
    });
    let mut out = Vec::new();
    let mut notice = |_: &str| {};
    let mut line = Line::new(rx, connect, EditorState::default(), &mut notice);
    let mut desk = Desk {
        remote,
        read_settings,
        projects: vec!["/work/shop".into()],
        out: &mut out,
        screen: || None,
        find_firewall: |port| Some(LinuxFirewallHint::ufw(port, FirewallPortStatus::Blocked)),
        own_code: None,
        goes_on_alone,
        is_paired: false,
        starts_within: Duration::from_millis(50),
        readable_within: Duration::from_millis(600),
    };
    let result = desk.carry_out(command, &mut line);
    drop(line);
    let asked = std::mem::take(&mut *asked.lock().unwrap_or_else(PoisonError::into_inner));
    Ran {
        result,
        output: String::from_utf8_lossy(&out).into_owned(),
        asked,
    }
}

fn on() -> RemoteAccessConfig {
    RemoteAccessConfig {
        enabled: true,
        stay_reachable: true,
        ..RemoteAccessConfig::default()
    }
}

fn status(server: RemoteServerStatus) -> PhoneStatus {
    PhoneStatus {
        server,
        ..PhoneStatus::none()
    }
}

fn running() -> PhoneStatus {
    status(RemoteServerStatus::Running {
        bound_addr: "0.0.0.0:4789".into(),
        access_url: "http://10.0.0.7:4789".into(),
        connected_clients: 0,
    })
}

fn with_code(code: &str) -> PhoneStatus {
    PhoneStatus {
        pairing: Some(PhonePairing {
            code: code.into(),
            expires_at_secs: unix_secs() + 120,
            invitation: None,
        }),
        ..running()
    }
}

fn with_device(id: &str, label: &str) -> PhoneStatus {
    PhoneStatus {
        devices: vec![PairedDeviceInfo {
            id: id.into(),
            label: label.into(),
            created_at_secs: 1,
            last_seen_at_secs: 1,
            via: None,
            is_smart: false,
        }],
        ..running()
    }
}

const DONE: Does = Does::Answers(Ok(()));

#[test]
fn a_new_code_from_elsewhere_replaces_the_one_shown_until_a_phone_is_there() {
    let ran = run(
        &RemoteCommand::On,
        on(),
        &[|command| match command {
            PhoneCommand::Follow { remote, projects } => {
                assert!(remote.enabled && projects.len() == 1);
                vec![DONE, Does::Tells(running())]
            }
            _ => vec![
                Does::Tells(with_code("AAAA")),
                DONE,
                Does::Tells(with_code("BBBB")),
                // The code is gone before the device is known.
                Does::Tells(running()),
                Does::Tells(with_device("a1", "Pi\x1bxel")),
            ],
        }],
    );
    assert_eq!(ran.result, Ok(()));
    for part in [
        "sudo ufw allow 4789/tcp",
        "http://10.0.0.7:4789/?pair=AAAA",
        "Code     BBBB",
        "Paired with “Pi\\x1bxel”",
        "cresocli remote off",
    ] {
        assert!(ran.output.contains(part), "{part}: {}", ran.output);
    }
}

#[test]
fn ctrl_c_ends_its_own_code_but_not_the_companion() {
    let own: Behaves = |command| match command {
        PhoneCommand::Follow { .. } => vec![Does::Tells(running()), DONE],
        PhoneCommand::StartPairing => {
            vec![Does::Tells(with_code("AAAA")), DONE, Does::Signal]
        }
        _ => Vec::new(),
    };
    let another: Behaves = |command| match command {
        PhoneCommand::Follow { .. } => vec![Does::Tells(running()), DONE],
        _ => vec![
            Does::Tells(with_code("AAAA")),
            DONE,
            Does::Tells(with_code("BBBB")),
            Does::Signal,
        ],
    };
    for (behaves, last) in [
        (own, PhoneCommand::CancelPairing),
        // Another terminal waits with it.
        (another, PhoneCommand::StartPairing),
    ] {
        let ran = run(&RemoteCommand::On, on(), &[behaves]);
        assert_eq!(ran.result, Ok(()));
        assert_eq!(ran.asked.last(), Some(&last));
        assert!(ran.output.contains(STAYS), "{}", ran.output);
    }
}

#[test]
fn on_windows_it_stays_open_for_the_phones() {
    let ran = run_where(
        false,
        &RemoteCommand::On,
        on(),
        &[
            |command| match command {
                PhoneCommand::Follow { .. } => vec![Does::Tells(running()), DONE],
                _ => vec![
                    Does::Tells(with_code("AAAA")),
                    DONE,
                    Does::Tells(with_device("a1", "Pixel")),
                    Does::Ends(LineEnd::HandedOver),
                ],
            },
            // The next manager gets no second code, and the settings of now. A server that starts
            // again is not turned off.
            |command| {
                let PhoneCommand::Follow { remote, .. } = command else {
                    return Vec::new();
                };
                assert!(!remote.allow_approvals);
                vec![
                    Does::Tells(running()),
                    DONE,
                    Does::Tells(PhoneStatus::none()),
                    Does::Tells(running()),
                    Does::Signal,
                ]
            },
        ],
    );
    assert_eq!(ran.result, Ok(()));
    let codes = |asked: &&PhoneCommand| **asked == PhoneCommand::StartPairing;
    assert_eq!(ran.asked.iter().filter(codes).count(), 1);
    assert!(ran.output.contains(HOLDS), "{}", ran.output);
    assert!(ran.output.trim_end().ends_with(ENDS), "{}", ran.output);
}

#[test]
fn on_windows_it_ends_when_the_companion_is_turned_off() {
    let ran = run_where(
        false,
        &RemoteCommand::On,
        on(),
        &[|command| match command {
            PhoneCommand::Follow { .. } => vec![Does::Tells(running()), DONE],
            _ => vec![
                Does::Tells(with_code("AAAA")),
                DONE,
                Does::Tells(with_device("a1", "Pixel")),
                Does::Tells(PhoneStatus::none()),
            ],
        }],
    );
    assert_eq!(ran.result, Ok(()));
    assert!(ran.output.contains(OFF_ELSEWHERE), "{}", ran.output);
}

#[test]
fn the_next_manager_hears_everything_again() {
    let ran = run(
        &RemoteCommand::On,
        on(),
        &[
            |command| match command {
                PhoneCommand::Follow { .. } => vec![Does::Tells(running()), DONE],
                _ => vec![
                    Does::Tells(with_code("AAAA")),
                    DONE,
                    Does::Ends(LineEnd::HandedOver),
                ],
            },
            |command| match command {
                PhoneCommand::Follow { .. } => vec![Does::Tells(running()), DONE],
                _ => vec![
                    Does::Tells(with_code("BBBB")),
                    DONE,
                    Does::Tells(with_device("a1", "Pixel")),
                ],
            },
        ],
    );
    assert_eq!(ran.result, Ok(()));
    assert!(ran.output.contains("Code     BBBB"), "{}", ran.output);
    let follows = |asked: &&PhoneCommand| matches!(asked, PhoneCommand::Follow { .. });
    assert_eq!(ran.asked.iter().filter(follows).count(), 2);
}

#[test]
fn settings_that_cannot_be_read_for_a_moment_end_nothing() {
    let managers: [Behaves; 2] = [
        |_| vec![Does::Ends(LineEnd::HandedOver)],
        |command| match command {
            PhoneCommand::Follow { remote, .. } => {
                assert!(!remote.allow_approvals, "the settings from before");
                vec![Does::Tells(running()), DONE]
            }
            _ => vec![
                Does::Tells(with_code("AAAA")),
                DONE,
                Does::Tells(with_device("a1", "Pixel")),
            ],
        },
    ];
    for (unreadable, result, asked) in [
        (1, Ok(()), 3),
        // Then it says so, and the next manager hears nothing.
        (usize::MAX, Err(String::from("half written")), 1),
    ] {
        let mut left = unreadable;
        let read = move || {
            if left > 0 {
                left -= 1;
                return Err(String::from("half written"));
            }
            Ok(RemoteAccessConfig {
                allow_approvals: false,
                ..on()
            })
        };
        let ran = run_reading(Box::new(read), true, &RemoteCommand::On, on(), &managers);
        assert_eq!(ran.result, result, "{unreadable}");
        assert_eq!(ran.asked.len(), asked, "{unreadable}: {:?}", ran.asked);
    }
}

#[test]
fn what_went_wrong_is_said() {
    let cases: [(RemoteCommand, Behaves, &str); 6] = [
        (
            RemoteCommand::On,
            |_| vec![Does::Answers(Err("no disk"))],
            "no disk",
        ),
        (
            RemoteCommand::On,
            |_| vec![DONE, Does::Ends(LineEnd::UpdateThisProgram("9.0.0".into()))],
            "cresocli update",
        ),
        (
            RemoteCommand::On,
            |command| match command {
                PhoneCommand::Follow { .. } => vec![Does::Tells(running()), DONE],
                _ => vec![
                    Does::Tells(with_code("AAAA")),
                    DONE,
                    Does::Tells(status(RemoteServerStatus::Stopped)),
                ],
            },
            "no phone was paired",
        ),
        (
            RemoteCommand::Revoke("Pixel".into()),
            |_| vec![Does::Tells(status(RemoteServerStatus::Standby)), DONE],
            "another CresoEdit",
        ),
        (
            RemoteCommand::Revoke("Nokia".into()),
            |_| vec![Does::Tells(with_device("a1", "Pixel")), DONE],
            "no paired device",
        ),
        (
            // It answers, but the device is still there.
            RemoteCommand::Revoke("Pixel".into()),
            |_| vec![Does::Tells(with_device("a1", "Pixel")), DONE],
            "could not be removed",
        ),
    ];
    for (command, behaves, expected) in cases {
        let ran = run(&command, on(), &[behaves]);
        let why = ran.result.err().unwrap_or_default();
        assert!(why.contains(expected), "{command:?} {expected}: {why}");
    }
}

#[test]
fn the_status_tells_apart_off_on_and_not_running() {
    let cases: [(RemoteAccessConfig, Behaves, &str); 4] = [
        (
            RemoteAccessConfig::default(),
            |_| vec![DONE],
            "Remote Companion: off",
        ),
        (
            on(),
            |_| vec![Does::Tells(running()), DONE],
            "stays reachable until",
        ),
        (on(), |_| vec![DONE], "does not run"),
        (
            on(),
            |_| vec![Does::Tells(status(RemoteServerStatus::Standby)), DONE],
            "another CresoEdit serves port 4789",
        ),
    ];
    for (remote, behaves, expected) in cases {
        let ran = run(&RemoteCommand::Status, remote, &[behaves]);
        assert_eq!(ran.result, Ok(()), "{expected}");
        assert!(ran.output.contains(expected), "{expected}: {}", ran.output);
    }
}

#[test]
fn an_address_only_this_computer_reaches_is_no_secret() {
    let behaves: Behaves = |command| match command {
        PhoneCommand::Follow { .. } => vec![Does::Tells(running()), DONE],
        _ => vec![DONE, Does::Tells(with_device("a1", "Pixel"))],
    };
    for (public_url, warns) in [("", true), ("https://creso.example.com", false)] {
        let remote = RemoteAccessConfig {
            bind_mode: RemoteBindMode::Localhost,
            public_url: public_url.into(),
            ..on()
        };
        let ran = run(&RemoteCommand::On, remote, &[behaves]);
        assert_eq!(ran.output.contains("`public_url`"), warns, "{}", ran.output);
        assert!(!ran.output.contains("firewall"), "{}", ran.output);
    }
}
