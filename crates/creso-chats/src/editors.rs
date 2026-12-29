//! What belongs to the editors that are connected.
//!
//! Accounts, settings, environments, MCP servers, the local history, and removed worktrees: an
//! editor tells what the logic needs of them ([`EditorState`]) and does what only it can
//! ([`ForEditor`]). Every method here says what happens without an editor.

mod environment;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_channel::{Receiver, Sender, bounded};
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::creso_mcp::transport::generate_token;
use creso_agents::creso_mcp::{CRESOEDIT_MCP_SERVER_KEY, ToolAccess, build_launch_server};
use creso_agents::{AgentProfilesConfig, CwdRestore, SessionLaunchSpec};
use creso_chats_client::mcp::{DelegationTools, SessionMcp};
use creso_chats_client::protocol::{
    ChatSettings, EditorAnswer, EditorChange, EditorState, ForEditor, FromLogic, McpToken,
    OfferedServers, Question,
};
use creso_chats_client::turns::TurnActivity;
use creso_history::ChatFileChange;
use tracing::warn;

use crate::agent_registry::AgentRegistry;
use crate::clients::{ClientId, Clients};
use crate::context::{Cx, Host, ReadCx, Reads, Task};

/// The editors and what they told about themselves.
#[derive(Debug, Default)]
pub struct Editors {
    /// In the order they came.
    list: BTreeMap<ClientId, EditorState>,
    /// All editors of a user share these; the newest ones count, whoever sent them.
    profiles: Option<Arc<AgentProfilesConfig>>,
    /// Who sent the profiles, and their number.
    profiles_from: Option<(ClientId, u64)>,
    /// The number of the last profiles each editor sent.
    profile_numbers: BTreeMap<ClientId, u64>,
    /// The editor whose tools the agent of a chat uses, by project and chat.
    serving: HashMap<(PathBuf, String), ClientId>,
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
}

/// What no editor offers.
static NO_SERVERS: OfferedServers = OfferedServers {
    servers: Vec::new(),
    fingerprints: (0, 0),
};

/// What the logic knows from the editors.
pub trait ReadEditors: Reads<Editors> + Reads<Clients> {
    fn editors(&self) -> Option<&Editors> {
        Reads::<Editors>::try_state(self)
    }

    /// The settings. Without an editor every feature keeps its default.
    #[must_use]
    fn settings(&self) -> Option<&ChatSettings> {
        let (_, state) = self.editors()?.newest()?;
        Some(&state.settings)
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

    /// The environment the editor of `project` runs in, as far as this program runs in another
    /// one. An agent on another computer gets that computer's.
    #[must_use]
    fn editor_environment(&self, project: &Path) -> Vec<(String, String)> {
        if creso_ssh::is_remote(project) {
            return Vec::new();
        }
        let editor = self.editor_of(project);
        editor.map_or_default(|(_, state)| environment::difference(&state.environment.0))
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
            .editor_of(project)
            .and_then(|(_, state)| state.environments.get(project));
        environment::put(&mut variables, added.map_or(&[], |added| &added.0));
        environment::put(&mut variables, own);
        variables
    }

    fn servers_of(&self, project: &Path) -> &OfferedServers {
        if creso_ssh::is_remote(project) {
            // The agent runs there, where the programs of the servers do not exist.
            return &NO_SERVERS;
        }
        self.editor_of(project).map_or(&NO_SERVERS, |(_, state)| {
            let own = state.project_servers.get(project);
            own.unwrap_or(&state.servers)
        })
    }

    /// The fingerprint of the MCP servers a session of `project` would start with now.
    #[must_use]
    fn servers_fingerprint(&self, project: &Path) -> u64 {
        let editor = self.editor_of(project);
        let tools = editor.and_then(|(_, state)| state.tools.as_ref());
        let inspects = tools.is_some_and(|tools| tools.access.inspect);
        let (without, with) = self.servers_of(project).fingerprints;
        if inspects && !creso_ssh::is_remote(project) {
            with
        } else {
            without
        }
    }

    /// Whether the agent of a chat was given the tools of an editor that is gone.
    #[must_use]
    fn lost_tools(&self, project: &Path, chat_id: &str) -> bool {
        self.editors().is_some_and(|editors| {
            let chat = (project.to_path_buf(), chat_id.to_owned());
            let serving = editors.serving.get(&chat);
            serving.is_some_and(|id| !editors.list.contains_key(id))
        })
    }

    /// Whether the folder at `path` is being renamed: nothing may open, load, or save there.
    #[must_use]
    fn is_moving(&self, path: &Path) -> bool {
        let states = self.editors().into_iter().flat_map(|e| e.list.values());
        states
            .filter_map(|state| state.moving.as_ref())
            .any(|(from, to)| path.starts_with(from) || path.starts_with(to))
    }

    /// Whether a local history records what the turns of a chat change. Without an editor: no,
    /// and a chat that goes on with another agent gets no list of changed files.
    #[must_use]
    fn records_history(&self) -> bool {
        self.editors().is_some_and(|e| e.newest().is_some())
    }
}

impl<H: Reads<Editors> + Reads<Clients> + ?Sized> ReadEditors for H {}

/// How to create the folder of a chat again when it is missing (a removed worktree). Without
/// an editor it stays missing, and the agent reports it.
pub(crate) fn restore_cwd(
    project: &Path,
    folder: &Path,
    title: &str,
    cx: &ReadCx<'_>,
) -> Option<CwdRestore> {
    if folder == project || creso_ssh::is_remote(folder) || !cx.records_history() {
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
        let state = editors.list.entry(id).or_default();
        for change in changes {
            match &change {
                EditorChange::Profiles(number, profiles) => {
                    editors.profiles.clone_from(profiles);
                    editors.profiles_from = Some((id, *number));
                    editors.profile_numbers.insert(id, *number);
                }
                EditorChange::Tools(_)
                | EditorChange::Servers(_)
                | EditorChange::ProjectServers(..) => servers = true,
                EditorChange::Hosts(_) => hosts = true,
                EditorChange::Settings(settings) => {
                    pinned = state.settings.pinned != settings.pinned;
                    priority = true;
                }
                EditorChange::Environment(_)
                | EditorChange::ProjectEnvironment(..)
                | EditorChange::Moving(_) => {}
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
        if servers {
            AgentRegistry::mark_changed_servers(self);
        }
    }

    /// An editor is gone. What it was asked stays without an answer.
    pub(crate) fn editor_left(&mut self, id: ClientId) {
        if !self
            .try_global::<Editors>()
            .is_some_and(|e| e.list.contains_key(&id))
        {
            return;
        }
        let editors = self.editors_mut();
        editors.list.remove(&id);
        editors.asked.retain(|_, (asked, _)| *asked != id);
        editors.profile_numbers.remove(&id);
        if editors.profiles_from.is_some_and(|(from, _)| from == id) {
            // The settings are the same for all: another editor saves them now.
            let other = editors.profile_numbers.last_key_value();
            editors.profiles_from = other.map(|(id, number)| (*id, *number));
        }
        let others = !editors.list.is_empty();
        self.use_hosts();
        self.pin_projects();
        if others {
            AgentRegistry::mark_changed_servers(self);
        }
    }

    /// Uses the connections to other computers that any editor keeps open.
    fn use_hosts(&self) {
        let editors = self.try_global::<Editors>();
        let states = editors.into_iter().flat_map(|e| e.list.values());
        let mut hosts: BTreeMap<_, _> = BTreeMap::new();
        for host in states.flat_map(|state| &state.hosts) {
            hosts.insert(host.host().to_owned(), host.clone());
        }
        creso_ssh::registry::keep_shared(hosts.into_values().collect());
    }

    /// Keeps the projects loaded that any editor wants for its Remote Companion.
    pub(crate) fn pin_projects(&mut self) {
        let editors = self.try_global::<Editors>();
        let states = editors.into_iter().flat_map(|e| e.list.values());
        let mut pinned: Vec<PathBuf> = states
            .flat_map(|state| state.settings.pinned.iter().cloned())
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
    fn ask_editor(&mut self, question: Question) -> Receiver<EditorAnswer> {
        let (reply, answer) = bounded(1);
        let (Question::RestoreFolder { project, .. } | Question::ChangedFiles { project, .. }) =
            &question;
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

    /// A turn started, changed files, or ended, for the local history. Without an editor: lost.
    pub(crate) fn record_turn_activity(&mut self, activity: TurnActivity, project: &Path) {
        if let Some((id, _)) = self.editor_of(project) {
            let project = project.to_path_buf();
            let activity = ForEditor::TurnActivity { project, activity };
            self.deliver(id, FromLogic::Editor(activity));
        }
    }

    /// Files the turns of a chat changed, read from the local history. Without an editor: none.
    pub(crate) fn chat_file_changes(
        &mut self,
        project: &Path,
        chat_id: &str,
    ) -> Task<Vec<ChatFileChange>> {
        let answer = self.ask_editor(Question::ChangedFiles {
            project: project.to_path_buf(),
            chat_id: chat_id.to_owned(),
        });
        self.spawn(async move |_| match answer.recv().await {
            Ok(EditorAnswer::ChangedFiles(files)) => files,
            _ => Vec::new(),
        })
    }

    /// The agent of a chat is gone: its access to the MCP server of the editors ends.
    pub(crate) fn revoke_chat(&mut self, project: &Path, chat_id: &str) {
        let chat = (project.to_path_buf(), chat_id.to_owned());
        self.editors_mut().serving.remove(&chat);
        let editors = self.try_global::<Editors>();
        let with_tools = |e: &Editors| {
            let states = e.list.iter().filter(|(_, state)| state.tools.is_some());
            states.map(|(id, _)| *id).collect::<Vec<_>>()
        };
        for id in editors.map_or_default(with_tools) {
            let revoke = ForEditor::RevokeTools {
                project: project.to_path_buf(),
                chat_id: chat_id.to_owned(),
            };
            self.deliver(id, FromLogic::Editor(revoke));
        }
    }

    /// Adds the MCP servers for the chat `chat_id` to `spec`: the ones of the user and of
    /// extensions, and the editor's own with the tools the chat may use.
    fn attach_mcp(
        &mut self,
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
        let access = self.attach_tools(spec, project, run_cwd, chat_id, delegates);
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

    /// Adds the MCP server of the editor and returns the tools the chat gets.
    fn attach_tools(
        &mut self,
        spec: &mut SessionLaunchSpec,
        project: &Path,
        run_cwd: &Path,
        chat_id: &str,
        delegates: bool,
    ) -> ToolAccess {
        if spec.oneshot_text || creso_ssh::is_remote(project) || creso_ssh::is_remote(run_cwd) {
            return ToolAccess::default();
        }
        let editor = self.editor_of(project);
        let Some((id, tools)) = editor.and_then(|(id, state)| Some((id, state.tools.clone()?)))
        else {
            return ToolAccess::default();
        };
        // Unattended runs (Pilot, routines) have nobody watching for a dialog.
        let propose =
            tools.access.propose && spec.access == creso_agents::SessionAccess::Interactive;
        let access = ToolAccess {
            inspect: tools.access.inspect,
            delegate: tools.access.delegate && delegates,
            propose,
            propose_mcp: propose && tools.access.propose_mcp,
            live: false,
        };
        if access.is_empty() {
            return access;
        }
        let token = match generate_token() {
            Ok(token) => token,
            Err(err) => {
                warn!(%err, "Could not generate a token for the CresoEdit MCP server");
                return ToolAccess::default();
            }
        };
        spec.mcp_servers
            .retain(|server| server.key != CRESOEDIT_MCP_SERVER_KEY);
        spec.mcp_servers.push(build_launch_server(
            &tools.executable,
            &tools.socket,
            &token,
            access,
            tools.delegate_timeout_secs,
        ));
        let allow = ForEditor::AllowTools {
            token: McpToken(token),
            caller: CallerIdentity {
                chat_id: chat_id.to_owned(),
                project_root: project.to_path_buf(),
                cwd: run_cwd.to_path_buf(),
                access,
            },
        };
        self.deliver(id, FromLogic::Editor(allow));
        let chat = (project.to_path_buf(), chat_id.to_owned());
        self.editors_mut().serving.insert(chat, id);
        access
    }
}

/// Adds the MCP servers and the guidance for delegation to `spec`.
pub(crate) fn attach(
    spec: &mut SessionLaunchSpec,
    project: &Path,
    run_cwd: &Path,
    chat_id: &str,
    cx: &mut Cx<'_>,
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
