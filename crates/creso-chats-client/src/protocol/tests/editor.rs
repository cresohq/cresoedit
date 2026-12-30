//! What an editor and the logic tell each other.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::creso_mcp::ToolAccess;
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::{AgentProfilesConfig, McpServer};
use creso_history::{ChatFileChange, TurnRef};
use creso_remote::{EditorCall, GitOverviewDto, Pcm, PhoneSays, SetupChangeDto, SetupProposalDto};

use super::{TestResult, check, kinds, names};
use crate::protocol::{
    ChatSettings, EditorAnswer, EditorChange, Env, ForEditor, FromLogic, OfferedServer,
    OfferedServers, PhoneLook, Question, SetupAnswer, SetupQuestion,
};
use crate::turns::TurnActivity;
use crate::words::ChatError;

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
    let kinds = kinds!(EditorChange: Profiles Settings Environment ProjectEnvironment
        Servers ProjectServers Moving Hosts Look Pilot Routines Git Windowless);
    let examples = [
        EditorChange::Profiles(3, Some(Arc::new(AgentProfilesConfig::default()))),
        EditorChange::Settings(ChatSettings::default()),
        EditorChange::Environment(env()),
        EditorChange::ProjectEnvironment(project(), Some(env())),
        EditorChange::Servers(servers()),
        EditorChange::ProjectServers(project(), Some(servers())),
        EditorChange::Moving(Some((project(), PathBuf::from("/code/shop")))),
        EditorChange::Hosts(Vec::new()),
        EditorChange::Look(PhoneLook {
            icon: String::from("app-icon/default.png"),
            ..PhoneLook::default()
        }),
        EditorChange::Pilot(project(), None),
        EditorChange::Routines(project(), Some(Arc::new(Vec::new()))),
        EditorChange::Git(project(), Some(Arc::new(GitOverviewDto::default()))),
        EditorChange::Windowless(true),
    ];
    let logged = format!("{examples:?}");
    assert!(!logged.contains("secret"), "{logged}");
    check("editor_changes.json", &examples, &names(&kinds))
}

#[test]
fn what_an_editor_does() -> TestResult {
    let kinds = kinds!(ForEditor: SaveProfiles TurnActivity Ask Phone PhoneSays);
    let chat_id = || String::from("claude_1");
    let examples = [
        ForEditor::SaveProfiles {
            based_on: 3,
            profiles: Arc::new(AgentProfilesConfig::default()),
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
        ForEditor::Ask {
            number: 3,
            question: Question::Tool {
                caller: CallerIdentity {
                    chat_id: chat_id(),
                    project_root: project(),
                    cwd: project(),
                    access: ToolAccess::INSPECT,
                },
                tool: String::from("get_diagnostics"),
                arguments: serde_json::json!({ "file": "src/main.rs" }),
            },
        },
        ForEditor::Ask {
            number: 4,
            question: Question::UnsavedFiles { project: project() },
        },
        ForEditor::Ask {
            number: 5,
            question: Question::Setup {
                id: String::from("setup-1"),
                ask: SetupQuestion::Decision,
            },
        },
        ForEditor::Ask {
            number: 6,
            question: Question::Watched {
                project: project(),
                chat_id: chat_id(),
            },
        },
        ForEditor::Phone {
            number: 1,
            call: EditorCall::ReadAloud {
                text: String::from("Done."),
            },
        },
        ForEditor::PhoneSays {
            number: 1,
            says: PhoneSays::Sound(Pcm(vec![1, 2, 3])),
        },
    ];
    check("for_editor.json", &examples, &names(&kinds))?;
    let answers = [
        EditorAnswer::Restored(Err(String::from("no branch"))),
        EditorAnswer::ChangedFiles(vec![ChatFileChange::default()]),
        EditorAnswer::UnsavedFiles([PathBuf::from("/code/app/src/main.rs")].into()),
        EditorAnswer::Watched(true),
        EditorAnswer::Tool(Ok(String::from("{}"))),
        EditorAnswer::Setup(SetupAnswer::Decided),
    ];
    let kinds = kinds!(EditorAnswer: Restored ChangedFiles UnsavedFiles Watched Tool Setup);
    check("editor_answers.json", &answers, &names(&kinds))?;
    let kinds = kinds!(FromLogic: Changes Editor);
    let messages = [
        FromLogic::Changes(crate::protocol::Batch::default()),
        FromLogic::Editor(ForEditor::PhoneSays {
            number: 1,
            says: PhoneSays::End,
        }),
    ];
    check("from_logic.json", &messages, &names(&kinds))
}

#[test]
fn how_setup_changes_are_confirmed() -> TestResult {
    let caller = CallerIdentity {
        chat_id: String::from("claude_1"),
        project_root: project(),
        cwd: project(),
        access: ToolAccess::INSPECT,
    };
    let kinds = kinds!(SetupQuestion: Show Decision Result Answer Close);
    let questions = [
        SetupQuestion::Show {
            caller,
            arguments: serde_json::json!({ "changes": [] }),
        },
        SetupQuestion::Decision,
        SetupQuestion::Result,
        SetupQuestion::Answer(Some(vec![0, 2])),
        SetupQuestion::Close,
    ];
    check("setup_questions.json", &questions, &names(&kinds))?;
    let kinds = kinds!(
        SetupAnswer: Shown Refused NoWindow Decided Closed Gone Result Taken
    );
    let shown = SetupProposalDto {
        request_id: String::from("setup-1"),
        reason: Some(String::from("Larger text")),
        changes: vec![SetupChangeDto {
            area: String::from("Setting"),
            title: String::from("font_size"),
            old: Some(String::from("13")),
            new: String::from("15"),
            note: None,
            checked: true,
            on_computer: false,
        }],
    };
    let setup = [
        SetupAnswer::Shown(Arc::new(shown)),
        SetupAnswer::Refused(String::from("The proposal has no changes.")),
        SetupAnswer::NoWindow,
        SetupAnswer::Decided,
        SetupAnswer::Closed,
        SetupAnswer::Gone,
        SetupAnswer::Result(Ok(String::from("{}"))),
        SetupAnswer::Taken(Err(ChatError::AlreadyAnswered)),
    ];
    check("setup_answers.json", &setup, &names(&kinds))
}
