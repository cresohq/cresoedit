//! What is known about a chat besides its transcript.

mod activity;
mod dormant_choice;
mod permissions;
mod queries;
#[cfg(test)]
mod tests;
mod unasked;

pub use activity::{Activity, Step};
pub use dormant_choice::DormantChoice;
pub use unasked::{Unasked, allows_once, asked_for};

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use creso_agents::delegation::SessionDelegation;
use creso_agents::{
    AgentCommand, AgentPlan, AgentRunState, ApprovalMode, BackgroundWork, ConfigOption,
    ContextAttachment, ModelInfo, PendingUsageLimitContinue, PermissionRequest, PromptQueue,
    ProviderId, QueuedPrompt, ScheduledPromptQueue, UsageSnapshot,
};
use serde::{Deserialize, Serialize};

use crate::instant;
use crate::mcp::SessionMcp;
use crate::target::TargetInfo;
use crate::words::ChatError;

/// Declares [`ChatInfo`] and [`InfoChange`], one change per field, so no field can be forgotten
/// when changes are looked for or taken over.
macro_rules! chat_info {
    ($(
        $(#[doc = $doc:literal])*
        $(#[serde($serde:meta)])?
        $field:ident / $change:ident: $kind:ty,
    )*) => {
        /// What is known about a chat besides its transcript.
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        pub struct ChatInfo {
            $(
                $(#[doc = $doc])*
                $(#[serde($serde)])?
                pub $field: $kind,
            )*
        }

        /// The new value of one part of [`ChatInfo`].
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum InfoChange {
            $(
                $(#[doc = $doc])*
                $change($(#[serde($serde)])? $kind),
            )*
        }

        impl ChatInfo {
            /// What differs from `old`.
            #[must_use]
            pub fn changes_since(&self, old: &Self) -> Vec<InfoChange> {
                let mut changes = Vec::new();
                $(
                    if self.$field != old.$field {
                        changes.push(InfoChange::$change(self.$field.clone()));
                    }
                )*
                changes
            }

            /// Takes over a change.
            pub fn apply(&mut self, change: InfoChange) {
                match change {
                    $(InfoChange::$change(value) => self.$field = value,)*
                }
            }
        }
    };
}

chat_info! {
    chat_id / ChatId: String,
    /// Where the agent runs, when it is not the project folder.
    target / Target: Option<TargetInfo>,
    cwd / Cwd: PathBuf,
    provider / Provider: ProviderId,
    profile_id / ProfileId: Option<String>,
    profile_label / ProfileLabel: String,
    account_label / AccountLabel: Option<String>,
    /// The chat's own "Use API key" choice.
    api_key_choice / ApiKeyChoice: Option<bool>,
    /// The session of the agent this chat continues.
    remote_session_id / RemoteSessionId: Option<String>,
    /// The CLI of the chat runs.
    hub_connected / HubConnected: bool,
    title / Title: String,
    /// User renamed this chat; ignore subsequent provider title updates.
    title_locked / TitleLocked: bool,
    /// The user marked this chat to come back to it.
    marked / Marked: bool,
    run_state / RunState: AgentRunState,
    selected_model / SelectedModel: Option<String>,
    models / Models: Arc<[ModelInfo]>,
    config_options / ConfigOptions: Arc<Vec<ConfigOption>>,
    /// Slash commands the agent advertised in the provider's order; `None` until it reports any.
    commands / Commands: Option<Arc<[AgentCommand]>>,
    /// Suggested next message from the agent after a finished turn; transient, never saved.
    #[serde(default)]
    prompt_suggestion / PromptSuggestion: Option<String>,
    usage / Usage: UsageSnapshot,
    pending_permission / PendingPermission: Option<PermissionRequest>,
    /// Requests the agent sent while another was shown, oldest first.
    queued_permissions / QueuedPermissions: VecDeque<PermissionRequest>,
    /// Blocking plan awaiting accept / reject.
    pending_plan / PendingPlan: Option<AgentPlan>,
    attachments / Attachments: Vec<ContextAttachment>,
    pending_image_pastes / PendingImagePastes: HashSet<u64>,
    supports_images / SupportsImages: Option<bool>,
    /// The CLI takes queued messages into a running turn.
    supports_steering / SupportsSteering: bool,
    prompt_queue / PromptQueue: PromptQueue,
    /// Queued prompts steered into the running turn, waiting for the agent's answer.
    pending_steers / PendingSteers: Vec<QueuedPrompt>,
    /// Prompts waiting for a wall-clock send time, saved with the chat.
    scheduled_prompts / ScheduledPrompts: ScheduledPromptQueue,
    /// Waiting and planned messages are not sent until the user says so: an earlier version, where
    /// they are as well, could have sent them.
    queue_paused / QueuePaused: bool,
    /// Messages that were on their way to the agent when the program ended. Nobody knows whether
    /// they arrived.
    being_sent / BeingSent: Vec<u64>,
    /// The chat this one is a copy of: this one went on in an earlier version, the other one here.
    copy_of / CopyOf: Option<String>,
    /// Automatic `continue` waiting for a known usage-limit reset while CresoEdit runs.
    usage_limit_continue / UsageLimitContinue: Option<PendingUsageLimitContinue>,
    send_now / SendNow: Option<u64>,
    #[serde(with = "instant")]
    turn_started_at / TurnStartedAt: Option<Instant>,
    last_turn_duration / LastTurnDuration: Option<Duration>,
    last_error / LastError: Option<ChatError>,
    /// Hidden one-shot session (e.g. AI commit message) — not shown in the dock/archive.
    ephemeral / Ephemeral: bool,
    /// True while a Codex rewind RPC + file restore is actively in flight.
    rewinding / Rewinding: bool,
    /// Next outbound prompt should seed the new CLI session with the local transcript.
    needs_history_handoff / NeedsHistoryHandoff: bool,
    /// Unattended chat (Creso Pilot): approvals are granted and plans accepted automatically.
    full_auto / FullAuto: bool,
    /// How this chat alone answers what its agent asks; `None`: like its project.
    approval / Approval: Option<ApprovalMode>,
    /// The agent works on a message that allows it everything, and what it did not ask for.
    unasked / Unasked: Option<Unasked>,
    /// The waiting messages that allow the agent everything.
    unasked_prompts / UnaskedPrompts: BTreeSet<u64>,
    /// Background tasks and a scheduled wake-up that need the CLI process to stay alive.
    background / Background: BackgroundWork,
    /// When the chat was started or restored from the archive; orders the sidebar newest first.
    opened_at_ms / OpenedAtMs: u64,
    /// Extension MCP servers this session was started with.
    mcp / Mcp: SessionMcp,
    /// The enabled MCP servers changed since this session started.
    mcp_changed / McpChanged: bool,
    /// Delegation to other agents: this chat's own switch, or the run a hidden session does.
    delegation / Delegation: SessionDelegation,
}
