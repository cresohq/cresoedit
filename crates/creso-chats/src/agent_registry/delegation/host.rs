//! Connects the delegation logic of [`creso_agents::delegation`] to the open sessions, the
//! app's settings, and GPUI's timers.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crate::context::{Cx, ReadCx, Task};
use creso_agents::delegation::{
    ChildSession, DelegationBook, DelegationHost, DelegationKnowledge, DelegationSession,
    SessionDelegation, Timer, on_timer,
};
use creso_agents::{
    AgentError, AgentProfilesConfig, AgentRunState, ApprovalMode, ChatMessage, ChatMessageRole,
    ConfigOption, LocalSessionId, PermissionRequest, ProviderId, SessionLaunchSpec, ToolCallInfo,
    UsageSnapshot,
};
use creso_core::agent_delegation::AgentDelegationSettings;

use crate::agent_panel::AgentSessionState;
use crate::agent_registry::{AgentRegistry, SharedCliState};
use crate::model_catalog::ModelCatalog;
use creso_chats_client::chat::ChatInfo;

/// Delegated runs and their timers; created on the first delegation call.
#[derive(Debug, Default)]
pub struct Delegations {
    book: DelegationBook,
    timers: BTreeMap<Timer, Task<()>>,
}

/// What is known about delegation targets; created with the first entry.
#[derive(Debug, Default)]
pub struct Knowledge(DelegationKnowledge);

/// What is known about delegation targets, once there is something.
pub(super) fn knowledge<'a>(cx: &'a ReadCx<'_>) -> Option<&'a DelegationKnowledge> {
    cx.try_global::<Knowledge>().map(|known| &known.0)
}

/// The app as the host of delegated runs.
pub(in crate::agent_registry) struct RunHost<'a, 'h>(pub &'a mut Cx<'h>);

impl std::fmt::Debug for RunHost<'_, '_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("RunHost").finish_non_exhaustive()
    }
}

impl DelegationHost for RunHost<'_, '_> {
    type Session = AgentSessionState;

    fn now(&self) -> Instant {
        self.0.now()
    }

    fn time(&self) -> SystemTime {
        self.0.time()
    }

    fn book(&self) -> Option<&DelegationBook> {
        self.0.try_global::<Delegations>().map(|runs| &runs.book)
    }

    fn book_mut(&mut self) -> &mut DelegationBook {
        &mut self.0.default_global::<Delegations>().book
    }

    fn knowledge(&self) -> Option<&DelegationKnowledge> {
        knowledge(self.0)
    }

    fn knowledge_mut(&mut self) -> &mut DelegationKnowledge {
        &mut self.0.default_global::<Knowledge>().0
    }

    fn settings(&self) -> Option<&AgentDelegationSettings> {
        self.0.settings().map(|settings| &settings.delegation)
    }

    fn profiles(&self) -> Option<&AgentProfilesConfig> {
        self.0.try_global::<AgentRegistry>()?;
        self.0.profiles()
    }

    fn binary(&self, provider: ProviderId) -> Option<PathBuf> {
        SharedCliState::resolve_binary(provider, self.profiles()?, self.0)
    }

    fn thought_options(&self, provider: ProviderId, model: Option<&str>) -> Vec<ConfigOption> {
        ModelCatalog::thought_options(provider, model, self.0)
    }

    fn launch_env(&self, project: &Path, own: &[(String, String)]) -> Vec<(String, String)> {
        self.0.launch_environment(project, own)
    }

    fn sessions(&self, project: &Path) -> &[AgentSessionState] {
        self.0
            .try_global::<AgentRegistry>()
            .and_then(|reg| reg.workspaces.get(project))
            .map_or(&[], |runtime| runtime.sessions.as_slice())
    }

    fn session_mut(
        &mut self,
        project: &Path,
        local_id: LocalSessionId,
    ) -> Option<&mut AgentSessionState> {
        self.0.try_global::<AgentRegistry>()?;
        self.0
            .global_mut::<AgentRegistry>()
            .workspaces
            .get_mut(project)?
            .session_mut(local_id)
    }

    fn spawn(
        &mut self,
        project: &Path,
        spec: SessionLaunchSpec,
        child: ChildSession,
    ) -> Result<LocalSessionId, AgentError> {
        let provider = spec.provider;
        let profile = spec.profile.clone();
        let model = spec.initial_model.clone();
        let cwd = spec.cwd.clone();
        let writable = spec.access != creso_agents::SessionAccess::ReadOnly;
        let now = self.0.now();
        self.0.update_global::<AgentRegistry, _>(|reg, _| {
            let local_id = reg.hub.spawn_session(spec)?;
            let runtime = reg.ensure_workspace_mut(project, false);
            let chat_id = runtime.alloc_chat_id(provider);
            let mut state = AgentSessionState::new(
                local_id,
                chat_id,
                cwd,
                provider,
                profile.as_ref(),
                model,
                child.title,
            );
            state.turn_started_at = Some(now);
            state.ephemeral = true;
            state.full_auto = child.full_auto;
            state.approval = child.approval;
            state.run_env = child.run_env;
            let prompt = state.prompt_queue.enqueue(child.prompt, Vec::new());
            if writable
                && runtime
                    .session_by_chat_id(&child.parent_chat_id)
                    .is_some_and(|parent| parent.unasked.is_some())
            {
                state.mark_unasked(prompt, true);
            }
            runtime.sessions.push(state);
            reg.session_index.insert(local_id, project.to_path_buf());
            Ok(local_id)
        })
    }

    fn discard(&mut self, child: LocalSessionId) {
        AgentRegistry::discard_ephemeral_session(child, self.0);
    }

    fn send_prompt(&mut self, project: &Path, child: LocalSessionId, prompt: &str) -> bool {
        AgentRegistry::dispatch_prompt_now(project, child, prompt, &[], self.0)
    }

    fn send_wake(&mut self, project: &Path, chat: LocalSessionId, message: &str) {
        AgentRegistry::dispatch_prompt_with_files(
            project,
            chat,
            message,
            &[],
            &[],
            ChatMessageRole::System,
            self.0,
        );
    }

    fn answer_permission(
        &mut self,
        local_id: LocalSessionId,
        request_id: String,
        option_id: String,
    ) -> Result<(), AgentError> {
        self.0
            .global::<AgentRegistry>()
            .hub
            .respond_permission(local_id, request_id, option_id)
    }

    fn save(&mut self, project: &Path, chat: LocalSessionId) {
        self.0.update_global::<AgentRegistry, _>(|reg, cx| {
            reg.persist_live_session_inner(project, chat, cx);
        });
    }

    fn run_ended(&mut self, project: &Path, chat: LocalSessionId) {
        // Defer until any enclosing Stop or automation teardown has settled.
        let project = project.to_path_buf();
        self.0.defer(move |cx| {
            AgentRegistry::fire_turn_watcher(&project, chat, None, false, cx);
            AgentRegistry::park_session_if_auto_parkable(chat, cx);
        });
    }

    fn set_timer(&mut self, timer: Timer, delay: Duration) {
        let task = self.0.spawn(async move |cx| {
            cx.background_executor().timer(delay).await;
            cx.update(|cx| on_timer(&mut RunHost(cx), timer));
        });
        self.0
            .default_global::<Delegations>()
            .timers
            .insert(timer, task);
    }

    fn clear_timer(&mut self, timer: Timer) {
        if self.0.has_global::<Delegations>() {
            self.0.global_mut::<Delegations>().timers.remove(&timer);
        }
    }
}

impl DelegationSession for AgentSessionState {
    fn local_id(&self) -> LocalSessionId {
        self.local_id
    }

    fn chat_id(&self) -> &str {
        &self.chat_id
    }

    fn is_hidden(&self) -> bool {
        self.ephemeral
    }

    fn provider(&self) -> ProviderId {
        self.provider
    }

    fn profile_id(&self) -> Option<&str> {
        self.profile_id.as_deref()
    }

    fn api_key_choice(&self) -> Option<bool> {
        self.api_key_choice
    }

    fn cwd(&self) -> &Path {
        &self.cwd
    }

    fn run_env(&self) -> &[(String, String)] {
        &self.run_env
    }

    fn full_auto(&self) -> bool {
        self.full_auto
    }

    fn approval(&self) -> Option<ApprovalMode> {
        self.approval
    }

    fn is_remote(&self) -> bool {
        self.target.is_some()
    }

    fn is_connected(&self) -> bool {
        self.hub_connected
    }

    fn has_delegation_tools(&self) -> bool {
        self.mcp.delegation_tools.attached()
    }

    fn run_state(&self) -> AgentRunState {
        self.run_state
    }

    fn set_run_state(&mut self, state: AgentRunState) {
        self.run_state = state;
    }

    fn is_turn_running(&self) -> bool {
        self.turn_started_at.is_some()
    }

    fn is_free_for_prompt(&self) -> bool {
        !self.rewinding && self.prompt_queue.is_empty()
    }

    fn has_pending_plan(&self) -> bool {
        self.pending_plan.is_some()
    }

    fn keeps_alive(&self, now: SystemTime) -> bool {
        self.background.keeps_alive(now)
    }

    fn last_error(&self) -> Option<String> {
        self.last_error.as_ref().map(ToString::to_string)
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
        if let Some(message) = self.ensure_streaming_assistant() {
            message.tool_calls.push(call);
        }
    }

    fn permission(&self) -> Option<&PermissionRequest> {
        self.pending_permission.as_ref()
    }

    fn set_permission(&mut self, request: Option<PermissionRequest>) {
        self.pending_permission = request;
    }

    fn settle_permission(&mut self, request_id: &str) -> bool {
        ChatInfo::settle_permission(self, request_id)
    }

    fn delegation(&self) -> &SessionDelegation {
        &self.delegation
    }

    fn delegation_mut(&mut self) -> &mut SessionDelegation {
        &mut self.delegation
    }
}
