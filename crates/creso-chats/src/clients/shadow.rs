//! What a client has, to find out what it lacks.

mod transcript;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use creso_agents::{AgentCommand, AgentRunState, ApprovalMode, ProviderId};
use creso_chats_client::chat::{ChatInfo, Step};
use creso_chats_client::clis::Clis;
use creso_chats_client::models::ModelFetch;
use creso_chats_client::project::{HiddenWork, StoreLoadState};
use creso_chats_client::protocol::{
    AboutComputer, Change, ChatChange, CreditsInfo, HoldsUp, PhoneStatus, ProjectChange,
    RestoringChat,
};
use creso_chats_client::store::{StoreError, StoreProblem};

use super::computers;
use crate::agent_panel::AgentSessionState;
use crate::agent_panel::account_menu::StoredApiKeyStatus;
use crate::agent_registry::{AgentRegistry, SharedCliState, WorkKind, WorkspaceAgentRuntime};
use crate::context::Cx;
use crate::model_catalog::ModelCatalog;
use crate::phone::Phone;
use crate::reset_credits::ResetCreditStore;
use crate::revision::Revision;
pub(super) use transcript::Transcript;

/// What a client has.
#[derive(Debug, Default)]
pub(super) struct Shadow {
    projects: BTreeMap<PathBuf, Project>,
    clis: Clis,
    models: HashMap<ProviderId, ModelFetch>,
    key_stored: Option<bool>,
    credits: BTreeMap<String, CreditsInfo>,
    new_version: Option<Vec<HoldsUp>>,
    phone: PhoneStatus,
    /// What a guest knows about this computer.
    about: Option<AboutComputer>,
    /// Anything but the projects may have changed.
    pub(super) accounts_changed: bool,
}

#[derive(Debug)]
struct Project {
    load: (StoreLoadState, Option<StoreError>),
    problems: Arc<[StoreProblem]>,
    order: Vec<String>,
    chats: HashMap<String, Chat>,
    hidden: HiddenWork,
    restoring: Vec<RestoringChat>,
    archive: Option<Revision>,
    commands: HashMap<ProviderId, Arc<[AgentCommand]>>,
    folder_exists: bool,
    approval: Option<ApprovalMode>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            load: Default::default(),
            problems: Arc::default(),
            order: Vec::new(),
            chats: HashMap::new(),
            hidden: HiddenWork::default(),
            restoring: Vec::new(),
            archive: None,
            commands: HashMap::new(),
            folder_exists: true,
            approval: None,
        }
    }
}

#[derive(Debug)]
struct Chat {
    revision: Revision,
    info: ChatInfo,
    step: Step,
    messages: usize,
    transcript: Option<Transcript>,
}

impl Shadow {
    /// What changed since the last call, for a client that reads the transcripts of `reads`. A
    /// `guest` is on another computer and sees only what is available there.
    pub(super) fn catch_up(
        &mut self,
        reads: &BTreeMap<PathBuf, Vec<String>>,
        guest: bool,
        cx: &Cx<'_>,
    ) -> Vec<Change> {
        let mut changes = Vec::new();
        let accounts_changed = std::mem::take(&mut self.accounts_changed);
        if accounts_changed {
            self.catch_up_accounts(&mut changes, guest, cx);
        }
        let Some(registry) = cx.try_global::<AgentRegistry>() else {
            return changes;
        };
        let now = cx.time();
        let mut shown = registry.workspaces.iter().collect::<Vec<_>>();
        if guest {
            shown.retain(|(_, runtime)| runtime.listed_in_companion(now));
        }
        let new_version = (!guest && registry.change_waits()).then(|| holds_up(registry, cx));
        if self.new_version != new_version {
            self.new_version.clone_from(&new_version);
            changes.push(Change::NewVersion(new_version));
        }
        let gone = self.projects.keys();
        let gone: Vec<PathBuf> = gone
            .filter(|path| !shown.iter().any(|(shown, _)| shown == path))
            .cloned()
            .collect();
        let came = |(path, _): &(&PathBuf, _)| !self.projects.contains_key(*path);
        if guest && (accounts_changed || !gone.is_empty() || shown.iter().any(came)) {
            let available: Vec<_> = shown.iter().map(|(path, _)| *path).collect();
            let about = computers::about(&available, cx);
            if self.about.as_ref() != Some(&about) {
                self.about = Some(about.clone());
                changes.push(Change::Computer(Box::new(about)));
            }
        }
        for project in gone {
            self.projects.remove(&project);
            changes.push(Change::Project {
                project,
                change: ProjectChange::Closed,
            });
        }
        for (path, runtime) in shown {
            if !self.projects.contains_key(path) {
                self.projects.insert(path.clone(), Project::default());
            }
            let Some(project) = self.projects.get_mut(path) else {
                continue;
            };
            let read = reads.get(path).map_or(&[][..], Vec::as_slice);
            for change in project.catch_up_chats(runtime, read) {
                changes.push(Change::Chat {
                    project: path.clone(),
                    chat_id: change.0,
                    change: change.1,
                });
            }
            let mut project_changes = Vec::new();
            project.catch_up(registry, runtime, &mut project_changes);
            let approval = cx
                .profiles()
                .map(|profiles| profiles.approval_mode_for_workspace(path));
            if let Some(approval) = approval.filter(|mode| project.approval != Some(*mode)) {
                project.approval = Some(approval);
                project_changes.push(ProjectChange::Approval(approval));
            }
            changes.extend(project_changes.into_iter().map(|change| Change::Project {
                project: path.clone(),
                change,
            }));
        }
        changes
    }

    /// Whether a program on another computer hears about `event`.
    pub(super) fn is_for_guest(&self, event: &Change) -> bool {
        match event {
            Change::Chat { project, .. } => self.projects.contains_key(project),
            // Which chat a window here opens, and what is installed here, is no news there.
            _ => false,
        }
    }

    fn catch_up_accounts(&mut self, changes: &mut Vec<Change>, guest: bool, cx: &Cx<'_>) {
        if let Some(clis) = cx.try_global::<SharedCliState>() {
            let clis = if guest {
                Cow::Owned(computers::clis(clis))
            } else {
                Cow::Borrowed(&**clis)
            };
            if self.clis != *clis {
                self.clis = clis.into_owned();
                changes.push(Change::Clis(Arc::new(self.clis.clone())));
            }
        }
        for (provider, models) in cx
            .try_global::<ModelCatalog>()
            .into_iter()
            .flat_map(ModelCatalog::all)
        {
            if self.models.get(&provider) != Some(models) {
                self.models.insert(provider, models.clone());
                changes.push(Change::Models {
                    provider,
                    models: models.clone(),
                });
            }
        }
        // It has the pairing code, which only this computer shows.
        if !guest
            && let Some(phone) = cx.try_global::<Phone>()
            && self.phone != *phone.status()
        {
            self.phone.clone_from(phone.status());
            changes.push(Change::Phone(self.phone.clone()));
        }
        let key_stored = StoredApiKeyStatus::get(cx);
        if self.key_stored != key_stored {
            self.key_stored = key_stored;
            changes.push(Change::KeyStored(key_stored));
        }
        for (profile_id, credits) in cx
            .try_global::<ResetCreditStore>()
            .into_iter()
            .flat_map(ResetCreditStore::all)
        {
            if self.credits.get(profile_id) != Some(credits) {
                self.credits.insert(profile_id.to_owned(), credits.clone());
                changes.push(Change::Credits {
                    profile_id: profile_id.to_owned(),
                    credits: credits.clone(),
                });
            }
        }
    }
}

/// The chats a newer version waits for.
fn holds_up(registry: &AgentRegistry, cx: &Cx<'_>) -> Vec<HoldsUp> {
    let working = registry.working_chats(cx.time()).into_iter();
    let chats = working.map(|((project, chat_id), (kind, title))| HoldsUp {
        project,
        chat_id,
        title,
        asks: kind == WorkKind::Question,
    });
    chats.collect()
}

impl Project {
    /// What changed in the chats, by chat id.
    fn catch_up_chats(
        &mut self,
        runtime: &WorkspaceAgentRuntime,
        read: &[String],
    ) -> Vec<(String, ChatChange)> {
        let mut changes = Vec::new();
        for session in runtime.sessions.iter().filter(|chat| !chat.ephemeral) {
            let is_read = read.contains(&session.chat_id);
            let chat = if let Some(chat) = self.chats.get_mut(&session.chat_id) {
                chat
            } else {
                let info = session.info().clone();
                changes.push((
                    session.chat_id.clone(),
                    ChatChange::New(Box::new(info.clone())),
                ));
                self.chats.entry(session.chat_id.clone()).or_insert(Chat {
                    revision: session.info_revision(),
                    info,
                    step: Step::default(),
                    messages: 0,
                    transcript: None,
                })
            };
            let mut report = |change| changes.push((session.chat_id.clone(), change));
            chat.catch_up(session, is_read, &mut report);
        }
        changes
    }

    fn catch_up(
        &mut self,
        registry: &AgentRegistry,
        runtime: &WorkspaceAgentRuntime,
        changes: &mut Vec<ProjectChange>,
    ) {
        let visible = || runtime.sessions.iter().filter(|chat| !chat.ephemeral);
        if !visible()
            .map(|chat| chat.chat_id.as_str())
            .eq(self.order.iter().map(String::as_str))
        {
            self.order = visible().map(|chat| chat.chat_id.clone()).collect();
            let order = &self.order;
            self.chats.retain(|id, _| order.contains(id));
            changes.push(ProjectChange::Chats(order.clone()));
        }
        let hidden = hidden_work(runtime);
        if self.hidden != hidden {
            self.hidden.clone_from(&hidden);
            changes.push(ProjectChange::Hidden(hidden));
        }
        if !(self.restoring.is_empty() && runtime.restoring_chats.is_empty()) {
            let restoring = registry.restoring(runtime);
            if self.restoring != restoring {
                self.restoring.clone_from(&restoring);
                changes.push(ProjectChange::Restoring(restoring));
            }
        }
        for (provider, commands) in runtime.known_commands() {
            let known = self.commands.get(&provider);
            if known.is_none_or(|known| !Arc::ptr_eq(known, commands)) {
                self.commands.insert(provider, Arc::clone(commands));
                changes.push(ProjectChange::Commands {
                    provider,
                    commands: Arc::clone(commands),
                });
            }
        }
        if self.folder_exists != runtime.root_dir_exists {
            self.folder_exists = runtime.root_dir_exists;
            changes.push(ProjectChange::FolderExists(runtime.root_dir_exists));
        }
        let problems = runtime.saved.problems();
        if self.problems != *problems {
            self.problems = Arc::clone(problems);
            changes.push(ProjectChange::Problems(Arc::clone(problems)));
        }
        let archive = runtime.saved.archive_revision();
        if self.archive != Some(archive) {
            let known = self.archive.replace(archive).is_some();
            let chats = runtime.saved.archived_chats();
            if known || !chats.is_empty() {
                changes.push(ProjectChange::Archive(chats.into()));
            }
        }
        let error = runtime.saved.load_error();
        if self.load.0 != runtime.load_state || self.load.1.as_ref() != error {
            self.load = (runtime.load_state, error.cloned());
            changes.push(ProjectChange::Loaded {
                state: self.load.0,
                error: self.load.1.clone(),
            });
        }
    }
}

/// What the hidden sessions do.
fn hidden_work(runtime: &WorkspaceAgentRuntime) -> HiddenWork {
    let mut hidden = HiddenWork::default();
    let counts = &mut hidden.counts;
    for session in runtime.sessions.iter().filter(|chat| chat.ephemeral) {
        let count = match session.run_state {
            AgentRunState::Working | AgentRunState::Connecting => &mut counts.working,
            AgentRunState::WaitingForApproval => &mut counts.approvals,
            AgentRunState::Idle if session.background.is_running() => &mut counts.background,
            AgentRunState::Idle => {
                // The client knows the time itself, so nothing has to be sent when it passes.
                hidden.wakeups.extend(session.background.wakeup_ends());
                continue;
            }
            AgentRunState::Error => continue,
        };
        *count = count.saturating_add(1);
        // What a window asked for ends with it.
        hidden.goes_on += usize::from(session.owner_window_id.is_none());
    }
    hidden
}

impl Chat {
    fn catch_up(
        &mut self,
        session: &AgentSessionState,
        is_read: bool,
        report: &mut impl FnMut(ChatChange),
    ) {
        // The transcript comes first: a turn that ended has its whole text then.
        match (&mut self.transcript, is_read) {
            (Some(transcript), true) => transcript.catch_up(&session.messages, report),
            (None, true) => {
                let (transcript, messages) = Transcript::new(&session.messages);
                self.transcript = Some(transcript);
                report(ChatChange::Transcript(messages));
            }
            (Some(_), false) => {
                self.transcript = None;
                report(ChatChange::NotRead);
            }
            (None, false) => {}
        }
        if self.messages != session.messages.len() {
            self.messages = session.messages.len();
            report(ChatChange::MessageCount(self.messages));
        }
        if session.is_writing() || self.step != Step::default() {
            let step = session.step();
            if self.step != step {
                self.step = step.clone();
                report(ChatChange::Step(step));
            }
        }
        if self.revision != session.info_revision() {
            self.revision = session.info_revision();
            let changes = session.info().changes_since(&self.info);
            if !changes.is_empty() {
                for change in &changes {
                    self.info.apply(change.clone());
                }
                report(ChatChange::Info(changes));
            }
        }
    }
}
