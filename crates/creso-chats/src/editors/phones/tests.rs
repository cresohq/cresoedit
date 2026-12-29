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
