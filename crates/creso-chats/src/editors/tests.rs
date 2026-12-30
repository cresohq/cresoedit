//! What editors tell the logic, and what it asks them.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

#[cfg(unix)]
use creso_agents::AgentHub;
use creso_agents::{AgentProfilesConfig, McpServer};
use creso_chats_client::protocol::{
    Command, EditorAnswer, EditorState, Env, ForEditor, OfferedServer, OfferedServers, Question,
    ToLogic,
};
use creso_history::ChatFileChange;

use super::{Editors, ForNext, restore_cwd};
#[cfg(unix)]
use crate::agent_registry::{AgentRegistry, ChatFolders};
use crate::clients::{self, ClientId};
use crate::testing::TestHost;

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
        ..EditorState::default()
    };
    let host = TestHost::new();
    let id = editor(&host, &state);
    host.update(|cx| {
        let own = [(String::from("KEY"), String::from("chat"))];
        let env = cx.launch_environment(project, &own);
        assert_eq!(Env(env), pairs(&[("KEY", "chat"), ("B", "1")]));
        assert_eq!(cx.servers_fingerprint(project), 3);
        assert_eq!(cx.servers_fingerprint(Path::new("/code/other")), 1);
        let remote = creso_ssh::encode("devbox", "/srv");
        assert_eq!(cx.servers_fingerprint(&remote), 0, "servers stay here");
        // Its agents go on with what it told.
        clients::receive(id, open(project), cx);
        clients::disconnect(id, cx);
        assert_eq!(
            Env(cx.launch_environment(project, &[])),
            pairs(&[("KEY", "project"), ("B", "1")])
        );
        assert_eq!(cx.servers_fingerprint(project), 3);
        assert!(!cx.has_editor());
        assert!(crate::history::is_on(cx), "this program goes on recording");
        assert!(!cx.lacks_editor(project));
        assert!(cx.lacks_editor(Path::new("/code/never-open")));
    });
}

fn open(project: &Path) -> ToLogic {
    ToLogic::Request {
        number: 1,
        command: Command::OpenProject {
            project: project.into(),
            viewer: 1,
        },
    }
}

#[test]
fn the_next_manager_knows_what_the_editors_told() {
    let project = Path::new("/code/app");
    let state = EditorState {
        environments: [(project.into(), pairs(&[("KEY", "project")]))].into(),
        environment: pairs(&[("CRESO_TEST_ONLY", "editor")]),
        profiles: Some(Arc::new(AgentProfilesConfig::default())),
        ..EditorState::default()
    };
    let host = TestHost::new();
    let id = editor(&host, &state);
    host.update(|cx| clients::receive(id, open(project), cx));
    // Another one that never had the project ends last.
    let other = editor(
        &host,
        &EditorState {
            environments: BTreeMap::new(),
            ..state
        },
    );
    host.update(|cx| {
        clients::disconnect(id, cx);
        clients::disconnect(other, cx);
    });
    let left = host.update(|cx| cx.editors_for_next());
    let bytes = left.map_or_default(|left| left.write());

    let next = TestHost::new();
    next.update(|cx| {
        assert!(cx.settings().is_none());
        if let Some(before) = ForNext::read(&bytes) {
            cx.editors_from_before(before);
        }
        assert!(cx.settings().is_some() && cx.profiles().is_some());
        let environment = cx.launch_environment(project, &[]);
        for (name, value) in [("KEY", "project"), ("CRESO_TEST_ONLY", "editor")] {
            assert!(environment.contains(&(name.into(), value.into())), "{name}");
        }
        assert!(!cx.lacks_editor(project));
    });
    assert!(ForNext::read(b"").is_none() && ForNext::read(b"damaged").is_none());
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
        let project = Path::new("/code/app");
        let files = host.update(|cx| {
            clients::receive(id, open(project), cx);
            cx.chat_file_changes(project, "chat")
        });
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

/// A login ends with the last agent that needs it, not with the editor that made it.
#[cfg(unix)]
#[test]
fn the_login_of_an_editor_lasts_as_long_as_an_agent_works_over_it()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let socket = folder.path().join("master");
    std::fs::write(&socket, "")?;
    let host = serde_json::json!({
        "host": "left.invalid", "control_path": socket, "prompts": null,
        "info": serde_json::to_value(creso_ssh::HostInfo::default())?,
    });
    let state = EditorState {
        hosts: vec![serde_json::from_value(host)?],
        ..EditorState::default()
    };
    let project = creso_ssh::encode("left.invalid", "/srv/app");
    let logic = TestHost::new();
    logic.update(|cx| {
        let chats = ChatFolders::inside(folder.path());
        AgentRegistry::init_with(AgentHub::new(), chats, &[], cx);
        AgentRegistry::let_one_work(&project, true, cx);
    });
    let id = editor(&logic, &state);
    logic.update(|cx| clients::disconnect(id, cx));
    logic.update(|cx| cx.release_hosts());
    assert!(creso_ssh::registry::get("left.invalid").is_some());
    logic.update(|cx| AgentRegistry::let_one_work(&project, false, cx));
    logic.update(|cx| cx.release_hosts());
    logic.run_until_parked();
    assert!(creso_ssh::registry::get("left.invalid").is_none());
    assert!(!socket.exists(), "the login is over");
    Ok(())
}

/// The next manager is another version, whose state has more, less, or other fields.
#[test]
fn a_part_the_next_version_does_not_understand_costs_only_that_part()
-> Result<(), Box<dyn std::error::Error>> {
    let state = EditorState {
        environment: pairs(&[("KEY", "secret")]),
        ..EditorState::default()
    };
    let host = TestHost::new();
    let id = editor(&host, &state);
    host.update(|cx| clients::disconnect(id, cx));
    let left = host.update(|cx| cx.editors_for_next());
    let said: serde_json::Value = serde_json::from_slice(&left.ok_or("no state")?.write())?;
    let read = |change: &dyn Fn(&mut serde_json::Map<String, serde_json::Value>)| {
        let mut said = said.clone();
        if let Some(state) = said
            .get_mut("state")
            .and_then(|state| state.as_object_mut())
        {
            change(state);
        }
        let read = ForNext::read(&serde_json::to_vec(&said).ok()?)?;
        Some(read.state.environment)
    };
    let names = said.get("state").and_then(|state| state.as_object());
    for name in names.ok_or("no fields")?.keys() {
        let missing = read(&|state| drop(state.remove(name)));
        let other = read(&|state| drop(state.insert(name.clone(), serde_json::json!("other"))));
        let expected = if name == "environment" {
            pairs(&[])
        } else {
            state.environment.clone()
        };
        assert_eq!(missing.as_ref(), Some(&expected), "without {name}");
        assert_eq!(other, Some(expected), "another {name}");
    }
    let more = read(&|state| drop(state.insert(String::from("later"), serde_json::json!(1))));
    assert_eq!(more, Some(state.environment));
    Ok(())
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
        ..old.clone()
    };
    let changes = old.changes(&new);
    assert_eq!(changes.len(), 3, "{changes:?}");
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
        ..EditorState::default()
    };
    let first = editor(&host, &state);
    let second = editor(&host, &state);
    host.update(|cx| {
        clients::disconnect(second, cx);
        cx.save_profiles(AgentProfilesConfig::default());
    });
    let told = host.take_for_editors();
    assert!(
        matches!(told.as_slice(), [(id, ForEditor::SaveProfiles { .. })] if *id == first),
        "{told:?}"
    );
}
