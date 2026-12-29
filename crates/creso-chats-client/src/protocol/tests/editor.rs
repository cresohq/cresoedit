//! What an editor and the logic tell each other.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::creso_mcp::ToolAccess;
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::{AgentProfilesConfig, McpServer};
use creso_history::{ChatFileChange, TurnRef};

use super::{TestResult, check, kinds, names};
use crate::protocol::{
    ChatSettings, EditorAnswer, EditorChange, EditorTools, Env, ForEditor, FromLogic, McpToken,
    OfferedServer, OfferedServers, Question,
};
use crate::turns::TurnActivity;

fn project() -> PathBuf {
    PathBuf::from("/code/app")
}

fn env() -> Env {
    Env(vec![(String::from("KEY"), String::from("secret"))])
}

fn servers() -> OfferedServers {
    OfferedServers {
        servers: vec![OfferedServer {
            label: String::from("Issues"),
            server: McpServer {
                key: String::from("issues"),
                command: String::from("issues-mcp"),
                args: vec![String::from("--stdio")],
                env: env().0,
                tool_timeout_secs: None,
            },
        }],
        fingerprints: (1, 2),
    }
}

#[test]
fn what_changes_about_an_editor() -> TestResult {
    let kinds = kinds!(EditorChange: Profiles Settings Environment ProjectEnvironment Tools
        Servers ProjectServers Moving Hosts);
    let examples = [
        EditorChange::Profiles(3, Some(Arc::new(AgentProfilesConfig::default()))),
        EditorChange::Settings(ChatSettings::default()),
        EditorChange::Environment(env()),
        EditorChange::ProjectEnvironment(project(), Some(env())),
        EditorChange::Tools(Some(EditorTools {
            executable: PathBuf::from("/usr/bin/cresoedit"),
            socket: PathBuf::from("/run/user/1000/mcp.sock"),
            access: ToolAccess::INSPECT,
            delegate_timeout_secs: 3600,
        })),
        EditorChange::Servers(servers()),
        EditorChange::ProjectServers(project(), Some(servers())),
        EditorChange::Moving(Some((project(), PathBuf::from("/code/shop")))),
        EditorChange::Hosts(Vec::new()),
    ];
    let logged = format!("{examples:?}");
    assert!(!logged.contains("secret"), "{logged}");
    check("editor_changes.json", &examples, &names(&kinds))
}

#[test]
fn what_an_editor_does() -> TestResult {
    let kinds = kinds!(ForEditor: SaveProfiles AllowTools RevokeTools TurnActivity Ask);
    let chat_id = || String::from("claude_1");
    let examples = [
        ForEditor::SaveProfiles {
            based_on: 3,
            profiles: Arc::new(AgentProfilesConfig::default()),
        },
        ForEditor::AllowTools {
            token: McpToken(String::from("token")),
            caller: CallerIdentity {
                chat_id: chat_id(),
                project_root: project(),
                cwd: project(),
                access: ToolAccess::INSPECT,
            },
        },
        ForEditor::RevokeTools {
            project: project(),
            chat_id: chat_id(),
        },
        ForEditor::TurnActivity {
            project: project(),
            activity: TurnActivity {
                turn: TurnRef {
                    chat_id: chat_id(),
                    prompt_id: 4,
                },
                label: String::from("Claude · Fix the build"),
                started: SystemTime::UNIX_EPOCH,
                at: SystemTime::UNIX_EPOCH,
                claim: Some(vec![PathBuf::from("src/main.rs")]),
                ended: false,
            },
        },
        ForEditor::Ask {
            number: 1,
            question: Question::RestoreFolder {
                project: project(),
                folder: PathBuf::from("/code/worktrees/issue-1"),
                title: String::from("Fix the build"),
            },
        },
        ForEditor::Ask {
            number: 2,
            question: Question::ChangedFiles {
                project: project(),
                chat_id: chat_id(),
            },
        },
    ];
    check("for_editor.json", &examples, &names(&kinds))?;
    let answers = [
        EditorAnswer::Restored(Err(String::from("no branch"))),
        EditorAnswer::ChangedFiles(vec![ChatFileChange::default()]),
    ];
    let kinds = kinds!(EditorAnswer: Restored ChangedFiles);
    check("editor_answers.json", &answers, &names(&kinds))?;
    let kinds = kinds!(FromLogic: Changes Editor);
    let messages = [
        FromLogic::Changes(crate::protocol::Batch::default()),
        FromLogic::Editor(ForEditor::RevokeTools {
            project: project(),
            chat_id: chat_id(),
        }),
    ];
    check("from_logic.json", &messages, &names(&kinds))
}
