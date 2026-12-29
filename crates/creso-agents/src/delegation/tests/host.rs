//! An in-memory [`DelegationHost`] with one project and no processes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use creso_core::agent_delegation::{AgentDelegationSettings, DelegationTarget};

use crate::delegation::book::tests::message;
use crate::delegation::{
    ChildSession, DelegationBook, DelegationHost, DelegationKnowledge, DelegationSession,
    SessionDelegation, Timer, on_timer,
};
use crate::{
    AgentError, AgentProfilesConfig, AgentRunState, ApprovalMode, ChatMessage, ChatMessageRole,
    ConfigOption, LocalSessionId, PermissionRequest, ProviderId, SessionLaunchSpec, ToolCallInfo,
    UsageSnapshot,
};

pub(in crate::delegation) const PROJECT: &str = "/repo";

pub(in crate::delegation) struct FakeSession {
    pub(in crate::delegation) local_id: LocalSessionId,
    pub(in crate::delegation) chat_id: String,
    pub(in crate::delegation) provider: ProviderId,
    pub(in crate::delegation) hidden: bool,
    pub(in crate::delegation) full_auto: bool,
    pub(in crate::delegation) approval: Option<ApprovalMode>,
    pub(in crate::delegation) turn_running: bool,
    pub(in crate::delegation) run_state: AgentRunState,
    pub(in crate::delegation) last_error: Option<String>,
    pub(in crate::delegation) usage: UsageSnapshot,
    pub(in crate::delegation) messages: Vec<Arc<ChatMessage>>,
    pub(in crate::delegation) prompts: Vec<PermissionRequest>,
    pub(in crate::delegation) delegation: SessionDelegation,
}

impl FakeSession {
    pub(in crate::delegation) fn new(
        local_id: LocalSessionId,
        chat_id: &str,
        provider: ProviderId,
    ) -> Self {
        Self {
            local_id,
            chat_id: chat_id.to_owned(),
            provider,
            hidden: false,
            full_auto: false,
            approval: None,
            turn_running: true,
            run_state: AgentRunState::Working,
            last_error: None,
            usage: UsageSnapshot::default(),
            messages: Vec::new(),
            prompts: Vec::new(),
            delegation: SessionDelegation::default(),
        }
    }

    pub(in crate::delegation) fn push(
        &mut self,
        role: ChatMessageRole,
        text: &str,
        calls: Vec<ToolCallInfo>,
    ) {
        let id = u64::try_from(self.messages.len()).unwrap_or_default() + 1;
        self.messages.push(message(id, role, text, calls));
    }
}

impl DelegationSession for FakeSession {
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
        None
    }
    fn api_key_choice(&self) -> Option<bool> {
        None
    }
    fn cwd(&self) -> &Path {
        Path::new(PROJECT)
    }
    fn run_env(&self) -> &[(String, String)] {
        &[]
    }
    fn full_auto(&self) -> bool {
        self.full_auto
    }

    fn approval(&self) -> Option<ApprovalMode> {
        self.approval
    }
    fn is_remote(&self) -> bool {
        false
    }
    fn is_connected(&self) -> bool {
        true
    }
    fn has_delegation_tools(&self) -> bool {
        true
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
        true
    }
    fn has_pending_plan(&self) -> bool {
        false
    }
    fn keeps_alive(&self, _: std::time::SystemTime) -> bool {
        false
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
        self.push(ChatMessageRole::Assistant, "", vec![call]);
    }
    fn permission(&self) -> Option<&PermissionRequest> {
        self.prompts.first()
    }
    fn set_permission(&mut self, request: Option<PermissionRequest>) {
        if !self.prompts.is_empty() {
            self.prompts.remove(0);
        }
        if let Some(request) = request {
            self.prompts.insert(0, request);
        }
    }
    fn settle_permission(&mut self, request_id: &str) -> bool {
        let before = self.prompts.len();
        self.prompts
            .retain(|request| request.request_id != request_id);
        before != self.prompts.len()
    }
    fn delegation(&self) -> &SessionDelegation {
        &self.delegation
    }
    fn delegation_mut(&mut self) -> &mut SessionDelegation {
        &mut self.delegation
    }
}

pub(super) struct FakeHost {
    pub(super) now: Instant,
    pub(super) book: Option<DelegationBook>,
    pub(super) knowledge: Option<DelegationKnowledge>,
    pub(super) settings: AgentDelegationSettings,
    pub(super) profiles: AgentProfilesConfig,
    pub(super) thought_options: BTreeMap<ProviderId, Vec<ConfigOption>>,
    pub(super) sessions: Vec<FakeSession>,
    pub(super) timers: BTreeMap<Timer, Duration>,
    pub(super) spawned: Vec<SessionLaunchSpec>,
    pub(super) prompts: Vec<(LocalSessionId, String)>,
    pub(super) wakes: Vec<String>,
    pub(super) answers: Vec<(LocalSessionId, String, String)>,
    pub(super) ended: usize,
}

impl FakeHost {
    /// A Claude chat (session 1) that may delegate to Codex and Claude, both with the roles
    /// `review` and `implement`.
    pub(super) fn new() -> Self {
        let mut settings = AgentDelegationSettings {
            enabled: true,
            ..AgentDelegationSettings::default()
        };
        for provider in ["codex", "claude"] {
            let mut target = DelegationTarget::new(provider, None);
            target.roles = vec!["review".into(), "implement".into()];
            settings.targets.push(target);
        }
        let mut chat = FakeSession::new(1, "chat", ProviderId::Claude);
        chat.delegation = SessionDelegation::enabled(true);
        Self {
            now: Instant::now(),
            book: None,
            knowledge: None,
            settings,
            profiles: AgentProfilesConfig::default(),
            thought_options: BTreeMap::new(),
            sessions: vec![chat],
            timers: BTreeMap::new(),
            spawned: Vec::new(),
            prompts: Vec::new(),
            wakes: Vec::new(),
            answers: Vec::new(),
            ended: 0,
        }
    }

    /// Lets `after` pass and runs `timer`, as the host does when it fires.
    pub(super) fn fire(&mut self, timer: Timer) {
        if let Some(delay) = self.timers.get(&timer) {
            self.now += *delay;
            on_timer(self, timer);
        }
    }
}

impl DelegationHost for FakeHost {
    type Session = FakeSession;

    fn now(&self) -> Instant {
        self.now
    }
    fn book(&self) -> Option<&DelegationBook> {
        self.book.as_ref()
    }
    fn book_mut(&mut self) -> &mut DelegationBook {
        self.book.get_or_insert_default()
    }
    fn knowledge(&self) -> Option<&DelegationKnowledge> {
        self.knowledge.as_ref()
    }
    fn knowledge_mut(&mut self) -> &mut DelegationKnowledge {
        self.knowledge.get_or_insert_default()
    }
    fn settings(&self) -> Option<&AgentDelegationSettings> {
        Some(&self.settings)
    }
    fn profiles(&self) -> Option<&AgentProfilesConfig> {
        Some(&self.profiles)
    }
    fn binary(&self, provider: ProviderId) -> Option<PathBuf> {
        Some(PathBuf::from(provider.as_str()))
    }
    fn thought_options(&self, provider: ProviderId, _: Option<&str>) -> Vec<ConfigOption> {
        self.thought_options
            .get(&provider)
            .cloned()
            .unwrap_or_default()
    }
    fn launch_env(&self, _: &Path, own: &[(String, String)]) -> Vec<(String, String)> {
        own.to_vec()
    }
    fn sessions(&self, project: &Path) -> &[FakeSession] {
        if project == Path::new(PROJECT) {
            &self.sessions
        } else {
            &[]
        }
    }
    fn session_mut(&mut self, _: &Path, local_id: LocalSessionId) -> Option<&mut FakeSession> {
        self.sessions
            .iter_mut()
            .find(|session| session.local_id == local_id)
    }
    fn spawn(
        &mut self,
        _: &Path,
        spec: SessionLaunchSpec,
        child: ChildSession,
    ) -> Result<LocalSessionId, AgentError> {
        self.spawned.push(spec.clone());
        let local_id = 100 + u64::try_from(self.spawned.len()).unwrap_or_default();
        let mut session = FakeSession::new(local_id, "", spec.provider);
        session.hidden = true;
        session.full_auto = child.full_auto;
        session.approval = child.approval;
        self.sessions.push(session);
        self.prompts.push((local_id, child.prompt));
        Ok(local_id)
    }
    fn discard(&mut self, child: LocalSessionId) {
        self.sessions.retain(|session| session.local_id != child);
    }
    fn send_prompt(&mut self, _: &Path, child: LocalSessionId, prompt: &str) -> bool {
        self.prompts.push((child, prompt.to_owned()));
        true
    }
    fn send_wake(&mut self, _: &Path, _: LocalSessionId, message: &str) {
        self.wakes.push(message.to_owned());
    }
    fn answer_permission(
        &mut self,
        local_id: LocalSessionId,
        request_id: String,
        option_id: String,
    ) -> Result<(), AgentError> {
        self.answers.push((local_id, request_id, option_id));
        Ok(())
    }
    fn save(&mut self, _: &Path, _: LocalSessionId) {}
    fn run_ended(&mut self, _: &Path, _: LocalSessionId) {
        self.ended += 1;
    }
    fn set_timer(&mut self, timer: Timer, delay: Duration) {
        self.timers.insert(timer, delay);
    }
    fn clear_timer(&mut self, timer: Timer) {
        self.timers.remove(&timer);
    }
}
