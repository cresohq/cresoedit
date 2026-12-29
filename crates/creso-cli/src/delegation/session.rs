//! One open session of the terminal chat, as the shared delegation code sees it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::delegation::{DelegationSession, SessionDelegation};
use creso_agents::{
    AgentRunState, ChatMessage, ChatMessageRole, LocalSessionId, PermissionRequest, ProviderId,
    ToolCallInfo, UsageSnapshot,
};

/// One open session (the primary chat or a hidden delegated child) managed by [`super::CliDelegationHost`].
#[derive(Debug)]
pub(crate) struct CliSessionRecord {
    pub(crate) local_id: LocalSessionId,
    pub(crate) chat_id: String,
    pub(crate) title: String,
    pub(crate) hidden: bool,
    pub(crate) provider: ProviderId,
    pub(crate) profile_id: Option<String>,
    pub(crate) cwd: PathBuf,
    pub(crate) connected: bool,
    pub(crate) run_state: AgentRunState,
    pub(crate) turn_running: bool,
    pub(crate) last_error: Option<String>,
    pub(crate) usage: UsageSnapshot,
    pub(crate) messages: Vec<Arc<ChatMessage>>,
    pub(crate) permission: Option<PermissionRequest>,
    pub(crate) delegation: SessionDelegation,
    pub(crate) pending_prompt: Option<String>,
}

impl CliSessionRecord {
    /// Builds a record for the primary interactive chat session.
    pub(crate) fn primary(
        local_id: LocalSessionId,
        provider: ProviderId,
        profile_id: Option<String>,
        cwd: PathBuf,
        delegation_enabled: bool,
    ) -> Self {
        Self {
            local_id,
            chat_id: String::from("cli-main"),
            title: String::from("Main chat"),
            hidden: false,
            provider,
            profile_id,
            cwd,
            connected: false,
            run_state: AgentRunState::Idle,
            turn_running: false,
            last_error: None,
            usage: UsageSnapshot::default(),
            messages: Vec::new(),
            permission: None,
            delegation: SessionDelegation::enabled(delegation_enabled),
            pending_prompt: None,
        }
    }
}

impl DelegationSession for CliSessionRecord {
    fn local_id(&self) -> LocalSessionId {
        self.local_id
    }

    fn chat_id(&self) -> &str {
        &self.chat_id
    }

    fn is_hidden(&self) -> bool {
        self.hidden
    }

    fn provider(&self) -> ProviderId {
        self.provider
    }

    fn profile_id(&self) -> Option<&str> {
        self.profile_id.as_deref()
    }

    fn api_key_choice(&self) -> Option<bool> {
        None
    }

    fn cwd(&self) -> &Path {
        &self.cwd
    }

    fn run_env(&self) -> &[(String, String)] {
        &[]
    }

    fn full_auto(&self) -> bool {
        false
    }

    fn is_remote(&self) -> bool {
        false
    }

    fn is_connected(&self) -> bool {
        self.connected
    }

    fn has_delegation_tools(&self) -> bool {
        self.delegation.enabled
    }

    fn run_state(&self) -> AgentRunState {
        self.run_state
    }

    fn set_run_state(&mut self, state: AgentRunState) {
        self.run_state = state;
    }

    fn is_turn_running(&self) -> bool {
        self.turn_running
    }

    fn is_free_for_prompt(&self) -> bool {
        !self.turn_running && self.permission.is_none()
    }

    fn has_pending_plan(&self) -> bool {
        false
    }

    fn keeps_alive(&self, _now: SystemTime) -> bool {
        self.delegation.active > 0
    }

    fn last_error(&self) -> Option<String> {
        self.last_error.clone()
    }

    fn usage(&self) -> &UsageSnapshot {
        &self.usage
    }

    fn messages(&self) -> &[Arc<ChatMessage>] {
        &self.messages
    }

    fn messages_mut(&mut self) -> &mut [Arc<ChatMessage>] {
        &mut self.messages
    }

    fn add_call(&mut self, call: ToolCallInfo) {
        for msg in self.messages.iter_mut().rev() {
            if let Some(existing) = Arc::make_mut(msg)
                .tool_calls
                .iter_mut()
                .find(|tc| tc.call_id == call.call_id)
            {
                *existing = call;
                return;
            }
        }
        if let Some(last) = self.messages.last_mut()
            && last.role == ChatMessageRole::Assistant
        {
            Arc::make_mut(last).tool_calls.push(call);
            return;
        }
        self.messages.push(Arc::new(ChatMessage {
            id: u64::try_from(self.messages.len() + 1).unwrap_or(1),
            role: ChatMessageRole::Assistant,
            text: String::new(),
            thinking: String::new(),
            tool_calls: vec![call],
            context_chips: Vec::new(),
            checkpoint: None,
            plan: None,
            is_streaming: false,
            created_at_secs: None,
            provider: Some(self.provider),
        }));
    }

    fn permission(&self) -> Option<&PermissionRequest> {
        self.permission.as_ref()
    }

    fn set_permission(&mut self, request: Option<PermissionRequest>) {
        self.permission = request;
    }

    fn settle_permission(&mut self, request_id: &str) -> bool {
        if self
            .permission
            .as_ref()
            .is_some_and(|req| req.request_id == request_id)
        {
            self.permission = None;
            true
        } else {
            false
        }
    }

    fn delegation(&self) -> &SessionDelegation {
        &self.delegation
    }

    fn delegation_mut(&mut self) -> &mut SessionDelegation {
        &mut self.delegation
    }
}
