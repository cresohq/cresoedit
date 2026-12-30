//! What the logic reports.

use std::path::PathBuf;
use std::sync::Arc;

use creso_agents::{
    AgentCommand, AgentPlan, ApprovalMode, ArchivedChat, ChatMessage, CodexCheckpoint,
    PermissionRequest, ProviderId, ResetCredits, ResetOutcome, ResetTimeSource, ToolCallInfo,
};
use serde::{Deserialize, Serialize};

use crate::chat::{ChatInfo, InfoChange, Step};
use crate::clis::Clis;
use crate::credits::RedeemError;
use crate::models::ModelFetch;
use crate::project::{HiddenWork, StoreLoadState};
use crate::store::{StoreError, StoreProblem};

use super::{AboutComputer, PhoneStatus};

/// Something that changed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Project {
        project: PathBuf,
        change: ProjectChange,
    },
    Chat {
        project: PathBuf,
        chat_id: String,
        change: ChatChange,
    },
    /// The agent CLIs of the computer.
    Clis(Arc<Clis>),
    /// The models of a provider.
    Models {
        provider: ProviderId,
        models: ModelFetch,
    },
    /// Whether an API key is stored; `None` while that was not read.
    KeyStored(Option<bool>),
    /// The reset credits of an account.
    Credits {
        profile_id: String,
        credits: CreditsInfo,
    },
    /// The chats a newer version of the manager waits for; `None` when none waits.
    NewVersion(Option<Vec<HoldsUp>>),
    /// The Remote Companion.
    Phone(PhoneStatus),
    /// An installation, an update, or a sign-in of a CLI ended.
    CliNotice { success: bool, message: String },
    /// The computer that runs the chats, for a program on another one.
    Computer(Box<AboutComputer>),
    /// The usage limit of an account is gone.
    LimitLifted {
        account: LimitResetAccount,
        lift: LimitLift,
    },
}

/// A chat a newer version of the manager waits for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldsUp {
    pub project: PathBuf,
    pub chat_id: String,
    pub title: String,
    /// Its agent waits for an answer of the user.
    pub asks: bool,
}

/// Something that changed in a project.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectChange {
    /// The logic does not hold the project any more.
    Closed,
    /// How far its chats are loaded, and why they could not be.
    Loaded {
        state: StoreLoadState,
        error: Option<StoreError>,
    },
    /// What the user has to hear about the saved chats.
    Problems(Arc<[StoreProblem]>),
    /// The chats in their order; chats that are not in it are gone.
    Chats(Vec<String>),
    /// What hidden sessions do.
    Hidden(HiddenWork),
    /// Archived chats that are being opened.
    Restoring(Vec<RestoringChat>),
    /// The archive, newest first.
    Archive(Arc<[ArchivedChat]>),
    /// The slash commands a provider reported here last.
    Commands {
        provider: ProviderId,
        commands: Arc<[AgentCommand]>,
    },
    /// Whether the folder exists.
    FolderExists(bool),
    /// How the chats without a mode of their own answer what their agents ask.
    Approval(ApprovalMode),
    /// Another client asks to show this chat.
    Select(String),
}

/// An archived chat on its way back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoringChat {
    pub chat_id: String,
    /// Its CLI starts; the chat can still be cancelled.
    pub connecting: bool,
    /// What the agent asks meanwhile.
    pub permission: Option<PermissionRequest>,
    pub plan: Option<AgentPlan>,
}

/// Something that changed in a chat.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatChange {
    /// The first state of a chat, without its transcript.
    New(Box<ChatInfo>),
    Info(Vec<InfoChange>),
    /// What the running turn does.
    Step(Step),
    /// How many messages the chat has.
    MessageCount(usize),
    /// The whole transcript, for a chat the client reads now.
    Transcript(Vec<Arc<ChatMessage>>),
    /// The transcript is not sent any more.
    NotRead,
    /// Only the first messages stay.
    Keep(usize),
    /// A new message at the end, or the new state of the one with this id.
    Message(Arc<ChatMessage>),
    /// Text that was added to a message.
    Text {
        id: u64,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        thinking: String,
    },
    /// Anything but the text of a message that is being written.
    Update(Box<MessageUpdate>),
    /// A message is complete.
    Complete {
        id: u64,
        /// [`ChatMessage::answer_start`]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer_start: Option<usize>,
        /// The message itself, when both sides are in one program and can share it. The changes
        /// before this one say the same.
        #[serde(skip)]
        shared: Option<Arc<ChatMessage>>,
    },
    /// A client sent something from elsewhere: show the end of the transcript.
    ShowEnd,
}

/// Parts of a message that is being written, without its text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageUpdate {
    pub id: u64,
    /// Tool calls that are new or changed, with their place in the message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<(usize, ToolCallInfo)>,
    pub plan: Option<AgentPlan>,
    pub checkpoint: Option<CodexCheckpoint>,
}

/// The reset credits of an account and what happens with them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreditsInfo {
    /// Latest known credits (`None` = not read yet, or the account reports none).
    pub credits: Option<ResetCredits>,
    /// A redemption runs.
    pub redeeming: bool,
    /// Result of the last redemption.
    pub result: Option<Result<ResetOutcome, RedeemError>>,
}

/// An account whose usage limit was lifted: the provider and the resolved profile id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LimitResetAccount {
    /// Agent CLI.
    pub provider: ProviderId,
    /// Account profile id (never "the active one": resolved before).
    pub profile_id: String,
}

/// How an account's limit was lifted, which decides the chats that continue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitLift {
    /// A reset credit was redeemed: every chat waiting on the account continues.
    Redeemed,
    /// A read showed no full quota window before the reset time. Only chats whose wait came
    /// from the account's quota windows continue; a limit known only from an error message may
    /// not show in the windows, and continuing would just hit it again.
    Early,
}

impl LimitLift {
    /// `true` when a chat waiting with a reset time from `source` continues.
    #[must_use]
    pub fn releases(self, source: ResetTimeSource) -> bool {
        self == Self::Redeemed || source == ResetTimeSource::UsageSnapshot
    }
}
