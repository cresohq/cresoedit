//! Headless delegation host for `creso`, reusing [`creso_agents::delegation`].
//!
//! Tracks the main chat session, hidden child subagent sessions, delegation timers, and
//! read-only delegation settings with zero GPUI or UI dependencies.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use creso_agents::delegation::{
    ChildSession, DelegationBook, DelegationHost, DelegationKnowledge, DelegationSession,
    SessionDelegation, Timer, child_change, fail_child, finish_child_turn, mirror_child_change,
    on_timer,
};
use creso_agents::{
    AgentError, AgentEvent, AgentHub, AgentProfilesConfig, AgentRunState, ApprovalMode,
    ChatMessage, ChatMessageRole, LocalSessionId, PermissionRequest, ProviderId, SessionLaunchSpec,
    ToolCallInfo, UsageSnapshot, resolve_binary,
};
use creso_core::agent_delegation::AgentDelegationSettings;

/// Compact status entry displayed by `/agents`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentRow {
    pub(crate) local_id: LocalSessionId,
    pub(crate) title: String,
    pub(crate) provider: ProviderId,
    pub(crate) status: String,
    pub(crate) read_only: bool,
}

/// One open session (the primary chat or a hidden delegated child) managed by [`CliDelegationHost`].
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

    fn keeps_alive(&self) -> bool {
        self.delegation.active > 0
    }

    fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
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

    fn add_call(&mut self, _call: ToolCallInfo) {}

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

/// Headless [`DelegationHost`] adapter backed by `creso-cli`'s [`AgentHub`].
#[derive(Debug)]
pub(crate) struct CliDelegationHost<'a> {
    pub(crate) hub: &'a mut AgentHub,
    pub(crate) project: PathBuf,
    pub(crate) profiles: &'a AgentProfilesConfig,
    pub(crate) settings: AgentDelegationSettings,
    pub(crate) sessions: Vec<CliSessionRecord>,
    book: Option<DelegationBook>,
    knowledge: Option<DelegationKnowledge>,
    timers: BTreeMap<Timer, Instant>,
}

impl<'a> CliDelegationHost<'a> {
    /// Creates a new delegation host for `project`.
    pub(crate) const fn new(
        hub: &'a mut AgentHub,
        project: PathBuf,
        profiles: &'a AgentProfilesConfig,
        settings: AgentDelegationSettings,
    ) -> Self {
        Self {
            hub,
            project,
            profiles,
            settings,
            sessions: Vec::new(),
            book: None,
            knowledge: None,
            timers: BTreeMap::new(),
        }
    }

    /// Registers a session record (primary or child).
    pub(crate) fn register_session(&mut self, record: CliSessionRecord) {
        self.sessions.push(record);
    }

    /// Returns a snapshot of hidden child subagent rows for `/agents`.
    pub(crate) fn child_rows(&self) -> Vec<AgentRow> {
        self.sessions
            .iter()
            .filter(|session| session.hidden)
            .map(|session| {
                let status = match session.run_state {
                    AgentRunState::Idle => "idle",
                    AgentRunState::Connecting => "connecting",
                    AgentRunState::Working => "running",
                    AgentRunState::WaitingForApproval => "waiting approval",
                    AgentRunState::Error => "failed",
                };
                let read_only = session
                    .delegation
                    .child
                    .as_ref()
                    .is_some_and(|child| child.read_only);
                AgentRow {
                    local_id: session.local_id,
                    title: session.title.clone(),
                    provider: session.provider,
                    status: status.to_owned(),
                    read_only,
                }
            })
            .collect()
    }

    /// Number of running child subagent sessions.
    pub(crate) fn active_children(&self) -> usize {
        self.sessions
            .iter()
            .filter(|session| session.hidden && session.run_state == AgentRunState::Working)
            .count()
    }

    /// Cancels and discards all hidden child subagent sessions.
    pub(crate) fn cancel_all_children(&mut self) -> usize {
        let child_ids: Vec<LocalSessionId> = self
            .sessions
            .iter()
            .filter(|session| session.hidden)
            .map(|session| session.local_id)
            .collect();
        let count = child_ids.len();
        for id in child_ids {
            let _ = self.hub.cancel_turn(id);
            self.hub.close_session(id);
            self.sessions.retain(|session| session.local_id != id);
        }
        self.timers.clear();
        count
    }

    /// Fires any delegation timers whose deadline has passed.
    pub(crate) fn poll_timers(&mut self) {
        let now = Instant::now();
        let due: Vec<Timer> = self
            .timers
            .iter()
            .filter_map(|(&timer, &deadline)| (deadline <= now).then_some(timer))
            .collect();
        for timer in due {
            self.timers.remove(&timer);
            on_timer(self, timer);
        }
    }

    /// Routes an event emitted by a hidden child subagent into `creso_agents::delegation`.
    ///
    /// Returns a labeled [`AgentEvent::PermissionRequested`] for the primary chat UI when the
    /// child requests approval so the user sees which agent is asking and replies route back to
    /// the child session.
    pub(crate) fn handle_child_event(&mut self, event: &AgentEvent) -> Option<AgentEvent> {
        let child_id = child_event_id(event)?;
        let Some(pos) = self.sessions.iter().position(|s| s.local_id == child_id) else {
            return None;
        };
        let label = self.sessions.get(pos).map(|s| {
            format!("{} · {}", s.provider.display_name(), s.title)
        });
        let mut permission_to_surface: Option<PermissionRequest> = None;

        match event {
            AgentEvent::Connected { .. } => {
                if let Some(child) = self.sessions.get_mut(pos) {
                    child.connected = true;
                }
            }
            AgentEvent::TextDelta { delta, .. } => {
                if let Some(child) = self.sessions.get_mut(pos) {
                    append_child_text(child, delta);
                }
            }
            AgentEvent::UsageUpdated { usage, .. } | AgentEvent::AccountUpdated { usage, .. } => {
                if let Some(child) = self.sessions.get_mut(pos) {
                    child.usage = usage.clone();
                }
            }
            AgentEvent::ToolCallUpdated { tool_call, .. } => {
                if let Some(child) = self.sessions.get_mut(pos) {
                    child.add_call(tool_call.clone());
                }
            }
            AgentEvent::PermissionRequested { request, .. } => {
                if let Some(child) = self.sessions.get_mut(pos) {
                    child.permission = Some(request.clone());
                    child.run_state = AgentRunState::WaitingForApproval;
                }
                let labeled = label_child_permission(
                    request.clone(),
                    label.as_deref().unwrap_or("subagent"),
                );
                permission_to_surface = Some(labeled);
            }
            AgentEvent::TurnCompleted { .. } => {
                if let Some(child) = self.sessions.get_mut(pos) {
                    child.turn_running = false;
                    if child.run_state == AgentRunState::Working {
                        child.run_state = AgentRunState::Idle;
                    }
                }
                let project = self.project.clone();
                let _ = finish_child_turn(self, &project, child_id, false);
                return None;
            }
            AgentEvent::Error { message, .. } => {
                let not_connected = self.sessions.get(pos).is_some_and(|c| !c.connected);
                if let Some(child) = self.sessions.get_mut(pos) {
                    child.last_error = Some(message.clone());
                    child.run_state = AgentRunState::Error;
                    child.turn_running = false;
                }
                if not_connected {
                    let project = self.project.clone();
                    let _ = fail_child(self, &project, child_id, message);
                }
                return None;
            }
            AgentEvent::Exited { exit_code, .. } => {
                let project = self.project.clone();
                let msg = exit_code.map_or_else(
                    || String::from("subagent exited unexpectedly"),
                    |code| format!("subagent exited with code {code}"),
                );
                let _ = fail_child(self, &project, child_id, &msg);
                return None;
            }
            _ => {}
        }

        if let Some(change) = child_change(self.book(), event) {
            let project = self.project.clone();
            mirror_child_change(self, &project, child_id, &change);
        }

        permission_to_surface.map(|request| AgentEvent::PermissionRequested {
            local_id: child_id,
            request,
        })
    }
}

const fn child_event_id(event: &AgentEvent) -> Option<LocalSessionId> {
    match event {
        AgentEvent::Connected { local_id, .. }
        | AgentEvent::TextDelta { local_id, .. }
        | AgentEvent::ToolCallUpdated { local_id, .. }
        | AgentEvent::UsageUpdated { local_id, .. }
        | AgentEvent::AccountUpdated { local_id, .. }
        | AgentEvent::PermissionRequested { local_id, .. }
        | AgentEvent::TurnCompleted { local_id, .. }
        | AgentEvent::Error { local_id, .. }
        | AgentEvent::Exited { local_id, .. } => Some(*local_id),
        _ => None,
    }
}

fn append_child_text(child: &mut CliSessionRecord, delta: &str) {
    if delta.is_empty() {
        return;
    }
    if let Some(last) = child.messages.last_mut()
        && last.role == ChatMessageRole::Assistant
    {
        Arc::make_mut(last).text.push_str(delta);
        return;
    }
    child.messages.push(Arc::new(ChatMessage {
        id: u64::try_from(child.messages.len() + 1).unwrap_or(1),
        role: ChatMessageRole::Assistant,
        text: delta.to_owned(),
        thinking: String::new(),
        tool_calls: Vec::new(),
        context_chips: Vec::new(),
        checkpoint: None,
        plan: None,
        is_streaming: false,
        created_at_secs: None,
        provider: Some(child.provider),
    }));
}

impl DelegationHost for CliDelegationHost<'_> {
    type Session = CliSessionRecord;

    fn book(&self) -> Option<&DelegationBook> {
        self.book.as_ref()
    }

    fn book_mut(&mut self) -> &mut DelegationBook {
        self.book.get_or_insert_with(DelegationBook::default)
    }

    fn knowledge(&self) -> Option<&DelegationKnowledge> {
        self.knowledge.as_ref()
    }

    fn knowledge_mut(&mut self) -> &mut DelegationKnowledge {
        self.knowledge
            .get_or_insert_with(DelegationKnowledge::default)
    }

    fn settings(&self) -> Option<&AgentDelegationSettings> {
        Some(&self.settings)
    }

    fn profiles(&self) -> Option<&AgentProfilesConfig> {
        Some(self.profiles)
    }

    fn binary(&self, provider: ProviderId) -> Option<PathBuf> {
        let custom = self
            .profiles
            .custom_binaries
            .get(&provider)
            .map(PathBuf::as_path);
        resolve_binary(provider, custom)
    }

    fn launch_env(&self, _project: &Path, own: &[(String, String)]) -> Vec<(String, String)> {
        own.to_vec()
    }

    fn sessions(&self, project: &Path) -> &[Self::Session] {
        if project == self.project {
            &self.sessions
        } else {
            &[]
        }
    }

    fn session_mut(
        &mut self,
        project: &Path,
        local_id: LocalSessionId,
    ) -> Option<&mut Self::Session> {
        if project != self.project {
            return None;
        }
        self.sessions
            .iter_mut()
            .find(|session| session.local_id == local_id)
    }

    fn spawn(
        &mut self,
        project: &Path,
        mut spec: SessionLaunchSpec,
        child: ChildSession,
    ) -> Result<LocalSessionId, AgentError> {
        // Headless CLI default: never auto-approve child permissions.
        spec.approval_mode = ApprovalMode::Ask;
        let provider = spec.provider;
        let profile_id = spec.profile.as_ref().map(|profile| profile.id.clone());
        let local_id = self.hub.spawn_session(spec)?;
        let record = CliSessionRecord {
            local_id,
            chat_id: format!("cli-child-{local_id}"),
            title: child.title,
            hidden: true,
            provider,
            profile_id,
            cwd: project.to_path_buf(),
            connected: false,
            run_state: AgentRunState::Working,
            turn_running: true,
            last_error: None,
            usage: UsageSnapshot::default(),
            messages: Vec::new(),
            permission: None,
            delegation: SessionDelegation::default(),
        };
        self.sessions.push(record);
        Ok(local_id)
    }

    fn discard(&mut self, child: LocalSessionId) {
        self.hub.close_session(child);
        self.sessions.retain(|session| session.local_id != child);
    }

    fn send_prompt(&mut self, _project: &Path, child: LocalSessionId, prompt: &str) -> bool {
        self.hub
            .send_prompt(child, prompt.to_owned(), Vec::new())
            .is_ok()
    }

    fn send_wake(&mut self, _project: &Path, chat: LocalSessionId, message: &str) {
        let _ = self.hub.send_prompt(chat, message.to_owned(), Vec::new());
    }

    fn answer_permission(
        &mut self,
        local_id: LocalSessionId,
        request_id: String,
        option_id: String,
    ) -> Result<(), AgentError> {
        self.hub.respond_permission(local_id, request_id, option_id)
    }

    fn save(&mut self, _project: &Path, _chat: LocalSessionId) {}

    fn changed(&mut self, _project: &Path) {}

    fn run_started(&mut self, _project: &Path) {}

    fn run_ended(&mut self, _project: &Path, _chat: LocalSessionId) {}

    fn set_timer(&mut self, timer: Timer, delay: Duration) {
        self.timers.insert(timer, Instant::now() + delay);
    }

    fn clear_timer(&mut self, timer: Timer) {
        self.timers.remove(&timer);
    }
}

/// Labels a child subagent's permission request so the user sees which agent is asking.
pub(crate) fn label_child_permission(
    mut request: PermissionRequest,
    agent_label: &str,
) -> PermissionRequest {
    let prefix = format!("[{agent_label}] ");
    if !request.title.starts_with(&prefix) {
        request.title = format!("{prefix}{}", request.title);
    }
    request
}

/// Formats the `/agents` view summary.
pub(crate) fn format_agents_summary(
    delegation_enabled: bool,
    rows: &[AgentRow],
    settings: &AgentDelegationSettings,
) -> String {
    let state = if delegation_enabled { "on" } else { "off" };
    if rows.is_empty() {
        let targets = settings.targets.len();
        return format!(
            "Delegation: {state} · no active subagents · {targets} configured target(s). Use /delegate on|off to toggle."
        );
    }
    let mut lines = vec![format!("Delegation: {state} · {} subagent(s):", rows.len())];
    for row in rows {
        let ro = if row.read_only { " (read-only)" } else { "" };
        lines.push(format!(
            "  - {} [{}] {}{ro}",
            row.title,
            row.provider.display_name(),
            row.status
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests;
