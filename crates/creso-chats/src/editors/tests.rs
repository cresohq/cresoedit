//! What editors tell the logic, and what it asks them.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::creso_mcp::ToolAccess;
use creso_agents::{AgentProfilesConfig, McpServer};
use creso_chats_client::protocol::{
    EditorAnswer, EditorState, EditorTools, Env, ForEditor, OfferedServer, OfferedServers,
    Question, ToLogic,
};
use creso_history::ChatFileChange;

use super::{Editors, restore_cwd};
use crate::clients::{self, ClientId};
use crate::testing::TestHost;

type TestResult = Result<(), Box<dyn Error>>;

fn pairs(pairs: &[(&str, &str)]) -> Env {
    let pairs = pairs.iter();
    Env(pairs.map(|(a, b)| ((*a).into(), (*b).into())).collect())
}

fn editor(host: &TestHost, state: &EditorState) -> ClientId {
    host.update(|cx| {
        let id = clients::connect(cx);
        let changes = EditorState::default().changes(state);
        clients::receive(id, ToLogic::Editor(changes), cx);
        id
    })
}

fn tools() -> EditorTools {
    EditorTools {
        executable: PathBuf::from("/app/cresoedit"),
        socket: PathBuf::from("/run/mcp.sock"),
        access: ToolAccess::INSPECT,
        delegate_timeout_secs: 60,
    }
}

#[test]
fn a_project_gets_the_environment_and_servers_of_its_editor() {
    let project = Path::new("/code/app");
    let server = |key: &str| OfferedServer {
        label: key.to_owned(),
        server: McpServer {
            key: key.to_owned(),
            command: String::from("run"),
            args: Vec::new(),
            env: Vec::new(),
            tool_timeout_secs: None,
        },
    };
    let state = EditorState {
        environments: [(project.into(), pairs(&[("KEY", "project"), ("B", "1")]))].into(),
        servers: OfferedServers {
            servers: vec![server("everywhere")],
            fingerprints: (1, 2),
        },
        project_servers: [(
            project.into(),
            OfferedServers {
                servers: vec![server("here")],
                fingerprints: (3, 4),
            },
        )]
        .into(),
        tools: Some(tools()),
        ..EditorState::default()
    };
    let host = TestHost::new();
    let id = editor(&host, &state);
    host.update(|cx| {
        let own = [(String::from("KEY"), String::from("chat"))];
        let env = cx.launch_environment(project, &own);
        assert_eq!(Env(env), pairs(&[("KEY", "chat"), ("B", "1")]));
        assert_eq!(cx.servers_fingerprint(project), 4);
        assert_eq!(cx.servers_fingerprint(Path::new("/code/other")), 2);
        let remote = creso_ssh::encode("devbox", "/srv");
        assert_eq!(cx.servers_fingerprint(&remote), 0, "servers stay here");
        clients::disconnect(id, cx);
        assert_eq!(cx.launch_environment(project, &[]).len(), 0);
        assert!(!cx.records_history());
    });
}

#[test]
fn an_agent_gets_a_token_its_editor_knows() -> TestResult {
    let host = TestHost::new();
    let state = EditorState {
        tools: Some(tools()),
        ..EditorState::default()
    };
    let id = editor(&host, &state);
    let mut spec = spec();
    let project = Path::new("/code/app");
    let mcp = host.update(|cx| cx.attach_mcp(&mut spec, project, project, "chat", true));
    assert!(mcp.builtin_attached);
    let told = host.take_for_editors();
    let [(to, ForEditor::AllowTools { token, caller })] = told.as_slice() else {
        return Err(format!("{told:?}").into());
    };
    assert_eq!((*to, caller.chat_id.as_str()), (id, "chat"));
    let [server] = spec.mcp_servers.as_slice() else {
        return Err("no server".into());
    };
    assert!(server.env.iter().any(|(_, value)| *value == token.0));
    assert!(!format!("{told:?}").contains(&token.0), "not in logs");
    host.update(|cx| cx.revoke_chat(project, "chat"));
    assert!(matches!(
        host.take_for_editors().as_slice(),
        [(_, ForEditor::RevokeTools { .. })]
    ));
    Ok(())
}

fn spec() -> creso_agents::SessionLaunchSpec {
    creso_agents::SessionLaunchSpec::interactive(
        creso_agents::ProviderId::Codex,
        PathBuf::from("codex"),
        None,
        PathBuf::from("/code/app"),
        None,
        &AgentProfilesConfig::default(),
    )
}

#[test]
fn profiles_are_saved_by_the_editor_that_sent_them() {
    let host = TestHost::new();
    let state = EditorState {
        profiles: Some(Arc::new(AgentProfilesConfig::default())),
        ..EditorState::default()
    };
    let _first = editor(&host, &state);
    let second = editor(&host, &state);
    let mut changed = AgentProfilesConfig::default();
    changed.codex_network_access = false;
    host.update(|cx| {
        cx.save_profiles(changed.clone());
        assert_eq!(cx.profiles(), Some(&changed), "at once");
    });
    let told = host.take_for_editors();
    assert!(
        matches!(told.as_slice(), [(id, ForEditor::SaveProfiles { profiles, .. })]
            if *id == second && **profiles == changed),
        "{told:?}"
    );
}

#[test]
fn a_question_ends_with_its_editor() {
    for answers in [true, false] {
        let host = TestHost::new();
        let id = editor(&host, &EditorState::default());
        let files = host.update(|cx| cx.chat_file_changes(Path::new("/code/app"), "chat"));
        let told = host.take_for_editors();
        let [(_, ForEditor::Ask { number, question })] = told.as_slice() else {
            unreachable!("{told:?}");
        };
        assert!(matches!(question, Question::ChangedFiles { .. }));
        let found = vec![ChatFileChange::default()];
        let answer = EditorAnswer::ChangedFiles(found.clone());
        host.update(|cx| {
            if answers {
                let number = *number;
                clients::receive(id, ToLogic::Answer { number, answer }, cx);
            } else {
                clients::disconnect(id, cx);
            }
        });
        let result = std::rc::Rc::new(std::cell::RefCell::new(None));
        let seen = std::rc::Rc::clone(&result);
        host.update(|cx| {
            cx.spawn(async move |_| *seen.borrow_mut() = Some(files.await))
                .detach();
        });
        host.run_until_parked();
        let expected = if answers { found } else { Vec::new() };
        assert_eq!(result.take(), Some(expected), "answers: {answers}");
    }
}

#[test]
fn a_removed_worktree_is_created_by_the_editor() {
    let host = TestHost::new();
    let project = Path::new("/code/app");
    let worktree = Path::new("/code/worktrees/issue-1");
    host.update(|cx| {
        cx.set_global(Editors::default());
        assert!(restore_cwd(project, worktree, "Chat", cx).is_none());
    });
    editor(&host, &EditorState::default());
    host.update(|cx| {
        assert!(restore_cwd(project, project, "Chat", cx).is_none());
        assert!(restore_cwd(project, worktree, "Chat", cx).is_some());
    });
}

#[test]
fn a_renamed_folder_is_blocked_under_both_names() {
    let host = TestHost::new();
    let state = EditorState {
        moving: Some(("/code/app".into(), "/code/shop".into())),
        ..EditorState::default()
    };
    editor(&host, &state);
    host.update(|cx| {
        for (path, moving) in [
            ("/code/app/nested", true),
            ("/code/shop", true),
            ("/code/app-two", false),
        ] {
            assert_eq!(cx.is_moving(Path::new(path)), moving, "{path}");
        }
    });
}

#[test]
fn only_what_changed_is_sent_and_it_leads_to_the_same_state() {
    let old = EditorState {
        environments: [
            ("/a".into(), pairs(&[("A", "1")])),
            ("/b".into(), pairs(&[("B", "1")])),
        ]
        .into(),
        ..EditorState::default()
    };
    let new = EditorState {
        environments: [
            ("/b".into(), pairs(&[("B", "2")])),
            ("/c".into(), pairs(&[])),
        ]
        .into(),
        tools: Some(tools()),
        ..old.clone()
    };
    let changes = old.changes(&new);
    assert_eq!(changes.len(), 4, "{changes:?}");
    let mut state = old;
    for change in changes {
        state.apply(change);
    }
    assert_eq!(state, new);
    assert_eq!(state.changes(&new), []);
}

#[test]
fn what_an_editor_did_for_the_others_goes_on_without_it() {
    let host = TestHost::new();
    let state = EditorState {
        profiles: Some(Arc::new(AgentProfilesConfig::default())),
        tools: Some(tools()),
        ..EditorState::default()
    };
    let first = editor(&host, &state);
    let second = editor(&host, &state);
    let project = Path::new("/code/app");
    let attach = || {
        let mut spec = spec();
        host.update(|cx| cx.attach_mcp(&mut spec, project, project, "chat", true));
        let told = host.take_for_editors();
        told.first().map(|(id, _)| *id)
    };
    assert_eq!(attach(), Some(second));
    host.update(|cx| {
        assert!(!cx.lost_tools(project, "chat"));
        clients::disconnect(second, cx);
        assert!(cx.lost_tools(project, "chat"), "its tools ended with it");
        cx.save_profiles(AgentProfilesConfig::default());
    });
    let told = host.take_for_editors();
    assert!(
        matches!(told.as_slice(), [(id, ForEditor::SaveProfiles { .. })] if *id == first),
        "{told:?}"
    );
    assert_eq!(attach(), Some(first));
    assert!(!host.update(|cx| cx.lost_tools(project, "chat")));
}
