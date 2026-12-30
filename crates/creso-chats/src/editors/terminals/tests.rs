//! What terminals tell the logic, and what they never do for it.

use std::path::Path;
use std::sync::Arc;

use creso_agents::AgentProfilesConfig;
use creso_chats_client::protocol::{Command, EditorState, Env, Question, ToLogic};
use creso_core::RemoteAccessConfig;

use super::*;
use crate::clients;
use crate::history;
use crate::testing::TestHost;

const PROJECT: &str = "/code/app";

fn env(pairs: &[(&str, &str)]) -> Env {
    let pairs = pairs.iter();
    Env(pairs.map(|(a, b)| ((*a).into(), (*b).into())).collect())
}

fn told(kind: &str, environment: Env) -> EditorState {
    let mut profiles = AgentProfilesConfig::default();
    profiles.codex_network_access = kind == "terminal";
    EditorState {
        profiles: Some(Arc::new(profiles)),
        settings: ChatSettings {
            planned_messages: kind == "editor",
            tools: ToolAccess::INSPECT,
            prompt_suggestions: true,
            remote: RemoteAccessConfig {
                enabled: true,
                ..RemoteAccessConfig::default()
            },
            ..ChatSettings::default()
        },
        environment,
        ..EditorState::default()
    }
}

fn join(host: &TestHost, says: fn(Vec<EditorChange>) -> ToLogic, state: &EditorState) -> ClientId {
    host.update(|cx| {
        let id = clients::connect(cx);
        clients::receive(id, says(EditorState::default().changes(state)), cx);
        let open = Command::OpenProject {
            project: PROJECT.into(),
            viewer: 1,
        };
        let request = ToLogic::Request {
            number: 1,
            command: open,
        };
        clients::receive(id, request, cx);
        id
    })
}

#[test]
fn a_terminal_alone_brings_accounts_and_settings_but_no_editor() {
    let host = TestHost::new();
    let id = join(&host, ToLogic::Terminal, &told("terminal", Env::default()));
    host.update(|cx| {
        assert!(cx.profiles().is_some_and(|p| p.codex_network_access));
        let settings = cx.settings().cloned().unwrap_or_default();
        assert!(!settings.planned_messages);
        assert!(!settings.tools.inspect && !settings.remote.enabled);
        assert!(!cx.has_editor() && !cx.lacks_editor(Path::new(PROJECT)));
        assert!(!clients::is_any_shown(cx));
        let clients = Reads::<Clients>::state(cx);
        assert!(clients.showing(Path::new(PROJECT)).is_none() && clients.all_open().is_empty());
        assert_eq!(clients.all_shown().len(), 1);
        // Nobody can answer, instead of a terminal that does not know the question.
        let question = Question::ChangedFiles {
            project: PROJECT.into(),
            chat_id: "chat".into(),
        };
        assert!(cx.ask_editor(question).is_closed());
        cx.save_profiles(AgentProfilesConfig::default());
        clients::disconnect(id, cx);
        assert!(cx.settings().is_some(), "its agents go on with it");
        assert!(history::is_on(cx));
    });
    assert_eq!(host.take_for_editors().len(), 0);
}

#[test]
fn next_messages_are_suggested_while_any_terminal_shows_them() {
    let host = TestHost::new();
    let shows = told("terminal", Env::default());
    let mut plain = shows.clone();
    plain.settings.prompt_suggestions = false;
    let suggests = || host.update(|cx| cx.settings().is_some_and(|s| s.prompt_suggestions));

    join(&host, ToLogic::Terminal, &plain);
    assert!(!suggests(), "nobody would see them");
    let viewer = join(&host, ToLogic::Terminal, &shows);
    assert!(suggests());
    join(&host, ToLogic::Terminal, &plain);
    assert!(suggests(), "the other terminal still shows them");
    host.update(|cx| clients::disconnect(viewer, cx));
    join(&host, ToLogic::Terminal, &plain);
    assert!(!suggests());
}

#[test]
fn an_open_editor_wins_and_what_only_it_knows_stays() {
    let host = TestHost::new();
    let editor = join(&host, ToLogic::Editor, &told("editor", Env::default()));
    let terminal = told("terminal", Env::default());
    join(&host, ToLogic::Terminal, &terminal);
    host.update(|cx| {
        assert!(cx.settings().is_some_and(|s| s.planned_messages));
        assert!(cx.profiles().is_some_and(|p| !p.codex_network_access));
        let shows = Reads::<Clients>::state(cx).showing(Path::new(PROJECT));
        assert_eq!(shows, Some(editor));
        clients::disconnect(editor, cx);
    });
    // One that joins later read the settings later.
    join(&host, ToLogic::Terminal, &terminal);
    host.update(|cx| {
        let settings = cx.settings().cloned().unwrap_or_default();
        assert!(!settings.planned_messages);
        assert!(settings.tools.inspect && settings.remote.enabled);
    });
}

#[test]
fn an_agent_of_a_terminal_runs_in_its_environment() {
    let project = Path::new(PROJECT);
    let mut editor = told("editor", env(&[("BOTH", "editor"), ("ONLY_EDITOR", "1")]));
    let added = env(&[("ADDED", "project")]);
    editor.environments = [(project.into(), added)].into();
    let host = TestHost::new();
    join(&host, ToLogic::Editor, &editor);
    let state = told("terminal", env(&[("BOTH", "terminal"), ("MINE", "1")]));
    let terminal = join(&host, ToLogic::Terminal, &state);
    host.update(|cx| {
        let own = cx
            .terminal_environment(terminal, project)
            .unwrap_or_default();
        let all = cx.launch_environment(project, &own);
        let value = |name: &str| {
            let found = all.iter().find(|(known, _)| known == name);
            found.map(|(_, value)| value.as_str())
        };
        assert_eq!(value("BOTH"), Some("terminal"));
        assert_eq!(value("MINE"), Some("1"));
        assert_eq!(value("ONLY_EDITOR"), Some(UNSET));
        assert_eq!(value("ADDED"), Some(UNSET));
    });
}
