use std::sync::Arc;
use std::time::{Duration, SystemTime};

use creso_agents::{
    ApprovalMode, AttachedImage, BackgroundTaskState, ContextAttachment, ExternalTool, ProviderId,
    RewindConflict, RewindPreview, RewindResult,
};

use super::changes::message;
use super::{TestResult, check, kinds, names};
use crate::ephemeral::{EphemeralFailure, EphemeralRequest};
use crate::protocol::{
    Answer, ChatAction, Command, EditorAnswer, EditorChange, Env, ExternalChatCandidate,
    ExternalChatKey, ExternalChatScan, ExternalProject, ImportChatsReport, ImportCommand,
    ImportedChatRecord, OwnStart, PhoneCommand, RewindTurns, RewoundPrompt, SendMode, SignInCode,
    StartChat, StartTarget, Thinking, ToLogic, Transcript, TurnEnd, UnattendedChat, UndoImportChat,
    UndoImportReport,
};
use crate::store::StoreError;
use crate::target::TargetInfo;
use crate::words::ChatError;
use creso_agents::TargetBinding;
use creso_core::{FolderMove, RemoteAccessConfig};
use creso_extension_api::targets::Phase;
use creso_remote::{
    EditorSays, GitOverviewDto, PilotControl, RemoteCommand, RoutineAction, RoutineAnswer,
    RoutineError,
};

const CLAUDE: ProviderId = ProviderId::Claude;

fn project() -> std::path::PathBuf {
    "/work/example".into()
}

fn chat() -> String {
    "claude-1700000000-1".into()
}

fn file() -> ContextAttachment {
    ContextAttachment {
        label: "main.rs:1-2".into(),
        path: "/work/example/main.rs".into(),
        line_range: Some((1, 2)),
        snippet: Some("fn main() {\n}".into()),
        image: None,
        prompt_skill: false,
        inline_range: Some((0, 1)),
    }
}

fn unattended() -> UnattendedChat {
    UnattendedChat {
        project: project(),
        run_cwd: "/work/issue-1".into(),
        provider: CLAUDE,
        profile_id: Some("work".into()),
        model: Some("opus".into()),
        initial_config: Some([("effort".into(), "high".into())].into()),
        prompt: "Fix #1".into(),
        title: "#1".into(),
        full_auto: true,
        env: Env(vec![("NAME".into(), "value".into())]),
    }
}

#[test]
#[expect(clippy::too_many_lines, reason = "one example for each command")]
fn commands() -> TestResult {
    let kinds = kinds!(Command:
        OpenProject CloseProject ListProjects RetryStore ReadChats Transcripts Chat Start LastUsed ReserveId Archive Restore CancelRestore
        DeleteArchived AskOnce DropOnce StartUnattended ContinueUnattended StopUnattended
        WatchTurn UnwatchTurn PilotWaits CancelLimitWaits StopWork DetectClis RecheckClis InstallCli
        UpdateCli SignIn SignInCode LoadModels RefreshCredits RedeemCredit KeyStored ResetAccount
        CodexNetwork ApprovalMode ParkIdle Unload Load
        BeginMove FinishMove Remote RemoteState Phone Pilot Routine Import);
    let (project, chat_id, provider) = (project, chat, CLAUDE);
    let examples = vec![
        Command::OpenProject {
            project: project(),
            viewer: 1,
        },
        Command::CloseProject {
            project: project(),
            viewer: 1,
        },
        Command::ListProjects {
            projects: vec![project()],
            viewer: 1,
        },
        Command::RetryStore { project: project() },
        Command::Unload {
            projects: vec![project()],
        },
        Command::Load {
            project: project(),
            pinned: true,
        },
        Command::BeginMove {
            projects: vec![FolderMove::new(project(), "/work/renamed")],
            folders: Vec::new(),
        },
        Command::FinishMove,
        Command::Remote {
            command: Box::new(RemoteCommand::CancelTurn {
                workspace_id: "w".into(),
                chat_id: chat_id(),
            }),
        },
        Command::RemoteState {
            git: [(project(), GitOverviewDto::default())].into(),
            has_phones: true,
            again: false,
        },
        Command::Pilot {
            project: project(),
            action: PilotControl::StopIssue { issue: 7 },
        },
        Command::Routine {
            project: project(),
            action: RoutineAction::Run {
                id: "routine-1".into(),
                request_id: "request-1".into(),
            },
        },
        Command::Phone(PhoneCommand::Revoke {
            device_id: "device-1".into(),
        }),
        Command::Phone(PhoneCommand::RemoveComputer {
            host_id: "0123456789abcdef".into(),
            blocks: true,
        }),
        Command::Phone(PhoneCommand::Follow {
            remote: Box::new(RemoteAccessConfig {
                enabled: true,
                stay_reachable: true,
                ..RemoteAccessConfig::default()
            }),
            projects: vec![project()],
        }),
        Command::ReadChats {
            project: project(),
            chats: vec![chat_id()],
        },
        Command::Transcripts {
            project: project(),
            chats: vec![chat()],
        },
        Command::Chat {
            project: project(),
            chat_id: chat_id(),
            action: ChatAction::Stop,
        },
        Command::Start {
            project: project(),
            chat: StartChat::new(provider),
        },
        Command::Start {
            project: project(),
            chat: StartChat {
                profile_id: Some("work".into()),
                model: Some("opus".into()),
                thinking: Some(Thinking {
                    option: "effort".into(),
                    value: "high".into(),
                }),
                target: Some(StartTarget {
                    chat_id: chat_id(),
                    info: TargetInfo {
                        live: true,
                        ..TargetInfo::ended(TargetBinding {
                            extension: "devbox".into(),
                            id: "box".into(),
                            name: "Box".into(),
                            location: "/box/project".into(),
                            base: "1234567".into(),
                        })
                    },
                }),
                prompt: Some("hello".into()),
                title: Some("Greeting".into()),
                ..StartChat::new(provider)
            },
        },
        Command::Start {
            project: project(),
            chat: StartChat {
                own: OwnStart {
                    folder: Some("/project/part".into()),
                    approval: Some(ApprovalMode::Auto),
                    plan: true,
                    effort: Some("high".into()),
                    delegates: Some(true),
                },
                ..StartChat::new(provider)
            },
        },
        Command::LastUsed { project: project() },
        Command::ReserveId {
            project: project(),
            provider,
        },
        Command::Archive {
            project: project(),
            chats: vec![chat_id()],
            unused_only: true,
        },
        Command::Restore {
            project: project(),
            chat_id: chat_id(),
        },
        Command::CancelRestore {
            project: project(),
            chat_id: chat_id(),
        },
        Command::DeleteArchived {
            project: project(),
            chats: vec![chat_id()],
        },
        Command::AskOnce {
            project: project(),
            viewer: 1,
            request: EphemeralRequest {
                provider,
                model: Some("haiku".into()),
                title: "Commit message".into(),
                prompt: "Describe the change".into(),
            },
        },
        Command::DropOnce { request: 7 },
        Command::StartUnattended(unattended()),
        Command::ContinueUnattended {
            project: project(),
            chat_id: chat_id(),
            provider,
            profile_id: Some("work".into()),
            model: Some("opus".into()),
            initial_config: Some([("effort".into(), "high".into())].into()),
            prompt: "The checks failed".into(),
            env: Env(vec![("NAME".into(), "value".into())]),
        },
        Command::StopUnattended {
            project: project(),
            chat_id: chat_id(),
        },
        Command::WatchTurn {
            project: project(),
            chat_id: chat_id(),
            own_limits: true,
        },
        Command::UnwatchTurn {
            project: project(),
            chat_id: chat_id(),
        },
        Command::PilotWaits {
            project: project(),
            accounts: vec![(ProviderId::Codex, Some("work".into())), (provider, None)],
        },
        Command::CancelLimitWaits,
        Command::StopWork,
        Command::DetectClis { all: true },
        Command::RecheckClis {
            folder: Some(project()),
        },
        Command::InstallCli { provider },
        Command::UpdateCli { provider },
        Command::SignIn {
            provider,
            profile_id: Some("work".into()),
        },
        Command::SignInCode {
            provider,
            code: Some(SignInCode("example".into())),
        },
        Command::SignInCode {
            provider,
            code: None,
        },
        Command::LoadModels { provider },
        Command::RefreshCredits,
        Command::RedeemCredit {
            profile_id: "work".into(),
            credit_id: Some("credit".into()),
        },
        Command::KeyStored { stored: true },
        Command::ResetAccount {
            profile_id: "work".into(),
        },
        Command::CodexNetwork { enabled: true },
        Command::ApprovalMode {
            project: project(),
            mode: ApprovalMode::AutoApprove,
        },
        Command::ParkIdle {
            except: Some((project(), chat_id())),
        },
        Command::Import(ImportCommand::DiscoverProjects),
        Command::Import(ImportCommand::ScanChats { project: project() }),
        Command::Import(ImportCommand::ImportChats {
            project: project(),
            selection: Some(vec![ExternalChatKey {
                tool: ExternalTool::ClaudeCode,
                external_id: "session-1".into(),
            }]),
        }),
        Command::Import(ImportCommand::UndoImport {
            project: project(),
            chats: vec![UndoImportChat {
                chat_id: chat_id(),
                message_count: 4,
            }],
        }),
    ];
    check("commands.json", &examples, &names(&kinds))
}

fn rewind_preview() -> RewindPreview {
    RewindPreview {
        files: 2,
        conflicts: vec![RewindConflict {
            path: "src/main.rs".into(),
            reason: "File changed since the agent edit".into(),
        }],
        has_untracked_tools: true,
    }
}

fn rewind_actions() -> [ChatAction; 6] {
    [
        ChatAction::PreviewRewind { message: 3 },
        ChatAction::Rewind {
            message: 3,
            preview: rewind_preview(),
            prompt: None,
        },
        ChatAction::BeginRewind,
        ChatAction::RewindAgent(RewindTurns {
            thread_id: "thread".into(),
            before_turn_id: "turn-1".into(),
            latest_turn_id: "turn-2".into(),
        }),
        ChatAction::FinishRewind {
            from: Some(3),
            prompt: Some(RewoundPrompt {
                text: "hello again".into(),
                attachments: Vec::new(),
                send: true,
                keep: false,
            }),
        },
        ChatAction::KeepUnsent {
            text: "hello".into(),
            attachments: vec![file()],
        },
    ]
}

fn message_actions() -> Vec<ChatAction> {
    let send = |mode| ChatAction::Send {
        text: "hello".into(),
        attachments: vec![file()],
        mode,
        unasked: false,
    };
    let later = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    vec![
        ChatAction::Connect,
        send(SendMode::Next),
        send(SendMode::Steer),
        send(SendMode::At(later)),
        ChatAction::Send {
            text: "hello".into(),
            attachments: Vec::new(),
            mode: SendMode::Next,
            unasked: true,
        },
        ChatAction::SendQueued {
            id: 1,
            reject_plan: true,
        },
        ChatAction::Steer { id: 1 },
        ChatAction::EditQueued {
            id: 1,
            text: "hello".into(),
            attachments: vec![file()],
        },
        ChatAction::HoldQueued {
            id: Some(1),
            viewer: 7,
        },
        ChatAction::RemoveQueued { id: 1 },
        ChatAction::ClearQueue { keep: Some(1) },
        ChatAction::ResumeQueue,
        ChatAction::SettleSent {
            message: 3,
            again: true,
        },
        ChatAction::SendPlanned { id: 1 },
        ChatAction::CancelPlanned { id: None },
        ChatAction::Stop,
    ]
}

#[test]
fn chat_actions() -> TestResult {
    let kinds = kinds!(ChatAction:
        Connect Send SendQueued Steer EditQueued HoldQueued RemoveQueued ClearQueue ResumeQueue SettleSent
        SendPlanned CancelPlanned Stop AnswerPermission AnswerPlan SetOption OwnApproval PlanMode
        SwitchAccount SwitchProvider UseApiKey Rename Mark Delegate SetAttachments BeginPaste
        FinishPaste BeginRewind RewindAgent FinishRewind PreviewRewind Rewind KeepUnsent Note StopTask FollowTask
        StopSubagent CancelWakeup CancelLimitWait ReadUsage FolderTrusted TargetStatus
        EndTarget);
    let mut examples = message_actions();
    examples.extend([
        ChatAction::AnswerPermission {
            request_id: "ask".into(),
            option_id: "yes".into(),
        },
        ChatAction::AnswerPlan {
            request_id: "plan".into(),
            accepted: false,
            reason: Some("Smaller steps".into()),
        },
        ChatAction::SetOption {
            option_id: "effort".into(),
            value: "high".into(),
            only_chat: false,
        },
        ChatAction::SetOption {
            option_id: "effort".into(),
            value: "high".into(),
            only_chat: true,
        },
        ChatAction::OwnApproval {
            mode: ApprovalMode::AutoApprove,
        },
        ChatAction::PlanMode { plan: true },
        ChatAction::SwitchAccount {
            profile_id: "work".into(),
        },
        ChatAction::SwitchProvider {
            provider: ProviderId::Codex,
        },
        ChatAction::UseApiKey { use_key: true },
        ChatAction::Rename {
            title: "Greeting".into(),
        },
        ChatAction::Mark { marked: true },
        ChatAction::Delegate { enabled: true },
        ChatAction::SetAttachments {
            attachments: vec![file()],
        },
        ChatAction::BeginPaste { paste: 1 },
        ChatAction::FinishPaste {
            paste: 1,
            image: None::<AttachedImage>,
        },
        ChatAction::Note {
            text: "Opened with another agent".into(),
        },
        ChatAction::StopTask {
            task_id: "task".into(),
        },
        ChatAction::FollowTask {
            task_id: "task".into(),
        },
        ChatAction::StopSubagent {
            call_id: "call".into(),
        },
        ChatAction::CancelWakeup,
        ChatAction::CancelLimitWait,
        ChatAction::ReadUsage { only_unknown: true },
        ChatAction::FolderTrusted,
        ChatAction::TargetStatus {
            state: Phase::Lost,
            message: "No answer".into(),
        },
        ChatAction::EndTarget,
    ]);
    examples.extend(rewind_actions());
    check("chat_actions.json", &examples, &names(&kinds))
}

#[test]
fn answers() -> TestResult {
    let kinds = kinds!(Answer:
        Nothing Chat Titles Used Count Changed Account SignIn Once TurnEnded TaskEnded Transcripts Unloaded Remote RemoteState
        Routine RewindPreview Rewound ExternalProjects ExternalChats ImportedChats UndoneImport);
    let examples = vec![
        Answer::RewindPreview(rewind_preview()),
        Answer::Rewound {
            result: RewindResult {
                restored: vec!["/code/app/src/lib.rs".into()],
                skipped: 1,
                has_untracked_tools: true,
                late_conflicts: rewind_preview().conflicts,
            },
            sent: true,
        },
        Answer::Nothing,
        Answer::Chat(chat()),
        Answer::Titles(vec!["Greeting".into()]),
        Answer::Used(vec![(chat(), 1_700_000_000)]),
        Answer::Count(2),
        Answer::Changed(true),
        Answer::Account {
            label: "Work".into(),
            switched: true,
        },
        Answer::SignIn {
            asks_code: Some(true),
        },
        Answer::Once(Ok(Some("Fix the parser".into()))),
        Answer::Once(Err(EphemeralFailure::Error(ChatError::ToolRefused))),
        Answer::Once(Err(EphemeralFailure::Exited)),
        Answer::TurnEnded(TurnEnd {
            ok: false,
            cancelled: false,
            error: Some(ChatError::CliExited),
            final_text: "Half of it is done".into(),
            limited_until: Some(1_700_000_000),
        }),
        Answer::TaskEnded(BackgroundTaskState::Stopped),
        Answer::Transcripts(vec![Transcript {
            chat_id: chat(),
            updated_at_secs: Some(1_700_000_000),
            messages: vec![Arc::new(message())],
        }]),
        Answer::Unloaded {
            projects: vec![(project(), true)],
            error: Some(StoreError::DiskFull),
        },
        Answer::Remote(Some(serde_json::json!({"Ok": null}))),
        Answer::RemoteState(Some(Box::default())),
        Answer::Routine(Ok(RoutineAnswer::Saved {
            id: "routine-1".into(),
        })),
        Answer::Routine(Err(RoutineError::NeedsConfirmation)),
        Answer::ExternalProjects(vec![ExternalProject {
            path: project(),
            name: "example".into(),
            tools: vec![ExternalTool::ClaudeCode, ExternalTool::Antigravity],
            chat_count: 3,
            last_used_secs: 1_700_000_000,
        }]),
        Answer::ExternalChats(ExternalChatScan {
            chats: vec![ExternalChatCandidate {
                tool: ExternalTool::Codex,
                external_id: "thread-1".into(),
                title: "Refactor parser".into(),
                updated_at_secs: 1_700_000_000,
            }],
            unreadable: 1,
        }),
        Answer::ImportedChats(ImportChatsReport {
            project: project(),
            imported: vec![ImportedChatRecord {
                chat_id: chat(),
                tool: ExternalTool::ClaudeCode,
                message_count: 4,
            }],
            unreadable: 0,
        }),
        Answer::UndoneImport(UndoImportReport {
            removed: 1,
            kept: 0,
            failed: 1,
            failed_chat_ids: vec!["failed-chat".into()],
        }),
    ];
    check("answers.json", &examples, &names(&kinds))
}

#[test]
fn messages_to_the_logic() -> TestResult {
    let kinds = kinds!(ToLogic: Request Got Again Editor Terminal Answer Phone);
    let request = ToLogic::Request {
        number: 1,
        command: Command::RefreshCredits,
    };
    let examples = vec![
        request,
        ToLogic::Got(3),
        ToLogic::Again(3),
        ToLogic::Editor(vec![EditorChange::Moving(None)]),
        ToLogic::Terminal(vec![EditorChange::Environment(Env(Vec::new()))]),
        ToLogic::Answer {
            number: 1,
            answer: EditorAnswer::Restored(Ok(())),
        },
        ToLogic::Phone {
            number: 1,
            says: EditorSays::End,
        },
    ];
    check("to_logic.json", &examples, &names(&kinds))
}

/// Logs write commands with `{:?}`.
#[test]
fn logs_never_show_environments_or_sign_in_codes() {
    let mut chat = unattended();
    chat.env = Env(vec![("API_KEY".into(), "hunter2".into())]);
    let commands = [
        Command::StartUnattended(chat.clone()),
        Command::ContinueUnattended {
            project: project(),
            chat_id: self::chat(),
            provider: CLAUDE,
            profile_id: None,
            model: None,
            initial_config: None,
            prompt: "go on".into(),
            env: chat.env,
        },
        Command::SignInCode {
            provider: CLAUDE,
            code: Some(SignInCode("hunter2".into())),
        },
    ];
    for command in commands {
        let logged = format!("{command:?}");
        assert!(
            !logged.contains("hunter2") && !logged.contains("API_KEY"),
            "{logged}"
        );
    }
}
