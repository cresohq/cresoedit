//! What the delegation logic needs from the program it runs in (the desktop app, a terminal
//! chat): the open sessions, the settings, and a few actions.
//!
//! The logic never keeps a borrow of the host across an action, so an action may call back into
//! this module.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use creso_core::agent_delegation::AgentDelegationSettings;

use super::{DelegationBook, DelegationKnowledge, SessionDelegation};
use crate::{
    AgentError, AgentProfilesConfig, AgentRunState, ApprovalMode, ChatMessage, ConfigOption,
    LocalSessionId, PermissionRequest, ProviderId, SessionLaunchSpec, ToolCallInfo, UsageSnapshot,
};

/// A timer the host runs for the delegation logic. When it fires, the host calls
/// [`on_timer`](super::on_timer).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Timer {
    /// Time limit of a run.
    Run(u64),
    /// How long the session of a finished run stays open for follow-ups.
    Session(u64),
    /// Longest time a `wait_for_tasks` call waits.
    Wait(u64),
}

/// A hidden subagent session the host adds once its CLI starts.
pub struct ChildSession {
    /// Chat whose current message started the run.
    pub parent_chat_id: String,
    /// Session title.
    pub title: String,
    /// First prompt, sent once the agent is connected.
    pub prompt: String,
    /// Approvals are granted without asking.
    pub full_auto: bool,
    /// The approval mode the delegating chat has instead of its project's.
    pub approval: Option<ApprovalMode>,
    /// Extra environment of the delegating chat, without what the host adds to every launch.
    pub run_env: Vec<(String, String)>,
}

impl std::fmt::Debug for ChildSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ChildSession")
            .field("parent_chat_id", &self.parent_chat_id)
            .field("full_auto", &self.full_auto)
            .field("approval", &self.approval)
            .finish_non_exhaustive()
    }
}

/// One open session, a chat or a hidden subagent.
pub trait DelegationSession {
    /// Id of the live session.
    fn local_id(&self) -> LocalSessionId;
    /// Id the chat is saved under.
    fn chat_id(&self) -> &str;
    /// Not a chat the user sees.
    fn is_hidden(&self) -> bool;
    /// Agent CLI.
    fn provider(&self) -> ProviderId;
    /// Account profile.
    fn profile_id(&self) -> Option<&str>;
    /// The chat's own "Use API key" choice.
    fn api_key_choice(&self) -> Option<bool>;
    /// Working directory.
    fn cwd(&self) -> &Path;
    /// Extra environment of an unattended chat.
    fn run_env(&self) -> &[(String, String)];
    /// Unattended chat that approves everything.
    fn full_auto(&self) -> bool;
    /// The approval mode the chat has instead of its project's.
    fn approval(&self) -> Option<ApprovalMode>;
    /// The chat works on another machine, where it cannot delegate.
    fn is_remote(&self) -> bool;
    /// Its CLI runs.
    fn is_connected(&self) -> bool;
    /// Whether the CLI has the delegation tools.
    fn has_delegation_tools(&self) -> bool;
    /// Current state.
    fn run_state(&self) -> AgentRunState;
    /// Changes the current state.
    fn set_run_state(&mut self, state: AgentRunState);
    /// A turn started and has not ended.
    fn is_turn_running(&self) -> bool;
    /// Nothing else is about to happen in the idle chat: no queued prompt and no rewind.
    fn is_free_for_prompt(&self) -> bool;
    /// A plan waits for the user.
    fn has_pending_plan(&self) -> bool;
    /// The CLI must stay open for background tasks or a wake-up.
    fn keeps_alive(&self, now: SystemTime) -> bool;
    /// Error of the last turn.
    fn last_error(&self) -> Option<String>;
    /// Usage and cost so far.
    fn usage(&self) -> &UsageSnapshot;
    /// The conversation.
    fn messages(&self) -> &[Arc<ChatMessage>];
    /// The conversation, to update a subagent card.
    fn messages_mut(&mut self) -> &mut [Arc<ChatMessage>];
    /// Adds a tool call to the reply being written.
    fn add_call(&mut self, call: ToolCallInfo);
    /// The permission prompt shown.
    fn permission(&self) -> Option<&PermissionRequest>;
    /// Replaces the permission prompt shown; prompts waiting behind it stay.
    fn set_permission(&mut self, request: Option<PermissionRequest>);
    /// Removes an answered prompt and shows the next one. Returns whether it was known.
    fn settle_permission(&mut self, request_id: &str) -> bool;
    /// Delegation state.
    fn delegation(&self) -> &SessionDelegation;
    /// Delegation state, to change it.
    fn delegation_mut(&mut self) -> &mut SessionDelegation;
}

/// The program that owns the sessions.
pub trait DelegationHost {
    /// Its session type.
    type Session: DelegationSession;

    /// Current time.
    fn now(&self) -> Instant {
        Instant::now()
    }
    /// Current wall-clock time.
    fn time(&self) -> SystemTime {
        SystemTime::now()
    }
    /// The runs, once there was one.
    fn book(&self) -> Option<&DelegationBook>;
    /// The runs, created on first use.
    fn book_mut(&mut self) -> &mut DelegationBook;
    /// What is known about targets, once there is something.
    fn knowledge(&self) -> Option<&DelegationKnowledge>;
    /// What is known about targets, created on first use.
    fn knowledge_mut(&mut self) -> &mut DelegationKnowledge;
    /// Current delegation settings.
    fn settings(&self) -> Option<&AgentDelegationSettings>;
    /// Providers and accounts; `None` while no session can start.
    fn profiles(&self) -> Option<&AgentProfilesConfig>;
    /// The CLI of `provider`, when it is installed.
    fn binary(&self, provider: ProviderId) -> Option<PathBuf>;
    /// Effort options `provider` reported for `model` (`None`: its default model), from what is
    /// already known: never starts a CLI. Empty while nothing is known.
    fn thought_options(&self, provider: ProviderId, model: Option<&str>) -> Vec<ConfigOption>;
    /// Environment for a CLI in `project`, with a chat's `own` variables.
    fn launch_env(&self, project: &Path, own: &[(String, String)]) -> Vec<(String, String)>;

    /// Open sessions of `project`.
    fn sessions(&self, project: &Path) -> &[Self::Session];
    /// Session `local_id` of `project`, to change it.
    fn session_mut(
        &mut self,
        project: &Path,
        local_id: LocalSessionId,
    ) -> Option<&mut Self::Session>;
    /// Session `local_id` of `project`.
    fn session(&self, project: &Path, local_id: LocalSessionId) -> Option<&Self::Session> {
        self.sessions(project)
            .iter()
            .find(|session| session.local_id() == local_id)
    }
    /// Chat `chat_id` of `project`, when it is open.
    fn chat(&self, project: &Path, chat_id: &str) -> Option<&Self::Session> {
        self.sessions(project)
            .iter()
            .find(|session| !session.is_hidden() && session.chat_id() == chat_id)
    }
    /// Chat `chat_id` of `project`, to change it.
    fn chat_mut(&mut self, project: &Path, chat_id: &str) -> Option<&mut Self::Session> {
        let local_id = self.chat(project, chat_id)?.local_id();
        self.session_mut(project, local_id)
    }

    /// Starts a CLI and adds its hidden session.
    ///
    /// # Errors
    /// Returns an error when the CLI does not start.
    fn spawn(
        &mut self,
        project: &Path,
        spec: SessionLaunchSpec,
        child: ChildSession,
    ) -> Result<LocalSessionId, AgentError>;
    /// Closes and removes a hidden session.
    fn discard(&mut self, child: LocalSessionId);
    /// Sends a follow-up to a hidden session. Returns whether it was sent.
    fn send_prompt(&mut self, project: &Path, child: LocalSessionId, prompt: &str) -> bool;
    /// Starts a turn in a chat with a message from CresoEdit.
    fn send_wake(&mut self, project: &Path, chat: LocalSessionId, message: &str);
    /// Answers a permission request of an agent.
    ///
    /// # Errors
    /// Returns an error when the agent cannot be reached.
    fn answer_permission(
        &mut self,
        local_id: LocalSessionId,
        request_id: String,
        option_id: String,
    ) -> Result<(), AgentError>;

    /// Saves a chat whose card changed.
    fn save(&mut self, project: &Path, chat: LocalSessionId);
    /// A run of `chat` ended. The host acts on it only after the current event is handled.
    fn run_ended(&mut self, project: &Path, chat: LocalSessionId);
    /// Runs `timer` after `delay`, in place of an earlier one.
    fn set_timer(&mut self, timer: Timer, delay: Duration);
    /// Drops `timer`.
    fn clear_timer(&mut self, timer: Timer);
}
