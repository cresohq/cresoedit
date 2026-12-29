//! What the chat logic says: errors and the texts it writes into chats, as codes with details.
//!
//! The logic only looks at the codes. [`ChatError::text`] and [`ChatText::text`] give the words for
//! the reader: the program sets them once with [`set_wording`] (the editor uses the language of its
//! interface). Without that, and for logs and agents, the words are the English ones of `Display`.

use std::fmt;
use std::sync::OnceLock;

use creso_agents::{AgentError, ProviderId};
use serde::{Deserialize, Serialize};

use crate::store::StoreError;

/// How a program words what the core says.
#[derive(Debug, Clone, Copy)]
pub struct Wording {
    /// The words for an error.
    pub error: fn(&ChatError) -> String,
    /// The words for any other text.
    pub text: fn(&ChatText) -> String,
}

static WORDING: OnceLock<Wording> = OnceLock::new();

/// Uses `wording` for everything the core says to a reader. Only the first call counts.
pub fn set_wording(wording: Wording) {
    WORDING.get_or_init(|| wording);
}

/// Why something with a chat did not work.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatError {
    /// The words of the agent or of another part, shown as they are.
    Message(String),
    /// The chats of this program are not set up.
    RegistryUnavailable,
    /// The chat manager does not run, so nothing can be done with the chats.
    ManagerUnavailable,
    /// The chat manager ended before it answered. Whether it did what it was asked is unknown.
    ManagerLost,
    /// The other computer cannot be reached at the moment.
    ComputerNotReachable,
    /// The connection to the other computer was lost before it answered, and it does not know the
    /// request any more. Whether it was done is unknown.
    ComputerLost,
    /// The message is longer than the other computer takes.
    TooLarge,
    /// The other computer does not make this project available to paired devices any more.
    NotAvailable,
    /// The other computer does not take approvals from paired devices.
    ApprovalsOff,
    /// No editor is open that could do this.
    NeedsEditor,
    /// Only the computer itself can do this, not one that is connected to it.
    OnlyThere,
    /// A path is no text (UTF-8), and the chats cannot use it.
    PathNotText,
    /// The accounts of this program are not set up.
    ProfilesUnavailable,
    /// The state of the agent CLIs is not set up.
    CliServiceUnavailable,
    /// No project with this ID is open.
    ProjectNotFound,
    /// The project folder is being renamed.
    ProjectMoving,
    /// The chat was closed or archived.
    ChatNotOpen,
    /// The chat to give another provider was closed or archived.
    ChatGone,
    /// The chat was closed while something waited for its turn.
    ChatClosed,
    /// The provider is turned off in Settings.
    ProviderDisabled(ProviderId),
    /// The provider's CLI is missing.
    CliNotFound(ProviderId),
    /// The CLI to sign in with or to restore a chat is missing.
    CliNotInstalled(ProviderId),
    /// The provider of an unattended chat is turned off in Settings.
    AutomationProviderDisabled(ProviderId),
    /// The CLI of an unattended chat is missing.
    AutomationCliMissing(ProviderId),
    /// The provider to switch to is turned off or its CLI is missing.
    ProviderUnavailable(ProviderId),
    /// The CLI did not start.
    StartFailed {
        provider: ProviderId,
        reason: String,
    },
    /// The CLI of a dormant chat did not start.
    ReconnectFailed {
        provider: ProviderId,
        reason: String,
    },
    /// The CLI did not start under the account the chat switched to.
    AccountReconnectFailed { profile: String, reason: String },
    /// Switching the account failed for this reason.
    SwitchFailed(Box<Self>),
    /// The provider has no accounts to choose from.
    NoAccounts(ProviderId),
    /// No account has this ID.
    AccountNotFound(String),
    /// The account belongs to another provider.
    AccountOfOtherProvider {
        profile: String,
        provider: ProviderId,
    },
    /// The chat is busy: its account cannot change now.
    TurnRunning,
    /// The chat is busy: its provider cannot change now.
    TurnRunningProvider,
    /// No API key is stored.
    NoApiKey,
    /// The credential store could not be read.
    ApiKeyUnreadable,
    /// The account the chat used no longer exists: the user picks another one.
    AccountGone,
    /// The chat's custom server does not have the API its provider needs.
    ServerLacksApi {
        server: String,
        provider: ProviderId,
    },
    /// The archive has no such chat.
    ArchivedChatNotFound,
    /// The archived chat changed or went away while it was restored.
    ArchivedChatGone,
    /// The archived chat is being restored already.
    AlreadyRestoring,
    /// The file of the archived chat could not be read.
    ArchiveUnreadable(String),
    /// The CLI for the archived chat did not start.
    ArchiveStartFailed(String),
    /// The user stopped restoring the chat.
    RestoreCancelled,
    /// The CLI ended, with this exit code, before it had loaded the chat.
    RestoreExited(Option<i32>),
    /// An agent works in the project, or something in it is not finished.
    ProjectBusy,
    /// The CLI ended before the turn did.
    CliExited,
    /// The message was not sent because it could not be saved. It waits in the queue.
    NotSaved(StoreError),
    /// A hidden session asked for a tool and gave no way to refuse it.
    ToolRefused,
    /// The request is not open any more: somebody answered it, or the agent withdrew it.
    AlreadyAnswered,
    /// Setup changes can only be applied while an editor is open.
    SetupNeedsEditor,
    /// Some of these setup changes cannot be confirmed from a phone.
    SetupOnComputer,
    /// The agent takes no images.
    ImagesUnsupported,
    /// The prompt was not sent, and the agent gave no reason.
    NotConnected,
    /// An unattended turn needs a prompt.
    EmptyPrompt,
    /// The chat of the earlier run is not open.
    RunChatInactive,
    /// The chat of the earlier run uses this other provider.
    RunChatProvider(ProviderId),
    /// The agent of the earlier run works in its chat, or asks something.
    RunChatBusy,
    /// Messages wait in the chat of the earlier run.
    RunChatQueue,
    /// The unattended prompt was not sent, and the agent gave no reason.
    PromptNotSent,
    /// The target lies inside the project, or the project inside it.
    TargetInsideProject,
    /// The target has no usable folder.
    TargetInvalid,
    /// The project has no commit a target could start from.
    TargetNeedsCommit,
    /// The target of the chat does not run.
    TargetUnavailable,
}

impl ChatError {
    /// The words for the reader.
    #[must_use]
    pub fn text(&self) -> String {
        WORDING
            .get()
            .map_or_else(|| self.to_string(), |wording| (wording.error)(self))
    }

    /// Whether an unattended chat cannot use its provider: it is turned off or its CLI is missing.
    #[must_use]
    pub const fn is_provider_unavailable(&self) -> bool {
        matches!(
            self,
            Self::AutomationProviderDisabled(_) | Self::AutomationCliMissing(_)
        )
    }
}

impl std::error::Error for ChatError {}

impl From<AgentError> for ChatError {
    fn from(err: AgentError) -> Self {
        Self::Message(err.to_string())
    }
}

impl fmt::Display for ChatError {
    #[expect(clippy::too_many_lines, reason = "one arm per error")]
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        const PICK: &str = "Pick an account in the account menu at the top of the chat to \
            continue; the conversation so far will be sent with your next message.";
        match self {
            Self::Message(message) => formatter.write_str(message),
            Self::RegistryUnavailable => formatter.write_str("Agent registry unavailable."),
            Self::ManagerUnavailable => formatter.write_str("The chat manager is not running."),
            Self::ManagerLost => formatter.write_str(
                "The chat manager ended unexpectedly. If your last step is missing in the chat, \
                do it again.",
            ),
            Self::ComputerNotReachable => {
                formatter.write_str("The other computer is not reachable. Try again when it is.")
            }
            Self::ComputerLost => formatter.write_str(
                "The connection to the other computer was lost. Check in the chat whether your \
                last step arrived before you do it again.",
            ),
            Self::NotAvailable => formatter.write_str(
                "The other computer does not make this project available to paired devices.",
            ),
            Self::TooLarge => formatter.write_str(
                "The message is too large for the other computer. Send fewer or smaller images.",
            ),
            Self::ApprovalsOff => formatter.write_str(
                "The other computer does not allow remote approvals (Settings → Remote there).",
            ),
            Self::NeedsEditor => formatter.write_str(
                "CresoEdit has to be open on the other computer for this. Open it there first.",
            ),
            Self::OnlyThere => formatter.write_str("This only works on the other computer itself."),
            Self::PathNotText => formatter.write_str(
                "The name of this file or folder contains characters that are not valid (no \
                UTF-8), so chats cannot use it.",
            ),
            Self::ProfilesUnavailable => formatter.write_str("Agent profiles unavailable."),
            Self::CliServiceUnavailable => formatter.write_str("CLI service unavailable."),
            Self::ProjectNotFound => formatter.write_str("Workspace not found."),
            Self::ProjectMoving => {
                formatter.write_str("The project folder is being renamed. Try again in a moment.")
            }
            Self::ChatNotOpen => formatter.write_str("This chat is no longer open."),
            Self::ChatGone => formatter.write_str("Chat is no longer open."),
            Self::ChatClosed => formatter.write_str("The chat was closed."),
            Self::ProviderDisabled(provider) => write!(
                formatter,
                "{provider} is disabled — enable it in Settings → Providers.",
                provider = provider.display_name()
            ),
            Self::CliNotFound(provider) => write!(
                formatter,
                "{provider} CLI is not installed yet — install it in Settings → Providers.",
                provider = provider.display_name()
            ),
            Self::CliNotInstalled(provider) => write!(
                formatter,
                "{provider} CLI is not installed yet.",
                provider = provider.display_name()
            ),
            Self::AutomationProviderDisabled(provider) => write!(
                formatter,
                "{provider} is disabled in Settings → Providers.",
                provider = provider.display_name()
            ),
            Self::AutomationCliMissing(provider) => write!(
                formatter,
                "{provider} CLI is not installed.",
                provider = provider.display_name()
            ),
            Self::ProviderUnavailable(provider) => write!(
                formatter,
                "{provider} is unavailable.",
                provider = provider.display_name()
            ),
            Self::StartFailed { provider, reason } => write!(
                formatter,
                "Failed to start {provider}: {reason}",
                provider = provider.display_name()
            ),
            Self::ReconnectFailed { provider, reason } => write!(
                formatter,
                "Failed to reconnect {provider}: {reason}",
                provider = provider.display_name()
            ),
            Self::AccountReconnectFailed { profile, reason } => {
                write!(formatter, "Failed to reconnect under “{profile}”: {reason}")
            }
            Self::SwitchFailed(reason) => write!(formatter, "Failed to switch account: {reason}"),
            Self::NoAccounts(provider) => write!(
                formatter,
                "{provider} has no accounts to switch between.",
                provider = provider.display_name()
            ),
            Self::AccountNotFound(id) => write!(formatter, "Account profile “{id}” was not found."),
            Self::AccountOfOtherProvider { profile, provider } => write!(
                formatter,
                "Account “{profile}” does not belong to {provider}.",
                provider = provider.display_name()
            ),
            Self::TurnRunning => {
                formatter.write_str("Wait until the current turn finishes, then switch again.")
            }
            Self::TurnRunningProvider => {
                formatter.write_str("Finish the current turn before switching providers.")
            }
            Self::NoApiKey => {
                formatter.write_str("No API key is stored. Set one in Settings → Providers.")
            }
            Self::ApiKeyUnreadable => formatter.write_str("The stored API key could not be read."),
            Self::ArchivedChatNotFound => formatter.write_str("Archived chat not found."),
            Self::ArchivedChatGone => formatter.write_str("Archived chat is no longer available."),
            Self::AlreadyRestoring => formatter.write_str("This chat is already being restored."),
            Self::ArchiveUnreadable(reason) => {
                write!(formatter, "Failed to load archived chat: {reason}")
            }
            Self::ArchiveStartFailed(reason) => {
                write!(formatter, "Failed to resume archived chat: {reason}")
            }
            Self::RestoreCancelled => {
                formatter.write_str("Restoring the archived chat was cancelled.")
            }
            Self::ProjectBusy => formatter.write_str(
                "The project is busy. Wait until its agents, Creso Pilot, routines, saves, and Git \
                operations are done, or stop them, then try again.",
            ),
            Self::CliExited => formatter.write_str("The agent CLI exited."),
            Self::NotSaved(reason) => write!(
                formatter,
                "The message was not sent because it could not be saved: {reason}. It waits in the queue."
            ),
            Self::ToolRefused => formatter.write_str(
                "The agent asked to use a tool without offering a way to decline, so the request \
                was stopped.",
            ),
            Self::AlreadyAnswered => formatter.write_str("This request was already answered."),
            Self::SetupNeedsEditor => formatter
                .write_str("CresoEdit is closed on the computer. Open it there to apply changes."),
            Self::SetupOnComputer => {
                formatter.write_str("These changes can only be confirmed on the computer.")
            }
            Self::ImagesUnsupported => {
                formatter.write_str("This agent does not accept image attachments.")
            }
            Self::NotConnected => formatter
                .write_str("The agent is not connected. Open the chat in CresoEdit and try again."),
            Self::EmptyPrompt => formatter.write_str("The automatic prompt is empty."),
            Self::RunChatInactive => {
                formatter.write_str("The chat of the earlier run is not active.")
            }
            Self::RunChatProvider(provider) => write!(
                formatter,
                "The earlier chat runs {chat_provider}.",
                chat_provider = provider.display_name()
            ),
            Self::RunChatBusy => formatter.write_str("The agent of the earlier chat still works."),
            Self::RunChatQueue => formatter.write_str("Messages wait in the earlier chat."),
            Self::PromptNotSent => formatter.write_str("The prompt could not be sent."),
            Self::TargetInsideProject => {
                formatter.write_str("Target must be separate from the local project.")
            }
            Self::TargetInvalid => formatter.write_str("Invalid target location"),
            Self::TargetNeedsCommit => {
                formatter.write_str("Commit the project before using a target.")
            }
            Self::TargetUnavailable => formatter.write_str("Target not available"),
            Self::AccountGone => write!(
                formatter,
                "The account profile this chat used is gone. {PICK}"
            ),
            Self::ServerLacksApi { server, provider } => write!(
                formatter,
                "“{server}” does not have the API {provider} needs (see Settings → Providers). \
                {PICK}",
                provider = provider.display_name()
            ),
            Self::RestoreExited(None) => {
                formatter.write_str("Agent exited before restoring the chat.")
            }
            Self::RestoreExited(Some(code)) => write!(
                formatter,
                "Agent exited with code {code} before restoring the chat."
            ),
        }
    }
}

/// A text the core writes into a chat or hands to a view.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatText {
    /// The user stopped the turn.
    StoppedByUser,
    /// The program ended while the agent was working.
    AnswerInterrupted,
    /// The agent started while no editor was open that knows its project.
    StartedWithoutEditor,
    /// The CLI could not continue the earlier session.
    ResumeFailed(ProviderId),
    /// The chat moved to another provider.
    ProviderSwitched { from: ProviderId, to: ProviderId },
    /// The chat moved to another account on the same provider.
    AccountSwitched { from: String, to: String },
    /// The chat now uses the stored API key.
    RunsOnApiKey,
    /// The chat now uses the sign-in of its account.
    RunsOnSignIn,
    /// Heading of an edited prompt that was not sent.
    UnsentRewindPrompt,
    /// Heading of the agent's task list.
    Tasks,
    /// Label of the pasted image with this number.
    Screenshot(usize),
    /// Label of the image from the phone with this number.
    Image(usize),
    /// Label of a skill with this many lines.
    Skill { name: String, lines: usize },
    /// The target of a chat does not run.
    TargetUnavailable,
    /// The target of a chat went away.
    TargetDisconnected,
    /// The choice of the stored API key.
    ApiKey,
    /// The choice of the stored API key while none is stored.
    ApiKeyMissing,
    /// An account without a name.
    Account,
    /// The CLI is being installed.
    Installing(ProviderId),
    /// The CLI is being updated.
    Updating(ProviderId),
    /// The user signs in to an account.
    SigningIn(ProviderId),
}

impl ChatText {
    /// The words for the reader.
    #[must_use]
    pub fn text(&self) -> String {
        WORDING
            .get()
            .map_or_else(|| self.to_string(), |wording| (wording.text)(self))
    }
}

impl fmt::Display for ChatText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StoppedByUser => formatter.write_str("Stopped by user."),
            Self::AnswerInterrupted => formatter.write_str(
                "This answer was interrupted: CresoEdit or its chat manager ended while the agent was working.",
            ),
            Self::StartedWithoutEditor => formatter.write_str(
                "This chat started without an editor that has its project open: the project's environment and the tools of extensions are missing.",
            ),
            Self::ResumeFailed(provider) => write!(
                formatter,
                "{provider} could not continue the earlier conversation and started a new session. \
                The conversation so far will be sent with your next message.",
                provider = provider.display_name()
            ),
            Self::ProviderSwitched { from, to } => write!(
                formatter,
                "Switched from {previous_provider} to {provider}.",
                previous_provider = from.display_name(),
                provider = to.display_name()
            ),
            Self::AccountSwitched { from, to } => {
                write!(formatter, "Switched account from {from} to {to}.")
            }
            Self::UnsentRewindPrompt => formatter.write_str("Unsent replacement prompt"),
            Self::Tasks => formatter.write_str("Tasks"),
            Self::Screenshot(number) => write!(formatter, "Screenshot {number}"),
            Self::Image(number) => write!(formatter, "Image {number}"),
            Self::Skill { name, lines: 1 } => write!(formatter, "{name} (1 line)"),
            Self::Skill { name, lines } => write!(formatter, "{name} ({lines} lines)"),
            Self::TargetUnavailable => formatter.write_str("Target not available"),
            Self::TargetDisconnected => formatter.write_str("Target disconnected"),
            Self::ApiKey => formatter.write_str("API key"),
            Self::ApiKeyMissing => formatter.write_str("API key (none stored)"),
            Self::Account => formatter.write_str("Account"),
            Self::Installing(provider) => write!(
                formatter,
                "Installing {provider}…",
                provider = provider.display_name()
            ),
            Self::Updating(provider) => write!(
                formatter,
                "Updating {provider}…",
                provider = provider.display_name()
            ),
            Self::SigningIn(provider) => write!(
                formatter,
                "Signing into {provider}…",
                provider = provider.display_name()
            ),
            Self::RunsOnApiKey => formatter.write_str("This chat now runs on the stored API key."),
            Self::RunsOnSignIn => {
                formatter.write_str("This chat now runs on the account's sign-in.")
            }
        }
    }
}
