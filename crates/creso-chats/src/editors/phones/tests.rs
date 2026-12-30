use std::path::{Path, PathBuf};

use creso_chats_client::protocol::{Command, EditorChange, EditorState, ToLogic};

use super::*;
use crate::agent_registry::AgentRegistry;
use crate::clients::{self, ClientId};
use crate::testing::TestHost;

const PROJECT: &str = "/nonexistent/creso-app";

fn editor(host: &TestHost, serves: bool) -> ClientId {
    let mut state = EditorState::default();
    state.settings.remote.enabled = serves;
    host.update(|cx| {
        let id = clients::connect(cx);
        let changes: Vec<EditorChange> = EditorState::default().changes(&state);
        clients::receive(id, ToLogic::Editor(changes), cx);
        id
    })
}

fn ask(host: &TestHost, editor: ClientId, command: Command) {
    let request = ToLogic::Request { number: 1, command };
    host.update(|cx| clients::receive(editor, request, cx));
}

fn open(host: &TestHost, editor: ClientId) {
    let project = PathBuf::from(PROJECT);
    ask(host, editor, Command::OpenProject { project, viewer: 1 });
}

fn is_loaded(host: &TestHost) -> bool {
    host.run_until_parked();
    host.update(|cx| {
        let registry = cx.global::<AgentRegistry>();
        registry.workspace(Path::new(PROJECT)).is_some()
    })
}

#[test]
fn phones_keep_the_projects_of_the_last_editor_until_the_next_one_had_time_to_open_them() {
    for serves in [true, false] {
        let host = TestHost::new();
        host.update(AgentRegistry::init);
        let first = editor(&host, serves);
        open(&host, first);
        // Quitting closes the windows first.
        let project = PathBuf::from(PROJECT);
        ask(&host, first, Command::CloseProject { project, viewer: 1 });
        host.update(|cx| clients::disconnect(first, cx));
        assert_eq!(is_loaded(&host), serves, "phones are served: {serves}");
        if !serves {
            continue;
        }
        let next = host
            .update(|cx| cx.editors_for_next())
            .map(|next| next.for_phones);
        assert_eq!(next, Some([PathBuf::from(PROJECT)].into()));

        let second = editor(&host, serves);
        host.advance_clock(OPENS_WITHIN / 2);
        assert!(is_loaded(&host));
        host.advance_clock(OPENS_WITHIN);
        assert!(!is_loaded(&host), "the editor does not show it");
        open(&host, second);
        assert!(is_loaded(&host));
    }
}

fn remote(on: bool) -> RemoteAccessConfig {
    RemoteAccessConfig {
        enabled: on,
        stay_reachable: on,
        ..RemoteAccessConfig::default()
    }
}

/// A chat in a terminal whose settings file says that the Companion is `on`.
fn terminal(host: &TestHost, on: bool) -> ClientId {
    let mut state = EditorState::default();
    state.settings.remote = remote(on);
    host.update(|cx| {
        let id = clients::connect(cx);
        let changes = EditorState::default().changes(&state);
        clients::receive(id, ToLogic::Terminal(changes), cx);
        id
    })
}

fn follow(host: &TestHost, on: bool) {
    host.update(|cx| cx.follow_phones(remote(on), vec![PathBuf::from(PROJECT)]));
}

fn serves(host: &TestHost) -> bool {
    host.update(|cx| {
        cx.settings()
            .is_some_and(|settings| settings.remote.enabled)
    })
}

#[test]
fn a_terminal_turns_the_companion_on_and_off_and_brings_its_projects() {
    let host = TestHost::new();
    host.update(AgentRegistry::init);
    let first = terminal(&host, true);
    assert!(!serves(&host), "a chat alone opens no port");
    follow(&host, true);
    assert!(serves(&host) && is_loaded(&host));
    host.update(|cx| {
        clients::disconnect(first, cx);
        // Its environment is the one of the terminal, so nothing is missing.
        assert!(!cx.lacks_editor(Path::new(PROJECT)));
    });
    terminal(&host, false);
    assert!(serves(&host) && is_loaded(&host), "a chat changes nothing");

    let next = TestHost::new();
    next.update(AgentRegistry::init);
    let known = host.update(|cx| cx.editors_for_next());
    next.update(|cx| {
        if let Some(known) = known {
            cx.editors_from_before(known);
        }
    });
    assert!(serves(&next) && is_loaded(&next), "after an update");

    follow(&host, false);
    assert!(!serves(&host) && !is_loaded(&host));
    host.update(|cx| cx.follow_phones(remote(true), Vec::new()));
    assert!(serves(&host) && !is_loaded(&host), "off forgot them");
    follow(&host, true);
    assert!(is_loaded(&host));
}

#[test]
fn an_open_editor_decides_but_phones_get_the_projects() {
    let host = TestHost::new();
    host.update(AgentRegistry::init);
    let id = editor(&host, false);
    follow(&host, true);
    assert!(!serves(&host) && !is_loaded(&host), "it did not follow yet");
    let say = |enabled| {
        let mut settings = EditorState::default().settings;
        settings.remote.enabled = enabled;
        let change = EditorChange::Settings(settings);
        host.update(|cx| clients::receive(id, ToLogic::Editor(vec![change]), cx));
    };
    say(true);
    assert!(serves(&host) && is_loaded(&host));
    host.advance_clock(OPENS_WITHIN * 2);
    assert!(is_loaded(&host));
    say(false);
    assert!(!is_loaded(&host));
    say(true);
    assert!(!is_loaded(&host), "turning it off ended that");
}

#[test]
fn a_crash_brings_the_companion_back_only_when_a_terminal_turned_it_on() {
    for (left, on, back) in [
        (true, true, true),
        // Turned off in the file meanwhile.
        (true, false, false),
        (false, true, false),
    ] {
        let host = TestHost::new();
        host.update(AgentRegistry::init);
        terminal(&host, on);
        let projects = left.then(|| PathBuf::from(PROJECT)).into_iter().collect();
        host.update(|cx| cx.phones_after_crash(projects));
        assert_eq!(serves(&host), back, "{left} {on}");
        assert_eq!(is_loaded(&host), back, "{left} {on}");
    }
}
