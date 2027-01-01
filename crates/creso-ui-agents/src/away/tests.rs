use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use creso_chats_client::computers::PairingLink;
use creso_chats_client::protocol::{AwayProject, Batch, Change, Command};
use creso_kit::{AppContext as _, TestAppContext};

use super::smart::TOKENS;
use super::*;

#[expect(clippy::unwrap_used, reason = "the addresses here are valid")]
fn computer(id: &str) -> Computer {
    let address = PairingLink::read(&format!("{id}.local")).unwrap().address;
    Computer {
        id: id.into(),
        name: address.host(),
        address,
        state: ComputerState::Connected,
        about: None,
        path: None,
        only_relay: None,
    }
}

/// What a computer says about itself, with a project at `project`.
fn about(name: &str, project: &str) -> Batch {
    let about = AboutComputer {
        name: name.into(),
        allow_approvals: true,
        planned_messages: false,
        delegation: creso_core::agent_delegation::AgentDelegationSettings::default(),
        editor_open: true,
        time_zone: None,
        utc_offset_secs: 0,
        profiles: Arc::default(),
        projects: vec![AwayProject {
            path: PathBuf::from(project),
            name: "app".into(),
            pilot: None,
            routines: None,
        }],
    };
    Batch {
        number: 1,
        first: true,
        changes: vec![Change::Computer(Box::new(about))],
        replies: Vec::new(),
    }
}

#[creso_kit::test]
fn each_computer_has_its_own_projects_also_with_the_same_path(cx: &TestAppContext) {
    let (desk, laptop) = (computer("desk"), computer("laptop"));
    cx.update(|cx| {
        crate::test_support::start(cx);
        enlist_for_test(desk, Some(about("", "/home/me/app")), cx);
        enlist_for_test(laptop, Some(about("", "/home/me/app")), cx);
        let projects: Vec<_> = computers(cx)
            .iter()
            .filter_map(|computer| computer.about.as_ref()?.projects.first())
            .map(|project| project.path.clone())
            .collect();
        assert_eq!(
            projects,
            ["desk", "laptop"].map(|id| away::path_here(id, Path::new("/home/me/app")))
        );
        let at = |path: &str| computer_of(Path::new(path), cx).map(|computer| computer.id.clone());
        assert_eq!(
            at("computer://laptop/home/me/app").as_deref(),
            Some("laptop")
        );
        assert_eq!(at("computer://gone/home/me/app"), None);
        assert_eq!(at("/home/me/app"), None);
    });
}

#[creso_kit::test]
fn who_asks_a_computer_without_a_connection_hears_that_it_is_not_reachable(cx: &TestAppContext) {
    let desk = computer("desk");
    let heard = Rc::new(RefCell::new(Vec::new()));
    cx.update(|cx| {
        crate::test_support::start(cx);
        enlist_for_test(desk, Some(about("", "/app")), cx);
        // One that is known, and one that was removed.
        for project in ["computer://desk/app", "computer://gone/app"] {
            let heard = Rc::clone(&heard);
            let command = Command::RetryStore {
                project: PathBuf::from(project),
            };
            chats::ask(command, cx, move |answer, _| {
                heard.borrow_mut().push(answer.err());
            });
        }
    });
    cx.run_until_parked();
    let not_reachable = Some(ChatError::ComputerNotReachable);
    assert_eq!(*heard.borrow(), [not_reachable.clone(), not_reachable]);
}

#[creso_kit::test]
fn an_empty_name_is_refused(cx: &TestAppContext) {
    let desk = computer("desk");
    cx.update(|cx| {
        enlist_for_test(desk, None, cx);
        assert!(!rename("desk", "  ", cx));
        assert_eq!(
            computers(cx).first().map(|desk| desk.name.as_str()),
            Some("desk.local")
        );
    });
}

/// A connection to an address where nothing listens.
fn silent_line() -> Result<(ComputerLine, Receiver<ComputerEvent>), Box<dyn std::error::Error>> {
    let address = PairingLink::read("127.0.0.1:9")
        .map_err(|_| "no address")?
        .address;
    Ok(connect(
        "desk",
        address,
        Token::new("t").ok_or("no token")?,
    )?)
}

#[expect(
    clippy::unwrap_used,
    reason = "a test of this kind cannot return an error"
)]
#[creso_kit::test]
fn what_waits_when_the_pairing_ends_is_answered(cx: &TestAppContext) {
    let desk = computer("desk");
    let answered = Rc::new(RefCell::new(None));
    let (events, hears) = async_channel::unbounded();
    // What the connection itself says is not answered: the test says it.
    let (says, _events) = silent_line().unwrap();
    let token = Token::new("t").unwrap();
    cx.update(|cx| {
        crate::test_support::start(cx);
        enlist_for_test(desk, Some(about("", "/app")), cx);
        let line = Line {
            says,
            token,
            waiting: HashMap::new(),
            _hears: listen("desk".into(), hears, cx),
        };
        cx.default_global::<Lines>().0.insert("desk".into(), line);
        let command = Command::RetryStore {
            project: PathBuf::from("computer://desk/app"),
        };
        let answered = Rc::clone(&answered);
        chats::ask(command, cx, move |result, _| {
            *answered.borrow_mut() = Some(result);
        });
    });
    cx.run_until_parked();
    assert!(answered.borrow().is_none());
    let revoked = events.try_send(ComputerEvent::State(ComputerState::Revoked));
    assert!(revoked.is_ok());
    drop(events);
    cx.run_until_parked();
    let not_reachable = Err(ChatError::ComputerNotReachable);
    assert_eq!(*answered.borrow(), Some(not_reachable));
    cx.update(|cx| {
        try_now("desk", cx);
        let state = computers(cx).first().map(|desk| desk.state.clone());
        assert_eq!(state, Some(ComputerState::Revoked));
    });
}

#[expect(
    clippy::unwrap_used,
    reason = "a test of this kind cannot return an error"
)]
#[creso_kit::test]
fn turning_smart_connect_off_leaves_computers_with_an_address_alone(cx: &TestAppContext) {
    let (half, laptop) = ("a1".repeat(16), computer("laptop"));
    let address = PairingLink::read(&format!("https://{half}.{half}.smart-connect.invalid"));
    let mut desk = computer("desk");
    desk.address = address.unwrap().address;
    assert!(desk.address.is_smart());
    cx.update(|cx| {
        allow_smart(true, cx);
        for mut computer in [desk, laptop] {
            computer.path = Some(Way::Lan);
            enlist_for_test(computer, None, cx);
        }
        allow_smart(false, cx);
        allow_smart(false, cx);
        let now = computers(cx).iter().map(|computer| {
            let id = computer.id.as_str();
            (id, computer.state.clone(), computer.path.clone())
        });
        let now: Vec<_> = now.collect();
        assert_eq!(
            now,
            [
                ("desk", ComputerState::SmartOff, None),
                ("laptop", ComputerState::Connected, Some(Way::Lan)),
            ]
        );
    });
}

#[test]
fn an_older_way_to_a_computer_never_replaces_a_newer_one() {
    let (older, newer) = (TOKENS.next(), TOKENS.next());
    let written = RefCell::new(Vec::new());
    let write = |id: &'static str, order, what| {
        TOKENS.write(id, order, || {
            written.borrow_mut().push((id, what));
            Ok(())
        })
    };
    assert!(write("order-1", newer, "newer").is_ok());
    assert!(write("order-1", older, "older").is_ok());
    assert!(write("order-2", older, "older").is_ok());
    assert_eq!(
        *written.borrow(),
        [("order-1", "newer"), ("order-2", "older")]
    );
}

/// The chat manager adds a computer while this editor shows others.
#[creso_kit::test]
fn what_the_manager_adds_shows_and_what_was_removed_here_stays_away(cx: &TestAppContext) {
    let saved = |id: &str, name: &str, pairings| {
        let computer = computer(id);
        let mut saved = SavedComputer::new(name.into(), computer.address, &[]);
        saved.id = id.into();
        saved.pairings = pairings;
        (saved, None)
    };
    let names = |cx: &App| -> Vec<String> {
        let list = computers(cx).iter();
        list.map(|computer| computer.name.clone()).collect()
    };
    let folds = Folds {
        local: true,
        ..Folds::default()
    };
    cx.update(|cx| {
        crate::test_support::start(cx);
        take_list(vec![saved("desk", "Desk", 1)], folds, true, cx);
        assert!(folded(None, cx), "the first list has what is folded");
        let desk = cx.global_mut::<Computers>().list.first_mut();
        if let Some(desk) = desk {
            desk.name = "Mine".into();
            desk.state = ComputerState::Connected;
        }
        // Two computers may have the same name.
        let list = vec![saved("desk", "Desk", 1), saved("studio", "Desk", 1)];
        take_list(list.clone(), Folds::default(), true, cx);
        assert_eq!(names(cx), ["Mine", "Desk"]);
        assert!(folded(None, cx));
        let state = |cx: &App| computers(cx).first().map(|desk| desk.state.clone());
        assert_eq!(state(cx), Some(ComputerState::Connected), "left alone");

        // A phone brought a new token for one of them.
        // It was read before the user added the studio here.
        take_list(vec![saved("desk", "Desk", 2)], Folds::default(), false, cx);
        assert_eq!(names(cx), ["Mine", "Desk"]);
        assert_eq!(state(cx), Some(ComputerState::Revoked), "connected anew");

        cx.global_mut::<Computers>().forget("studio");
        take_list(list, Folds::default(), true, cx);
        assert_eq!(names(cx), ["Mine"]);

        // The user removed it from the paired devices, and the manager took it off the list.
        take_list(Vec::new(), Folds::default(), true, cx);
        assert!(names(cx).is_empty() && copy("desk", cx).is_none());
        take_list(vec![saved("desk", "Desk", 3)], Folds::default(), true, cx);
        assert_eq!(names(cx), ["Desk"], "it is on the list again");
    });
}

/// The window that asks, which hears of every change.
struct Asks(creso_kit::Entity<u8>);

impl Global for Asks {}

#[creso_kit::test]
fn a_window_can_ask_a_computer_that_ended_the_pairing(cx: &TestAppContext) {
    let desk = computer("desk");
    cx.update(|cx| {
        crate::test_support::start(cx);
        enlist_for_test(desk, Some(about("", "/app")), cx);
        let window = cx.new(|_| 0_u8);
        cx.set_global(Asks(window.clone()));
        cx.set_global(AgentHost {
            config: |_| None,
            state: |_| creso_chats_client::protocol::EditorState::default(),
            call_tool: |_, _, _, _| Task::ready(Err(String::new())),
            setup: |_, _, _| Task::ready(creso_chats_client::protocol::SetupAnswer::NoWindow),
            close_setup: |_| {},
            restore_cwd: |_, _, _, _| None,
            record_turn_activity: |_, _, _| {},
            chat_file_changes: |_, _, _| Task::ready(Vec::new()),
            unsaved_files: |_| BTreeSet::new(),
            is_chat_watched: |_, _, _| false,
            for_phone: |_, _| {},
            chats_applied: |_, cx| {
                let window = cx.global::<Asks>().0.clone();
                window.update(cx, |changes, _| *changes += 1);
            },
            refused: |_, _, _| {},
        });
        window.update(cx, |_, cx| {
            let project = PathBuf::from("computer://desk/app");
            chats::tell(Command::RetryStore { project }, cx);
        });
    });
    cx.run_until_parked();
    // The chats of this computer tell the window something as well.
    cx.update(|cx| assert!(*cx.global::<Asks>().0.clone().read(cx) > 0));
}
