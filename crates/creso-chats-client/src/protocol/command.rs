//! What a client can ask for, and the answers.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::{
    ApprovalMode, AttachedImage, ChatMessage, ContextAttachment, ProviderId, RewindPreview,
    RewindResult,
};
use creso_core::FolderMove;
use creso_extension_api::targets::Phase;
use creso_remote::{
    GitOverviewDto, PilotControl, RemoteCommand, RoutineAction, RoutineAnswer, RoutineError,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::PhoneCommand;
use super::import::{
    ExternalChatScan, ExternalProject, ImportChatsReport, ImportCommand, UndoImportReport,
};
use crate::ephemeral::{EphemeralRequest, EphemeralResult};
use crate::remote::RemoteChanges;
use crate::store::StoreError;
use crate::target::TargetInfo;
use crate::words::ChatError;

/// Something a client wants done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(
    windows,
    expect(
        clippy::large_enum_variant,
        reason = "paths are larger there, and few are held"
    )
)]
pub enum Command {
    /// `viewer` (a window) shows a project: its chats are loaded and stay loaded.
    OpenProject {
        project: PathBuf,
        viewer: u64,
    },
    /// `viewer` does not show the project any more. Its one-time requests end.
    CloseProject {
        project: PathBuf,
        viewer: u64,
    },
    /// The overview of `viewer` lists the chats of exactly these projects of this computer: they
    /// are loaded and stay loaded. Nobody sees more of a project because of that.
    ListProjects {
        projects: Vec<PathBuf>,
        viewer: u64,
    },
    /// Try again to load the chats of a project that could not be loaded, or to save the ones that
    /// are not saved.
    RetryStore {
        project: PathBuf,
    },
    /// Send the transcripts of exactly these chats of a project.
    ReadChats {
        project: PathBuf,
        chats: Vec<String>,
    },
    /// Read the transcripts of these chats once, for example to search them. Answer:
    /// [`Answer::Transcripts`].
    Transcripts {
        project: PathBuf,
        chats: Vec<String>,
    },
    /// Something with one chat.
    Chat {
        project: PathBuf,
        chat_id: String,
        action: ChatAction,
    },
    /// Start a chat. Answer: [`Answer::Chat`].
    Start {
        project: PathBuf,
        chat: StartChat,
    },
    /// When the open chats of a project were used last. Answer: [`Answer::Used`].
    LastUsed {
        project: PathBuf,
    },
    /// Keep an id free for a chat that starts later. Answer: [`Answer::Chat`].
    ReserveId {
        project: PathBuf,
        provider: ProviderId,
    },
    /// Move chats into the archive. Answer: [`Answer::Titles`] of those that are in it now.
    Archive {
        project: PathBuf,
        chats: Vec<String>,
        /// Leave out chats somebody wrote in: the client only lets go of an empty one, and
        /// another client may have started to use it.
        unused_only: bool,
    },
    /// Open an archived chat again. Answered once the chat runs, with [`Answer::Chat`].
    Restore {
        project: PathBuf,
        chat_id: String,
    },
    /// Stop opening an archived chat.
    CancelRestore {
        project: PathBuf,
        chat_id: String,
    },
    /// Delete archived chats for good. Answer: [`Answer::Count`].
    DeleteArchived {
        project: PathBuf,
        chats: Vec<String>,
    },
    /// Ask an agent once, without a chat. Answered when the agent is done, with
    /// [`Answer::Once`].
    AskOnce {
        project: PathBuf,
        viewer: u64,
        request: EphemeralRequest,
    },
    /// Give up the one-time request with this number.
    DropOnce {
        request: u64,
    },
    /// Start a chat nobody watches. Answer: [`Answer::Chat`].
    StartUnattended(UnattendedChat),
    /// Go on with the chat of an earlier unattended run, switching its provider, account, model,
    /// or start config in place when they differ.
    ContinueUnattended {
        project: PathBuf,
        chat_id: String,
        provider: ProviderId,
        /// Account profile (`None` = active profile).
        #[serde(default)]
        profile_id: Option<String>,
        /// Model (`None` = preferred model).
        #[serde(default)]
        model: Option<String>,
        /// Start config such as the thinking level (`None` = the workspace's preferred config).
        #[serde(default)]
        initial_config: Option<BTreeMap<String, String>>,
        prompt: String,
        env: Env,
    },
    /// End an unattended run before its turn ends.
    StopUnattended {
        project: PathBuf,
        chat_id: String,
    },
    /// Answered when the turn of a chat ends, with [`Answer::TurnEnded`]. With `own_limits` the
    /// client handles usage limits itself; otherwise the chat waits for the limit and goes on
    /// first.
    WatchTurn {
        project: PathBuf,
        chat_id: String,
        own_limits: bool,
    },
    /// The end of the turn does not matter any more.
    UnwatchTurn {
        project: PathBuf,
        chat_id: String,
    },
    /// Automatic `continue` waits that belong to Creso Pilot runs of this project.
    PilotWaits {
        project: PathBuf,
        accounts: Vec<(ProviderId, Option<String>)>,
    },
    /// Do not go on automatically after any usage limit.
    CancelLimitWaits,
    /// Stop everything that works in any chat. Planned messages stay planned.
    StopWork,
    /// Look for the CLIs of the enabled providers, or of `all`, unless they are known.
    DetectClis {
        all: bool,
    },
    /// Look for every CLI and its account again.
    RecheckClis {
        folder: Option<PathBuf>,
    },
    InstallCli {
        provider: ProviderId,
    },
    UpdateCli {
        provider: ProviderId,
    },
    /// Sign in to an account. Answer: [`Answer::SignIn`].
    SignIn {
        provider: ProviderId,
        profile_id: Option<String>,
    },
    /// The code the sign-in asked for, or `None` to give up the sign-in.
    SignInCode {
        provider: ProviderId,
        code: Option<SignInCode>,
    },
    /// Read a provider's models unless they are known. Answered when they are, or cannot be read.
    LoadModels {
        provider: ProviderId,
    },
    /// Read the reset credits of all accounts that may have changed.
    RefreshCredits,
    /// Use up a reset credit.
    RedeemCredit {
        profile_id: String,
        credit_id: Option<String>,
    },
    /// Whether an API key is stored.
    KeyStored {
        stored: bool,
    },
    /// Chats of an account that was signed out or removed start over.
    ResetAccount {
        profile_id: String,
    },
    /// Whether Codex may use the network.
    CodexNetwork {
        enabled: bool,
    },
    /// The approval mode of a project.
    ApprovalMode {
        project: PathBuf,
        mode: ApprovalMode,
    },
    /// Stop the idle agents of these projects and forget them, because their folders get other
    /// names. Answered once their chats are saved, with [`Answer::Unloaded`]. Refused while an
    /// agent works in one of them; then none is forgotten.
    Unload {
        projects: Vec<PathBuf>,
    },
    /// Load a project again after [`Self::Unload`], also when no window shows it.
    Load {
        project: PathBuf,
        /// It stays loaded for the Remote Companion.
        pinned: bool,
    },
    /// The folders of the unloaded `projects` are about to get other names, and maybe `folders`,
    /// in which their chats may run. Nothing may be renamed when this is refused.
    BeginMove {
        projects: Vec<FolderMove>,
        folders: Vec<FolderMove>,
    },
    /// Take the chats along to the folders that have other names since [`Self::BeginMove`]. Also
    /// when none has.
    FinishMove,
    /// Do something with the Remote Companion.
    Phone(PhoneCommand),
    /// Do what a paired phone asks for.
    Remote {
        command: Box<RemoteCommand>,
    },
    /// What the Remote Companion shows, if that changed since this client asked last. `git` is
    /// the state of the projects its windows show; `has_phones` whether one is connected.
    /// `again`: the client starts over and has nothing.
    RemoteState {
        git: BTreeMap<PathBuf, GitOverviewDto>,
        has_phones: bool,
        again: bool,
    },
    /// Press a button of Creso Pilot, which runs in an editor.
    Pilot {
        project: PathBuf,
        action: PilotControl,
    },
    /// Do something with a routine, which an editor runs. Answer: [`Answer::Routine`].
    Routine {
        project: PathBuf,
        action: RoutineAction,
    },
    /// Close the CLIs of chats that do nothing, except the one of `except` (project and chat).
    ParkIdle {
        except: Option<(PathBuf, String)>,
    },
    /// Discover, scan, import, or undo chats from external coding tools.
    Import(ImportCommand),
}

/// Something to do with a chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatAction {
    /// Start the CLI of the chat if it does not run.
    Connect,
    Send {
        text: String,
        attachments: Vec<ContextAttachment>,
        mode: SendMode,
        /// The agent may do everything for this message without asking.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unasked: bool,
    },
    /// Send a waiting message now, stopping the turn that runs. With `reject_plan` an open plan
    /// is rejected for it.
    SendQueued {
        id: u64,
        reject_plan: bool,
    },
    /// Give a waiting message to the turn that runs.
    Steer {
        id: u64,
    },
    EditQueued {
        id: u64,
        text: String,
        attachments: Vec<ContextAttachment>,
    },
    /// The user edits this waiting message (`None`: no more): it is not sent meanwhile.
    HoldQueued {
        id: Option<u64>,
        /// The window it is edited in. Every window holds back its own message.
        viewer: u64,
    },
    RemoveQueued {
        id: u64,
    },
    /// Drop all waiting messages but one.
    ClearQueue {
        keep: Option<u64>,
    },
    /// Go on with the waiting messages, also when they are paused.
    ResumeQueue,
    /// What to do with a message nobody knows to have arrived: send it again, or leave it as it is.
    SettleSent {
        message: u64,
        again: bool,
    },
    /// Send a planned message now.
    SendPlanned {
        id: u64,
    },
    /// Drop one planned message, or all.
    CancelPlanned {
        id: Option<u64>,
    },
    /// Stop the turn.
    Stop,
    AnswerPermission {
        request_id: String,
        option_id: String,
    },
    AnswerPlan {
        request_id: String,
        accepted: bool,
        reason: Option<String>,
    },
    SetOption {
        option_id: String,
        value: String,
        /// New chats of the project do not start with it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        only_chat: bool,
    },
    /// How this chat alone answers what its agent asks.
    OwnApproval {
        mode: ApprovalMode,
    },
    /// Claude Code's plan mode.
    PlanMode {
        plan: bool,
    },
    /// Run on another account. Answer: [`Answer::Account`].
    SwitchAccount {
        profile_id: String,
    },
    SwitchProvider {
        provider: ProviderId,
    },
    /// Run on the stored API key or on the account's sign-in. Answer: [`Answer::Changed`].
    UseApiKey {
        use_key: bool,
    },
    Rename {
        title: String,
    },
    Mark {
        marked: bool,
    },
    /// Whether the agent may delegate to others.
    Delegate {
        enabled: bool,
    },
    SetAttachments {
        attachments: Vec<ContextAttachment>,
    },
    /// An image is being read; the chat waits for it.
    BeginPaste {
        paste: u64,
    },
    /// The image of [`Self::BeginPaste`], or `None` when it cannot be read.
    FinishPaste {
        paste: u64,
        image: Option<AttachedImage>,
    },
    /// Lock the chat for a rewind.
    BeginRewind,
    /// Take the agent back. Answered when it is.
    RewindAgent(RewindTurns),
    /// Unlock the chat. With `from`, that message and all later ones leave it, and `prompt` goes
    /// on from there. Answer: [`Answer::Changed`], whether `prompt` was sent.
    FinishRewind {
        from: Option<u64>,
        prompt: Option<RewoundPrompt>,
    },
    /// What a rewind to before `message` does to files. Answer: [`Answer::RewindPreview`].
    PreviewRewind {
        message: u64,
    },
    /// Rewind the chat and its files to before `message`, where the files are, and go on with
    /// `prompt`. Answer: [`Answer::Rewound`], or [`Answer::RewindPreview`] when nothing was done
    /// because files changed since the user confirmed `preview`.
    Rewind {
        message: u64,
        preview: RewindPreview,
        prompt: Option<RewoundPrompt>,
    },
    /// Add a message that could not be sent after a rewind to the transcript as a note.
    KeepUnsent {
        text: String,
        attachments: Vec<ContextAttachment>,
    },
    /// Add a note to the transcript.
    Note {
        text: String,
    },
    StopTask {
        task_id: String,
    },
    /// Answered when a background task ends, with [`Answer::TaskEnded`].
    FollowTask {
        task_id: String,
    },
    StopSubagent {
        call_id: String,
    },
    CancelWakeup,
    CancelLimitWait,
    /// Read the usage of the account; with `only_unknown`, unless it is known.
    ReadUsage {
        only_unknown: bool,
    },
    /// The user trusts the folder now: try again.
    FolderTrusted,
    /// The place an extension provides for the agent reports its state.
    TargetStatus {
        state: Phase,
        message: String,
    },
    /// Close that place.
    EndTarget,
}

/// When a message is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendMode {
    /// Now, or after the turn that runs.
    Next,
    /// Into the turn that runs, or now.
    Steer,
    /// At this time.
    At(SystemTime),
}

/// A new chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartChat {
    pub provider: ProviderId,
    /// The account; `None`: the active one.
    pub profile_id: Option<String>,
    /// The model; `None`: the preferred one of the project.
    pub model: Option<String>,
    /// The thinking level; `None`: the preferred one of the project.
    pub thinking: Option<Thinking>,
    /// Runs in a target this client prepared.
    pub target: Option<StartTarget>,
    /// The first message.
    pub prompt: Option<String>,
    pub title: Option<String>,
    /// What this chat alone starts with.
    #[serde(default)]
    pub own: OwnStart,
}

/// What only one chat starts with: the preferences of its project stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnStart {
    /// The folder its agent works in, when it is not the one of the project.
    pub folder: Option<PathBuf>,
    /// The chat answers what its agent asks like this, not like its project.
    pub approval: Option<ApprovalMode>,
    /// Starts in plan mode, if the agent has one.
    pub plan: bool,
    /// The value of a thinking level, set once the agent told which ones there are.
    pub effort: Option<String>,
    /// Whether the agent may delegate to others.
    pub delegates: Option<bool>,
}

impl StartChat {
    /// A chat with everything as preferred.
    #[must_use]
    pub const fn new(provider: ProviderId) -> Self {
        Self {
            provider,
            profile_id: None,
            model: None,
            thinking: None,
            target: None,
            prompt: None,
            title: None,
            own: OwnStart {
                folder: None,
                approval: None,
                plan: false,
                effort: None,
                delegates: None,
            },
        }
    }
}

/// The target of a new chat. The client that prepared it reports what happens to it
/// ([`ChatAction::TargetStatus`]) and closes it once the chat does not need it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartTarget {
    /// The chat id reserved for it.
    pub chat_id: String,
    pub info: TargetInfo,
}

/// A thinking level: the option of the agent and its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thinking {
    pub option: String,
    pub value: String,
}

/// A chat that works without the user.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnattendedChat {
    /// Project whose agent panel shows the chat.
    pub project: PathBuf,
    /// Folder the CLI runs in.
    pub run_cwd: PathBuf,
    /// Agent CLI.
    pub provider: ProviderId,
    /// Account profile (`None` = active profile).
    pub profile_id: Option<String>,
    /// Model (`None` = preferred model).
    pub model: Option<String>,
    /// Start config such as the thinking level (`None` = the workspace's preferred config).
    pub initial_config: Option<BTreeMap<String, String>>,
    /// First prompt.
    pub prompt: String,
    /// Chat title.
    pub title: String,
    /// Run without permission prompts.
    pub full_auto: bool,
    /// Extra environment for the CLI.
    pub env: Env,
}

/// Without the prompt, which can be long and private.
impl fmt::Debug for UnattendedChat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("UnattendedChat")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

/// Environment variables for an agent. They may hold keys, so logs only say how many there are.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Env(pub Vec<(String, String)>);

impl fmt::Debug for Env {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Env({} hidden)", self.0.len())
    }
}

/// The code of a sign-in. Logs do not show it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SignInCode(pub String);

impl fmt::Debug for SignInCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SignInCode(hidden)")
    }
}

/// The part of an agent's history a rewind removes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewindTurns {
    pub thread_id: String,
    /// The first turn that goes.
    pub before_turn_id: String,
    /// The newest turn as the client knows it; the agent refuses when there is a newer one.
    pub latest_turn_id: String,
}

/// The edited message a rewound chat goes on with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewoundPrompt {
    pub text: String,
    pub attachments: Vec<ContextAttachment>,
    /// Send it, if the agent takes it.
    pub send: bool,
    /// Add it to the transcript as a note if it is not sent.
    pub keep: bool,
}

/// What a request that was done has to say.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Nothing,
    /// The id of a chat.
    Chat(String),
    Titles(Vec<String>),
    /// Chats by id with the Unix time of their last use.
    Used(Vec<(String, u64)>),
    Count(usize),
    /// Whether anything changed.
    Changed(bool),
    /// The label of the account a chat runs on, and whether the chat had to start again for it.
    Account {
        label: String,
        switched: bool,
    },
    /// How a sign-in goes on: in the browser, or with a code to enter. `None`: another task of
    /// the CLI runs.
    SignIn {
        asks_code: Option<bool>,
    },
    Once(EphemeralResult),
    TurnEnded(TurnEnd),
    TaskEnded(creso_agents::BackgroundTaskState),
    Transcripts(Vec<Transcript>),
    RewindPreview(RewindPreview),
    /// What a rewind did, and whether the message to go on with was sent.
    Rewound {
        result: RewindResult,
        sent: bool,
    },
    /// The projects that were loaded, and whether each was pinned for the Remote Companion.
    Unloaded {
        projects: Vec<(PathBuf, bool)>,
        /// Why not all of their chats are saved.
        error: Option<StoreError>,
    },
    /// The answer for the phone, if it waits for one.
    Remote(Option<Value>),
    /// What became of a routine action.
    Routine(Result<RoutineAnswer, RoutineError>),
    /// What the Remote Companion shows. `None`: nothing changed.
    RemoteState(Option<Box<RemoteChanges>>),
    /// Local projects found across Claude Code, Codex, and Antigravity.
    ExternalProjects(Vec<ExternalProject>),
    /// Unimported external chats found for one project.
    ExternalChats(ExternalChatScan),
    /// Summary of an external chat import batch.
    ImportedChats(ImportChatsReport),
    /// Summary of undoing an external chat import batch.
    UndoneImport(UndoImportReport),
}

/// What was written in a chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transcript {
    pub chat_id: String,
    /// Unix time of the last change, when known.
    pub updated_at_secs: Option<u64>,
    pub messages: Vec<Arc<ChatMessage>>,
}

/// How the turn of a watched chat ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnEnd {
    /// The provider answered without an error.
    pub ok: bool,
    /// The user stopped the turn.
    pub cancelled: bool,
    /// Why the turn failed or the CLI exited.
    pub error: Option<ChatError>,
    /// Text of the last assistant message.
    pub final_text: String,
    /// Unix time until which the account's quota is used up, when known.
    pub limited_until: Option<u64>,
}
