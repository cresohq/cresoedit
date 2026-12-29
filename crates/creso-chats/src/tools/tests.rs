#![cfg(unix)]

use std::error::Error;
use std::thread;
use std::time::Instant;

use creso_agents::creso_mcp::transport::call_socket_waiting;
use creso_agents::creso_mcp::{
    MCP_SOCKET_ENV, MCP_TOKEN_ENV, TOOL_GET_EDITOR_STATE, delegation::TOOL_DELEGATE_TASK,
};
use creso_agents::{AgentHub, AgentProfilesConfig, ProviderId};
use creso_chats_client::protocol::{ChatSettings, EditorChange, ForEditor, ToLogic};
use serde_json::json;

use super::*;
use crate::agent_registry::ChatFolders;
use crate::clients::{self, ClientId};
use crate::testing::TestHost;

type TestResult = Result<(), Box<dyn Error>>;

const PROJECT: &str = "/nonexistent/creso-tools";

struct Manager {
    host: TestHost,
    editor: ClientId,
    folder: tempfile::TempDir,
}

const ALL: ToolAccess = ToolAccess {
    inspect: true,
    delegate: true,
    propose: true,
    propose_mcp: true,
    live: false,
};

fn manager(tools: ToolAccess) -> Result<Manager, Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    std::fs::create_dir(folder.path().join("sockets"))?;
    let host = TestHost::new();
    let editor = host.update(|cx| {
        AgentRegistry::init_with(AgentHub::new(), ChatFolders::inside(folder.path()), &[], cx);
        cx.set_global(Tools {
            server: None,
            folder: Some(folder.path().join("sockets")),
        });
        clients::connect(cx)
    });
    let manager = Manager {
        host,
        editor,
        folder,
    };
    manager.set(tools);
    Ok(manager)
}

/// The way of one agent to the server.
#[derive(Clone)]
struct Agent {
    socket: PathBuf,
    token: String,
}

impl Agent {
    fn call(&self, tool: &str) -> ToolCallOutcome {
        let wait = Duration::from_secs(10);
        call_socket_waiting(&self.socket, &self.token, tool, &json!({}), wait)
    }
}

impl Manager {
    fn set(&self, tools: ToolAccess) {
        let settings = ChatSettings {
            tools,
            ..ChatSettings::default()
        };
        let change = ToLogic::Editor(vec![EditorChange::Settings(settings)]);
        self.host
            .update(|cx| clients::receive(self.editor, change, cx));
    }

    fn sockets(&self) -> usize {
        std::fs::read_dir(self.folder.path().join("sockets")).map_or(0, Iterator::count)
    }

    fn spec(&self, access: SessionAccess) -> (SessionLaunchSpec, ToolAccess) {
        let mut spec = SessionLaunchSpec::interactive(
            ProviderId::Codex,
            "codex".into(),
            None,
            PROJECT.into(),
            None,
            &AgentProfilesConfig::default(),
        );
        spec.access = access;
        let project = Path::new(PROJECT);
        let given = self
            .host
            .update(|cx| Tools::attach(&mut spec, project, project, "chat", true, cx));
        (spec, given)
    }

    fn agent(&self) -> Result<Agent, Box<dyn Error>> {
        let (spec, _) = self.spec(SessionAccess::Interactive);
        let server = spec.mcp_servers.first().ok_or("no server")?;
        let value = |name: &str| {
            let found = server.env.iter().find(|(key, _)| key == name);
            found.map(|(_, value)| value.clone()).ok_or("not told")
        };
        Ok(Agent {
            socket: value(MCP_SOCKET_ENV)?.into(),
            token: value(MCP_TOKEN_ENV)?,
        })
    }

    /// Lets the agent call `tool` while the logic runs, which does `also` each time around.
    fn call(&self, agent: &Agent, tool: &'static str, also: impl Fn()) -> ToolCallOutcome {
        let agent = agent.clone();
        let call = thread::spawn(move || agent.call(tool));
        let started = Instant::now();
        while !call.is_finished() && started.elapsed() < Duration::from_secs(10) {
            self.host.run_until_parked();
            also();
            thread::sleep(Duration::from_millis(1));
        }
        call.join()
            .unwrap_or_else(|_| ToolCallOutcome::Err("panicked".into()))
    }
}

#[test]
fn the_server_runs_only_while_tools_are_on() -> TestResult {
    let manager = manager(ToolAccess::default())?;
    assert_eq!(manager.sockets(), 0);
    assert_eq!(
        manager.spec(SessionAccess::Interactive).1,
        ToolAccess::default()
    );
    manager.set(ToolAccess::INSPECT);
    assert_eq!(manager.sockets(), 1);
    let agent = manager.agent()?;
    // It goes on when the editor is closed.
    manager
        .host
        .update(|cx| clients::disconnect(manager.editor, cx));
    let agents = manager.call(&agent, TOOL_LIST_ACTIVE_AGENTS, || {});
    assert!(!agents.is_error(), "{agents:?}");
    manager.host.update(Tools::finish);
    assert_eq!(manager.sockets(), 0);
    Ok(())
}

#[test]
fn a_chat_gets_what_is_on_and_only_with_its_own_token() -> TestResult {
    let manager = manager(ALL)?;
    let (_, given) = manager.spec(SessionAccess::Interactive);
    assert_eq!(given, ALL);
    let (_, unattended) = manager.spec(SessionAccess::Unattended);
    assert!(!unattended.propose && !unattended.propose_mcp && unattended.inspect);
    let agent = manager.agent()?;
    let list = || manager.call(&agent, TOOL_LIST_ACTIVE_AGENTS, || {});
    assert!(!list().is_error());
    let delegated = manager.call(&agent, TOOL_DELEGATE_TASK, || {});
    assert!(delegated.is_error(), "nothing to do was said");
    manager.set(ToolAccess {
        inspect: false,
        ..ALL
    });
    assert_eq!(list(), ToolCallOutcome::Err(OFF.into()), "turned off since");
    manager.set(ALL);
    manager
        .host
        .update(|cx| Tools::revoke_chat(Path::new(PROJECT), "chat", cx));
    assert!(list().text().contains("Invalid or expired"));
    Ok(())
}

#[test]
fn the_editor_answers_for_itself_and_nobody_waits_for_one_that_is_closed() -> TestResult {
    let manager = manager(ALL)?;
    let agent = manager.agent()?;
    let asked = || {
        let mut told = manager.host.take_for_editors().into_iter();
        told.find_map(|(_, told)| match told {
            ForEditor::Ask { number, question } => Some((number, question)),
            _ => None,
        })
    };
    let answers = manager.call(&agent, TOOL_GET_EDITOR_STATE, || {
        if let Some((number, question)) = asked() {
            assert!(matches!(question, Question::Tool { caller, tool, .. }
                if caller.chat_id == "chat" && tool == TOOL_GET_EDITOR_STATE));
            let answer = EditorAnswer::Tool(Ok("main.rs".into()));
            let answer = ToLogic::Answer { number, answer };
            manager
                .host
                .update(|cx| clients::receive(manager.editor, answer, cx));
        }
    });
    assert_eq!(answers, ToolCallOutcome::Ok("main.rs".into()));

    // It closes instead of answering, and then there is none.
    let closed = ToolCallOutcome::Err(NO_EDITOR.into());
    let without = manager.call(&agent, TOOL_GET_EDITOR_STATE, || {
        if asked().is_some() {
            manager
                .host
                .update(|cx| clients::disconnect(manager.editor, cx));
        }
    });
    assert_eq!(without, closed);
    let started = Instant::now();
    assert_eq!(manager.call(&agent, TOOL_GET_EDITOR_STATE, || {}), closed);
    assert!(started.elapsed() < Duration::from_secs(2), "at once");
    Ok(())
}
