use std::sync::Arc;
use std::time::{Duration, SystemTime};

use creso_agents::{
    AgentCommand, AgentPlan, AgentRunState, ApprovalMode, ChatMessage, ChatMessageRole,
    ConfigOptionChoice, ModelInfo, PlanDecision, ProbedModels, ProviderId, ResetCredits,
    ResetOutcome, ToolCallInfo, ToolCallStatus,
};

use super::{TestResult, check, kinds, names};
use crate::chat::{ChatInfo, InfoChange, Step};
use crate::clis::Clis;
use crate::models::ModelFetch;
use crate::project::{HiddenWork, StatusCounts, StoreLoadState};
use crate::protocol::{
    Answer, Batch, Change, ChatChange, CreditsInfo, HoldsUp, LimitLift, LimitResetAccount,
    MessageUpdate, Outcome, PhonePairing, PhoneStatus, ProjectChange, Reply, RestoringChat,
};
use crate::store::{StoreError, StoreProblem};
use crate::words::ChatError;
use creso_remote::{PairedDeviceInfo, RemoteServerStatus, SmartRelay, SmartStatus};

pub(super) fn message() -> ChatMessage {
    ChatMessage {
        id: 2,
        role: ChatMessageRole::Assistant,
        text: "Hello".into(),
        thinking: "A greeting".into(),
        tool_calls: vec![tool()],
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: true,
        created_at_secs: Some(1_700_000_000),
        provider: Some(ProviderId::Claude),
        answer_start: None,
    }
}

fn tool() -> ToolCallInfo {
    ToolCallInfo {
        call_id: "call".into(),
        name: "read_file".into(),
        summary: "Read a file".into(),
        output: Some("fn main() {}".into()),
        status: ToolCallStatus::Completed,
        touched_files: vec!["main.rs".into()],
        subagent: None,
        parent_call_id: None,
        mcp: None,
    }
}

fn plan() -> AgentPlan {
    AgentPlan {
        request_id: "plan".into(),
        tool_call_id: String::new(),
        name: Some("Plan".into()),
        overview: None,
        plan_markdown: "1. Do it".into(),
        todos: Vec::new(),
        phases: Vec::new(),
        decision: PlanDecision::Pending,
    }
}

fn info() -> ChatInfo {
    ChatInfo::new(
        "claude-1700000000-1".into(),
        "/work/example".into(),
        ProviderId::Claude,
        "#1".into(),
    )
}

fn model() -> ModelInfo {
    ModelInfo {
        id: "opus".into(),
        display_name: "Opus".into(),
        description: None,
        is_default: true,
        efforts: vec![ConfigOptionChoice {
            value: "high".into(),
            label: "High".into(),
        }],
        default_effort: Some("high".into()),
    }
}

#[test]
fn changes() -> TestResult {
    let kinds = kinds!(Change:
        Project Chat Clis Models KeyStored Credits NewVersion CliNotice LimitLifted Phone
        Computer);
    let provider = ProviderId::Claude;
    let examples = [
        Change::Project {
            project: "/work/example".into(),
            change: ProjectChange::Closed,
        },
        Change::Chat {
            project: "/work/example".into(),
            chat_id: "claude-1700000000-1".into(),
            change: ChatChange::ShowEnd,
        },
        Change::Clis(Arc::new(Clis::default())),
        Change::Models {
            provider,
            models: ModelFetch::Loading,
        },
        Change::Models {
            provider,
            models: ModelFetch::Ready(ProbedModels {
                models: vec![model()],
                ..ProbedModels::default()
            }),
        },
        Change::Models {
            provider,
            models: ModelFetch::Failed("no network".into()),
        },
        Change::KeyStored(Some(true)),
        Change::Credits {
            profile_id: "work".into(),
            credits: CreditsInfo {
                credits: Some(ResetCredits {
                    available_count: 1,
                    credits: None,
                }),
                redeeming: false,
                result: Some(Ok(ResetOutcome::Reset)),
            },
        },
        Change::NewVersion(None),
        Change::NewVersion(Some(vec![HoldsUp {
            project: "/work/example".into(),
            chat_id: "chat-1".into(),
            title: "Fix the build".into(),
            asks: true,
        }])),
        Change::CliNotice {
            success: true,
            message: "Installed".into(),
        },
        Change::LimitLifted {
            account: LimitResetAccount {
                provider,
                profile_id: "work".into(),
            },
            lift: LimitLift::Early,
        },
        Change::Computer(Box::new(super::computer::about())),
        Change::Phone(PhoneStatus {
            server: RemoteServerStatus::Running {
                bound_addr: "0.0.0.0:4789".into(),
                access_url: "http://192.168.0.2:4789".into(),
                connected_clients: 1,
            },
            devices: vec![PairedDeviceInfo {
                id: "device-1".into(),
                label: "Phone".into(),
                created_at_secs: 1_690_000_000,
                last_seen_at_secs: 1_700_000_000,
                via: Some("Tablet".into()),
                is_smart: true,
            }],
            pairing: Some(PhonePairing {
                code: "hunter2".into(),
                expires_at_secs: 1_700_000_300,
                invitation: None,
            }),
            computers: 1,
            // Another computer never gets any of this, so Smart Connect changes nothing for it.
            smart: None,
        }),
    ];
    let logged = format!("{examples:?}");
    assert!(!logged.contains("hunter2"), "{logged}");
    check("changes.json", &examples, &names(&kinds))
}

#[test]
fn a_manager_without_smart_connect_is_understood_and_the_invitation_stays_out_of_logs() -> TestResult
{
    let older: PhoneStatus = serde_json::from_str(
        r#"{"server": "stopped", "devices": [], "pairing": {"code": "a", "expires_at_secs": 1}}"#,
    )?;
    assert_eq!(older.smart, None);
    assert_eq!(older.pairing.and_then(|pairing| pairing.invitation), None);
    let status = PhoneStatus {
        pairing: Some(PhonePairing {
            code: "hunter2".into(),
            expires_at_secs: 1,
            invitation: Some("swordfish".into()),
        }),
        smart: Some(SmartStatus {
            computer: "f".repeat(64),
            relay: SmartRelay::Connected,
        }),
        ..PhoneStatus::none()
    };
    assert!(!format!("{status:?}").contains("swordfish"));
    let sent: PhoneStatus = serde_json::from_str(&serde_json::to_string(&status)?)?;
    assert_eq!(sent, status);
    Ok(())
}

/// The archive entry of a chat, always the same one.
fn archived() -> Result<creso_agents::ArchivedChat, serde_json::Error> {
    serde_json::from_str(
        r#"{"id": "claude-1690000000-1", "provider": "claude", "profile_label": "Default",
            "title": "Old", "title_locked": false, "model_id": null, "message_count": 2,
            "updated_at_secs": 1690000000,
            "file": "/chats/projects/1/a.json"}"#,
    )
}

#[test]
fn project_changes() -> TestResult {
    let kinds = kinds!(ProjectChange:
        Closed Loaded Problems Chats Hidden Restoring Archive Commands FolderExists Approval Select);
    let examples = [
        ProjectChange::Closed,
        ProjectChange::Loaded {
            state: StoreLoadState::Loaded,
            error: Some(StoreError::InUse),
        },
        ProjectChange::Problems(
            [
                StoreProblem::SetAside {
                    chat: Some("claude-1700000000-1".into()),
                    kept: "/chats/damaged/a.json".into(),
                },
                StoreProblem::NotSaved {
                    chat: "claude-1700000000-1".into(),
                    error: StoreError::DiskFull,
                },
                StoreProblem::NotTakenOver(StoreError::NoAccess("/old".into())),
            ]
            .into(),
        ),
        ProjectChange::Chats(vec!["claude-1700000000-1".into()]),
        ProjectChange::Hidden(HiddenWork {
            counts: StatusCounts {
                working: 1,
                approvals: 0,
                background: 0,
            },
            wakeups: vec![SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)],
            goes_on: 1,
        }),
        ProjectChange::Restoring(vec![RestoringChat {
            chat_id: "claude-1690000000-1".into(),
            connecting: true,
            permission: None,
            plan: Some(plan()),
        }]),
        ProjectChange::Archive([archived()?].into()),
        ProjectChange::Commands {
            provider: ProviderId::Claude,
            commands: [AgentCommand {
                name: "review".into(),
                description: "Reviews the changes".into(),
                input_hint: None,
            }]
            .into(),
        },
        ProjectChange::FolderExists(false),
        ProjectChange::Approval(ApprovalMode::Auto),
        ProjectChange::Select("claude-1700000000-1".into()),
    ];
    check("project_changes.json", &examples, &names(&kinds))
}

#[test]
fn chat_changes() -> TestResult {
    let kinds = kinds!(ChatChange:
        New Info Step MessageCount Transcript NotRead Keep Message Text Update Complete ShowEnd);
    let examples = [
        ChatChange::New(Box::new(info())),
        ChatChange::Info(vec![
            InfoChange::RunState(AgentRunState::Error),
            InfoChange::LastError(Some(ChatError::CliExited)),
            InfoChange::LastTurnDuration(Some(Duration::from_secs(3))),
            InfoChange::Models([model()].into()),
            InfoChange::PromptSuggestion(Some(String::from("write step 2 as code"))),
        ]),
        ChatChange::Step(Step::Thinking),
        ChatChange::Step(Step::Tool(Some("Read a file".into()))),
        ChatChange::MessageCount(2),
        ChatChange::Transcript(vec![Arc::new(message())]),
        ChatChange::NotRead,
        ChatChange::Keep(1),
        ChatChange::Message(Arc::new(message())),
        ChatChange::Text {
            id: 2,
            text: " there".into(),
            thinking: String::new(),
        },
        ChatChange::Update(Box::new(MessageUpdate {
            id: 2,
            tool_calls: vec![(0, tool())],
            plan: Some(plan()),
            checkpoint: None,
        })),
        ChatChange::Complete {
            id: 2,
            answer_start: Some(6),
            shared: None,
        },
        ChatChange::ShowEnd,
    ];
    check("chat_changes.json", &examples, &names(&kinds))
}

#[test]
fn outcomes_and_batches() -> TestResult {
    let kinds = kinds!(Outcome: Taken Done Refused Failed);
    let examples = [
        Outcome::Taken,
        Outcome::Done(Answer::Nothing),
        Outcome::Refused(ChatError::TurnRunning),
        Outcome::Failed("no such file".into()),
    ];
    check("outcomes.json", &examples, &names(&kinds))?;
    let batch = Batch {
        number: 4,
        first: false,
        changes: vec![Change::KeyStored(None)],
        replies: vec![Reply {
            request: 1,
            outcome: Outcome::Done(Answer::Nothing),
        }],
    };
    let text = serde_json::to_string(&batch)?;
    let known = r#"{"number":4,"changes":[{"key_stored":null}],"replies":[{"request":1,"outcome":{"done":"nothing"}}]}"#;
    assert_eq!(text, known);
    let read: Batch = serde_json::from_str(known)?;
    assert_eq!(serde_json::to_string(&read)?, known);
    Ok(())
}
