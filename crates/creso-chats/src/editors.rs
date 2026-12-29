//! What belongs to the editors that are connected.
//!
//! Accounts, settings, environments, MCP servers, the local history, and removed worktrees: an
//! editor tells what the logic needs of them ([`EditorState`]) and does what only it can
//! ([`ForEditor`]). Every method here says what happens without an editor.

mod environment;
mod phones;
pub(crate) use self::phones::PhoneViews;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_channel::{Receiver, Sender, bounded};
use creso_agents::{AgentProfilesConfig, CwdRestore, SessionLaunchSpec};
use creso_chats_client::mcp::{DelegationTools, SessionMcp};
use creso_chats_client::protocol::{
    ChatSettings, EditorAnswer, EditorChange, EditorState, ForEditor, FromLogic, OfferedServers,
    Question,
};
use creso_ssh::SharedConnection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::{info, warn};

use crate::agent_registry::AgentRegistry;
use crate::clients::{ClientId, Clients};
use crate::context::{Cx, Host, ReadCx, Reads};
use crate::phone::Phone;
use crate::tools::Tools;

/// The editors and what they told about themselves.
#[derive(Debug, Default)]
pub struct Editors {
    /// In the order they came.
    list: BTreeMap<ClientId, EditorState>,
    /// What the editors that are gone told, the last one first. Without an editor the agents go
    /// on with it. It holds keys, so it is never written to the disk.
    last: Option<Box<EditorState>>,
    /// Every project an editor showed: the environment it has, if any, is known.
    known: BTreeSet<PathBuf>,
    /// The projects phones go on seeing although no editor shows them.
    for_phones: BTreeSet<PathBuf>,
    /// The logins to other computers of editors that are gone. This program ends them.
    left_hosts: Vec<SharedConnection>,
    /// All editors of a user share these; the newest ones count, whoever sent them.
    profiles: Option<Arc<AgentProfilesConfig>>,
    /// Who sent the profiles, and their number.
    profiles_from: Option<(ClientId, u64)>,
    /// The number of the last profiles each editor sent.
    profile_numbers: BTreeMap<ClientId, u64>,
    asked: HashMap<u64, (ClientId, Sender<EditorAnswer>)>,
    questions: u64,
}

impl Editors {
    /// A program that brings the accounts itself and has no editor.
    #[must_use]
    pub fn without_editor(profiles: Option<AgentProfilesConfig>) -> Self {
        Self {
            profiles: profiles.map(Arc::new),
            ..Self::default()
        }
    }

    /// The editor that came last speaks for what no project decides.
    fn newest(&self) -> Option<(ClientId, &EditorState)> {
        self.list.last_key_value().map(|(id, state)| (*id, state))
    }

    /// What counts for all projects: from the newest editor, or the last one that left.
    fn current(&self) -> Option<&EditorState> {
        let newest = self.newest().map(|(_, state)| state);
        newest.or(self.last.as_deref())
    }

    /// Whether the editor `id` runs without a window.
    pub(crate) fn is_windowless(&self, id: ClientId) -> bool {
        self.list.get(&id).is_some_and(|state| state.windowless)
    }

    /// Whether an editor is connected.
    #[must_use]
    pub fn any(&self) -> bool {
        !self.list.is_empty()
    }

    /// Keeps what an editor said that left. It had the projects `open`.
    fn remember(&mut self, mut state: EditorState, open: &[PathBuf]) {
        // What only it could do ends with it.
        state.moving = None;
        self.left_hosts.append(&mut state.hosts);
        state.pilots.clear();
        state.routines.clear();
        state.git.clear();
        if let Some(before) = self.last.take() {
            // Another editor may have had other projects.
            for (project, environment) in before.environments {
                if !open.contains(&project) {
                    state.environments.entry(project).or_insert(environment);
                }
            }
            for (project, servers) in before.project_servers {
                if !open.contains(&project) {
                    state.project_servers.entry(project).or_insert(servers);
                }
            }
        }
        self.last = Some(Box::new(state));
    }
}

/// What the editors told, for the manager after this one. It holds keys.
#[derive(Serialize, Deserialize)]
pub(crate) struct ForNext {
    state: EditorState,
    #[serde(default)]
    known: BTreeSet<PathBuf>,
    /// What phones sent last, so that nothing they send again is sent twice.
    #[serde(default)]
    pub(crate) sent: Vec<String>,
    #[serde(default)]
    for_phones: BTreeSet<PathBuf>,
    /// Open chats without a message, which are not on the disk.
    #[serde(default)]
    empty: Vec<Value>,
}

impl ForNext {
    /// Reads what the manager before this one said. `None` when it said nothing. That one was
    /// another version: what this one does not understand is left out. No message goes to the
    /// log, because it may name a key.
    pub(crate) fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        let lost = |err: &serde_json::Error| {
            let why = err.classify();
            warn!(
                ?why,
                "The state of the chat manager before this one is lost"
            );
        };
        let mut said: Value = serde_json::from_slice(bytes).inspect_err(lost).ok()?;
        match Self::deserialize(&said) {
            Ok(all) => return Some(all),
            Err(err) => warn!(why = ?err.classify(), "A part of that state is unknown"),
        }
        let state = said.get_mut("state")?;
        *state = understood(state);
        Self::deserialize(said).inspect_err(lost).ok()
    }

    pub(crate) fn write(&self) -> Vec<u8> {
        serde_json::to_vec(self)
            .inspect_err(|err| warn!(%err, "The next chat manager starts without the settings"))
            .unwrap_or_default()
    }
}

/// The parts of an [`EditorState`] that this version understands.
fn understood(state: &Value) -> Value {
    let mut understood = serde_json::Map::new();
    for (name, part) in state.as_object().into_iter().flatten() {
        let alone = serde_json::json!({ name: part });
        if EditorState::deserialize(alone).is_ok() {
            understood.insert(name.clone(), part.clone());
        } else {
            warn!(name, "The next chat manager does not understand a part");
        }
    }
    Value::Object(understood)
}

/// What no editor offers.
static NO_SERVERS: OfferedServers = OfferedServers {
    servers: Vec::new(),
    fingerprints: (0, 0),
};

/// What the logic knows from the editors.
pub trait ReadEditors: Reads<Editors> + Reads<Clients> + Reads<Tools> {
    fn editors(&self) -> Option<&Editors> {
        Reads::<Editors>::try_state(self)
    }

    /// The settings. Without an editor every feature keeps its default.
    #[must_use]
    fn settings(&self) -> Option<&ChatSettings> {
        Some(&self.editors()?.current()?.settings)
    }

    /// The accounts and preferences of the agent CLIs. Without them no chat can start.
    #[must_use]
    fn profiles(&self) -> Option<&AgentProfilesConfig> {
        self.editors()?.profiles.as_deref()
    }

    /// The editor that shows `project`, or the newest one.
    fn editor_of(&self, project: &Path) -> Option<(ClientId, &EditorState)> {
        let editors = self.editors()?;
        let shows = |id: ClientId| {
            let clients = Reads::<Clients>::try_state(self);
            clients.is_some_and(|clients| clients.shows(id, project))
        };
        let mut newest_first = editors.list.iter().rev();
        let shown = newest_first.find(|(id, _)| shows(**id));
        shown
            .map(|(id, state)| (*id, state))
            .or_else(|| editors.newest())
    }

    /// What the editor of `project` told, or the last one that left.
    fn told_about(&self, project: &Path) -> Option<&EditorState> {
        let editor = self.editor_of(project).map(|(_, state)| state);
        editor.or_else(|| self.editors()?.last.as_deref())
    }

    /// Whether an agent of `project` starts without what only an editor knows: its environment
    /// and the servers of extensions.
    #[must_use]
    fn lacks_editor(&self, project: &Path) -> bool {
        // A program without editors has none to miss.
        self.editors()
            .is_some_and(|e| e.last.is_some() && !e.any() && !e.known.contains(project))
    }

    /// The environment the editor of `project` runs in, as far as this program runs in another
    /// one. An agent on another computer gets that computer's.
    #[must_use]
    fn editor_environment(&self, project: &Path) -> Vec<(String, String)> {
        if creso_ssh::is_remote(project) {
            return Vec::new();
        }
        let told = self.told_about(project);
        told.map_or_default(|state| environment::difference(&state.environment.0))
    }

    /// The environment of an agent for `project`: the editor's, what the environment of the
    /// project adds, and `own`. Later ones win.
    #[must_use]
    fn launch_environment(
        &self,
        project: &Path,
        own: &[(String, String)],
    ) -> Vec<(String, String)> {
        let mut variables = self.editor_environment(project);
        let added = self
            .told_about(project)
            .and_then(|state| state.environments.get(project))
            .or_else(|| {
                // It may be open in none of the editors that are connected.
                let last = self.editors()?.last.as_deref()?;
                last.environments.get(project)
            });
        environment::put(&mut variables, added.map_or(&[], |added| &added.0));
        environment::put(&mut variables, own);
        variables
    }

    fn servers_of(&self, project: &Path) -> &OfferedServers {
        if creso_ssh::is_remote(project) {
            // The agent runs there, where the programs of the servers do not exist.
            return &NO_SERVERS;
        }
        self.told_about(project).map_or(&NO_SERVERS, |state| {
            let own = state.project_servers.get(project);
            own.unwrap_or(&state.servers)
        })
    }

    /// The fingerprint of the MCP servers a session of `project` would start with now.
    #[must_use]
    fn servers_fingerprint(&self, project: &Path) -> u64 {
        let inspects = Tools::inspects(self);
        let (without, with) = self.servers_of(project).fingerprints;
        if inspects && !creso_ssh::is_remote(project) {
            with
        } else {
            without
        }
    }

    /// Whether the folder at `path` is being renamed: nothing may open, load, or save there.
    #[must_use]
    fn is_moving(&self, path: &Path) -> bool {
        let states = self.editors().into_iter().flat_map(|e| e.list.values());
        states
            .filter_map(|state| state.moving.as_ref())
            .any(|(from, to)| path.starts_with(from) || path.starts_with(to))
    }

    /// Whether an editor is there that can create folders again.
    #[must_use]
    fn has_editor(&self) -> bool {
        self.editors().is_some_and(Editors::any)
    }
}

impl<H: Reads<Editors> + Reads<Clients> + Reads<Tools> + ?Sized> ReadEditors for H {}

/// How to create the folder of a chat again when it is missing (a removed worktree). Without
/// an editor it stays missing, and the agent reports it.
pub(crate) fn restore_cwd(
    project: &Path,
    folder: &Path,
    title: &str,
    cx: &ReadCx<'_>,
) -> Option<CwdRestore> {
    if folder == project || creso_ssh::is_remote(folder) || !cx.has_editor() {
        return None;
    }
    let (ask, asked) = bounded::<Sender<EditorAnswer>>(1);
    let question = Question::RestoreFolder {
        project: project.to_path_buf(),
        folder: folder.to_path_buf(),
        title: title.to_owned(),
    };
    // Ends with the agent, which keeps `ask`.
    cx.spawn(async move |cx| {
        while let Ok(reply) = asked.recv().await {
            let question = question.clone();
            let answer = cx.update(|cx| cx.ask_editor(question));
            if let Ok(answer) = answer.recv().await {
                let _ = reply.send(answer).await;
            }
        }
    })
    .detach();
    Some(CwdRestore::new(move |_| {
        let (reply, answer) = bounded(1);
        // Both only fail when the editor closed.
        let answer = ask.send_blocking(reply).ok().and_then(|()| {
            let answer = answer.recv_blocking();
            answer.ok()
        });
        match answer {
            Some(EditorAnswer::Restored(result)) => result,
            _ => Err(String::from("CresoEdit is closed")),
        }
    }))
}

impl dyn Host + '_ {
    fn editors_mut(&mut self) -> &mut Editors {
        self.default_global::<Editors>()
    }

    /// An editor tells what changed about it.
    pub(crate) fn editor_changed(&mut self, id: ClientId, changes: Vec<EditorChange>) {
        let mut servers = false;
        let mut hosts = false;
        let mut pinned = false;
        let mut priority = false;
        let editors = self.editors_mut();
        let came = !editors.list.contains_key(&id);
        let state = editors.list.entry(id).or_default();
        for change in changes {
            match &change {
                EditorChange::Profiles(number, profiles) => {
                    editors.profiles.clone_from(profiles);
                    editors.profiles_from = Some((id, *number));
                    editors.profile_numbers.insert(id, *number);
                }
                EditorChange::Servers(_) | EditorChange::ProjectServers(..) => servers = true,
                EditorChange::Hosts(_) => hosts = true,
                EditorChange::Settings(settings) => {
                    pinned =
                        state.settings.remote.pinned_projects != settings.remote.pinned_projects;
                    servers |= state.settings.tools != settings.tools;
                    priority = true;
                }
                EditorChange::Look(_)
                | EditorChange::Pilot(..)
                | EditorChange::Routines(..)
                | EditorChange::Git(..)
                | EditorChange::Environment(_)
                | EditorChange::ProjectEnvironment(..)
                | EditorChange::Moving(_)
                | EditorChange::Windowless(_) => {}
            }
            state.apply(change);
        }
        if hosts {
            self.use_hosts();
        }
        if priority && let Some(settings) = self.settings() {
            creso_agents::cpu_priority::set_lowered(settings.lower_priority);
        }
        if pinned {
            self.pin_projects();
        }
        Tools::follow_editors(self);
        if servers {
            AgentRegistry::mark_changed_servers(self);
        }
        if came {
            phones::editor_came(self);
        }
        Phone::follow_editors(self);
    }

    /// An editor is gone. What it was asked stays without an answer.
    pub(crate) fn editor_left(&mut self, id: ClientId) {
        if !self
            .try_global::<Editors>()
            .is_some_and(|e| e.list.contains_key(&id))
        {
            return;
        }
        let clients = Reads::<Clients>::try_state(self);
        let (open, at_end) =
            clients.map_or_default(|clients| (clients.open_in(id), clients.open_at_end(id)));
        let editors = self.editors_mut();
        let mut had_hosts = false;
        if let Some(state) = editors.list.remove(&id) {
            had_hosts = !state.hosts.is_empty();
            editors.remember(state, &open);
        }
        editors.asked.retain(|_, (asked, _)| *asked != id);
        editors.profile_numbers.remove(&id);
        if editors.profiles_from.is_some_and(|(from, _)| from == id) {
            // The settings are the same for all: another editor saves them now.
            let other = editors.profile_numbers.last_key_value();
            editors.profiles_from = other.map(|(id, number)| (*id, *number));
        }
        let others = editors.any();
        if !others {
            editors.keep_for_phones(at_end);
        }
        self.release_hosts();
        if had_hosts {
            self.use_hosts();
        }
        self.pin_projects();
        if others {
            AgentRegistry::mark_changed_servers(self);
        }
        Phone::editor_left(id, self);
    }

    /// An editor shows `project`, so its environment is known.
    pub(crate) fn project_shown(&mut self, project: &Path) {
        if self.has_global::<Editors>() {
            self.editors_mut().known.insert(project.to_path_buf());
        }
    }

    /// What the next manager needs to go on without an editor.
    pub(crate) fn editors_for_next(&self) -> Option<ForNext> {
        let editors = self.try_global::<Editors>()?;
        let mut state = editors.current()?.clone();
        state.profiles.clone_from(&editors.profiles);
        for other in editors.list.values().chain(editors.last.as_deref()) {
            for (project, environment) in &other.environments {
                let project = state.environments.entry(project.clone());
                project.or_insert_with(|| environment.clone());
            }
            for (project, servers) in &other.project_servers {
                let project = state.project_servers.entry(project.clone());
                project.or_insert_with(|| servers.clone());
            }
        }
        // The connections stay for what waits in their projects.
        (state.moving, state.hosts) = (None, editors.left_hosts.clone());
        state.pilots.clear();
        state.routines.clear();
        state.git.clear();
        Some(ForNext {
            state,
            known: editors.known.clone(),
            sent: Vec::new(),
            for_phones: self.projects_for_next(),
            empty: self
                .try_global::<AgentRegistry>()
                .map_or_default(AgentRegistry::empty_for_next),
        })
    }

    /// The projects phones see: the editors that are open come to the next manager later.
    fn projects_for_next(&self) -> BTreeSet<PathBuf> {
        let editors = self.try_global::<Editors>();
        let serves = editors.and_then(Editors::current);
        if serves.is_none_or(|state| !state.settings.remote.enabled) {
            return BTreeSet::new();
        }
        let open = Reads::<Clients>::try_state(self).map_or_default(Clients::all_open);
        let kept = editors
            .into_iter()
            .flat_map(|e| e.for_phones.iter().cloned());
        kept.chain(open).collect()
    }

    /// Goes on with what the manager before this one knew.
    pub(crate) fn editors_from_before(&mut self, before: ForNext) {
        let editors = self.editors_mut();
        editors.profiles.clone_from(&before.state.profiles);
        editors.known = before.known;
        editors.for_phones = before.for_phones;
        let settings = before.state.settings.clone();
        let mut last = before.state;
        editors.left_hosts = std::mem::take(&mut last.hosts);
        editors.last = Some(Box::new(last));
        creso_agents::cpu_priority::set_lowered(settings.lower_priority);
        self.use_hosts();
        self.pin_projects();
        Tools::follow_editors(self);
        AgentRegistry::empty_from_before(before.empty, self);
        Phone::sent_before(before.sent, self);
        Phone::follow_editors(self);
    }

    /// Ends the logins that editors left and that no agent needs any more, or all of them.
    pub(crate) fn release_hosts(&mut self) {
        let left = self.try_global::<Editors>().map(|e| &e.left_hosts);
        if left.is_none_or(Vec::is_empty) {
            return;
        }
        let needed = AgentRegistry::needed_hosts(self);
        let left = &mut self.editors_mut().left_hosts;
        let ended: Vec<_> = left
            .extract_if(.., |host| !needed.contains(host.host()) || !host.is_open())
            .collect();
        if ended.is_empty() {
            return;
        }
        self.use_hosts();
        let end = self.background_executor().spawn(async move {
            for host in ended {
                info!(
                    host = host.host(),
                    "No agent needs this SSH connection any more"
                );
                host.end();
            }
        });
        end.detach();
    }

    /// Ends the logins that editors left, before this program ends. It blocks shortly for each.
    pub(crate) fn end_all_hosts(&mut self) {
        if self.has_global::<Editors>() {
            for host in std::mem::take(&mut self.editors_mut().left_hosts) {
                host.end();
            }
        }
    }

    /// Uses the connections to other computers that any editor keeps open, and the ones that
    /// editors left while agents work over them.
    fn use_hosts(&self) {
        let editors = self.try_global::<Editors>();
        let states = editors.into_iter().flat_map(|e| e.list.values());
        let left = editors.into_iter().flat_map(|e| &e.left_hosts);
        let mut hosts: BTreeMap<_, _> = BTreeMap::new();
        for host in states.flat_map(|state| &state.hosts).chain(left) {
            hosts.insert(host.host().to_owned(), host.clone());
        }
        creso_ssh::registry::keep_shared(hosts.into_values().collect());
    }

    /// Keeps the projects loaded that any editor wants for its Remote Companion.
    pub(crate) fn pin_projects(&mut self) {
        let editors = self.try_global::<Editors>();
        let states = editors.into_iter().flat_map(|editors| {
            let last = editors.last.as_deref().filter(|_| !editors.any());
            editors.list.values().chain(last)
        });
        let mut pinned: Vec<PathBuf> = states
            .flat_map(|state| state.settings.remote.pinned_projects.iter().cloned())
            .chain(
                editors
                    .into_iter()
                    .flat_map(|e| e.for_phones.iter().cloned()),
            )
            .collect();
        pinned.sort_unstable();
        pinned.dedup();
        AgentRegistry::set_pinned_projects(&pinned, self);
    }

    pub(crate) fn editor_answered(&mut self, id: ClientId, number: u64, answer: EditorAnswer) {
        let asked = &mut self.editors_mut().asked;
        if asked.get(&number).is_some_and(|(asked, _)| *asked == id)
            && let Some((_, reply)) = asked.remove(&number)
        {
            // Nobody waits any more when the agent was stopped meanwhile.
            let _ = reply.try_send(answer);
        }
    }

    /// Asks the editor of a project. The receiver closes without an answer when there is none.
    pub(crate) fn ask_editor(&mut self, question: Question) -> Receiver<EditorAnswer> {
        let (reply, answer) = bounded(1);
        let project = match &question {
            Question::RestoreFolder { project, .. }
            | Question::ChangedFiles { project, .. }
            | Question::UnsavedFiles { project } => project,
            Question::Tool { caller, .. } => &caller.project_root,
        };
        if let Some((id, _)) = self.editor_of(project) {
            let editors = self.editors_mut();
            editors.questions += 1;
            let number = editors.questions;
            editors.asked.insert(number, (id, reply));
            self.deliver(id, FromLogic::Editor(ForEditor::Ask { number, question }));
        }
        answer
    }

    /// Saves the accounts and preferences of the agent CLIs.
    pub(crate) fn save_profiles(&mut self, profiles: AgentProfilesConfig) {
        let profiles = Arc::new(profiles);
        let editors = self.editors_mut();
        editors.profiles = Some(Arc::clone(&profiles));
        // The other editors see the file change.
        if let Some((id, based_on)) = editors.profiles_from {
            let save = ForEditor::SaveProfiles { based_on, profiles };
            self.deliver(id, FromLogic::Editor(save));
        }
    }

    /// Adds the MCP servers for the chat `chat_id` to `spec`: the ones of the user and of
    /// extensions, and the editor's own with the tools the chat may use.
    fn attach_mcp(
        &self,
        spec: &mut SessionLaunchSpec,
        project: &Path,
        run_cwd: &Path,
        chat_id: &str,
        delegates: bool,
    ) -> SessionMcp {
        let offered = self.servers_of(project).clone();
        spec.mcp_servers = offered
            .servers
            .iter()
            .map(|offered| offered.server.clone())
            .collect();
        let access = Tools::attach(spec, project, run_cwd, chat_id, delegates, self);
        let (without, with) = offered.fingerprints;
        SessionMcp {
            // The editor's own server stays silent in the chat header.
            labels: offered.servers.iter().map(|o| o.label.clone()).collect(),
            server_labels: offered
                .servers
                .iter()
                .map(|offered| (offered.server.key.clone(), offered.label.clone()))
                .collect(),
            // It follows the read-only tools only: a chat's own delegation switch is no server
            // change to report.
            fingerprint: if access.inspect { with } else { without },
            builtin_attached: !access.is_empty(),
            without_editor: self.lacks_editor(project),
            delegate_wanted: delegates
                && self
                    .settings()
                    .is_some_and(|settings| settings.delegation.is_active()),
            delegation_tools: if access.delegate {
                DelegationTools::Attached
            } else {
                DelegationTools::Missing
            },
        }
    }
}

/// Adds the MCP servers and the guidance for delegation to `spec`.
pub(crate) fn attach(
    spec: &mut SessionLaunchSpec,
    project: &Path,
    run_cwd: &Path,
    chat_id: &str,
    cx: &Cx<'_>,
) -> SessionMcp {
    let delegates = AgentRegistry::chat_delegation_enabled(project, chat_id, cx);
    let mut mcp = cx.attach_mcp(spec, project, run_cwd, chat_id, delegates);
    if mcp.delegation_tools.attached()
        && let Some(guidance) = AgentRegistry::launch_guidance(spec.provider, cx)
    {
        spec.system_instructions = Some(guidance);
        // Codex only applies it when it could read its own configuration, so its first
        // message still carries the guidance; Claude always gets it.
        if spec.provider == creso_agents::ProviderId::Claude {
            mcp.delegation_tools = DelegationTools::Guided;
        }
    }
    mcp
}
