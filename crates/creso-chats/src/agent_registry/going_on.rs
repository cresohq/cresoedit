//! Why the chat manager goes on without an editor, and what waits in chats when it ends.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_agents::{
    AgentEvent, AgentRunState, LocalSessionId, PendingUsageLimitContinue, StoredChat,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::warn;

use super::{AgentRegistry, StoreLoadState};
use crate::agent_panel::AgentSessionState;
use crate::clients::Clients;
use crate::context::Cx;
use crate::tools::Tools;

/// How long an agent may take to stop before its program is ended.
const STOP_LIMIT: Duration = Duration::from_secs(5);

/// What a chat works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkKind {
    /// An agent answers.
    Answer,
    /// An agent waits for the user.
    Question,
    /// An agent left something running, or wakes up on its own.
    Background,
}

impl WorkKind {
    /// Its name between programs of any version.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Answer => "answer",
            Self::Question => "question",
            Self::Background => "background",
        }
    }
}

/// What the user expects to happen later without doing anything. It is saved, so it also
/// happens after the manager was replaced or killed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Waiting {
    /// The projects with planned or queued messages, or with one of `limits`.
    projects: BTreeSet<PathBuf>,
    /// Chats that go on once their usage limit was reset.
    limits: Vec<LimitWait>,
    /// The projects phones see because of `cresocli remote`. While there are any, the Companion
    /// comes back after a crash.
    phones: BTreeSet<PathBuf>,
    /// When the computer started that `phones` is about.
    phones_since: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LimitWait {
    project: PathBuf,
    chat_id: String,
    until: PendingUsageLimitContinue,
}

impl Waiting {
    /// Whether no chat waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.projects.is_empty()
    }

    /// `computer_start` is asked only when there are `phones`.
    pub(crate) fn note_phones(
        &mut self,
        phones: BTreeSet<PathBuf>,
        computer_start: impl FnOnce() -> Option<String>,
    ) {
        let is_any = !phones.is_empty();
        self.phones = phones;
        self.phones_since = is_any.then(computer_start).flatten();
    }

    /// Returns whether there were any.
    pub(crate) fn forget_phones(&mut self) -> bool {
        self.phones_since = None;
        !std::mem::take(&mut self.phones).is_empty()
    }

    /// The projects phones see because of `cresocli remote`, unless the computer was started
    /// since: a chat in a terminal must not open its port then.
    pub(crate) fn phones(
        &self,
        computer_start: impl FnOnce() -> Option<String>,
    ) -> BTreeSet<PathBuf> {
        let is_same = self.phones_since.is_some() && self.phones_since == computer_start();
        if is_same {
            self.phones.clone()
        } else {
            BTreeSet::new()
        }
    }
}

/// A question of an agent. Another one of the same chat is not equal.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct OpenQuestion {
    pub(crate) project: PathBuf,
    pub(crate) chat_id: String,
    pub(crate) request: String,
    pub(crate) title: String,
}

impl AgentRegistry {
    /// The chats something works in, by project and id, with what it is and their titles.
    #[must_use]
    pub fn working_chats(
        &self,
        now: std::time::SystemTime,
    ) -> BTreeMap<(PathBuf, String), (WorkKind, String)> {
        let chats = self.workspaces.iter().flat_map(|(path, runtime)| {
            let chats = runtime.sessions.iter();
            chats.map(move |chat| (path, chat))
        });
        chats
            .filter_map(|(path, chat)| {
                let kind = if chat.run_state == AgentRunState::WaitingForApproval
                    || chat.pending_plan.is_some()
                    || chat.setup.is_open()
                {
                    WorkKind::Question
                } else if chat.run_state.is_busy() || chat.rewinding {
                    WorkKind::Answer
                } else if chat.background.keeps_alive(now) || chat.delegation.wake.is_some() {
                    WorkKind::Background
                } else {
                    return None;
                };
                let key = (path.clone(), chat.chat_id.clone());
                Some((key, (kind, chat.title.clone())))
            })
            .chain(self.imports.keys().map(|path| {
                (
                    (path.clone(), String::from("external-import")),
                    (WorkKind::Background, String::new()),
                )
            }))
            .collect()
    }

    /// A project with one chat, which works or not.
    #[cfg(all(test, unix))]
    pub(crate) fn let_one_work(project: &Path, works: bool, cx: &mut Cx<'_>) {
        cx.update_global::<Self, _>(|registry, _| {
            let new = || super::runtime::WorkspaceAgentRuntime::new(project, false);
            let runtime = registry.workspaces.entry(project.to_path_buf());
            let runtime = runtime.or_insert_with(new);
            let mut chat = AgentSessionState::new(
                1,
                String::from("chat"),
                project.to_path_buf(),
                creso_agents::ProviderId::Codex,
                None,
                None,
                String::from("Chat"),
            );
            chat.run_state = if works {
                AgentRunState::Working
            } else {
                AgentRunState::Idle
            };
            runtime.sessions = vec![chat];
        });
    }

    /// The other computers on which something works or waits.
    pub(crate) fn needed_hosts(cx: &Cx<'_>) -> BTreeSet<String> {
        let Some(registry) = cx.try_global::<Self>() else {
            return BTreeSet::new();
        };
        let working = registry.working_chats(cx.time()).into_keys();
        let projects = working.map(|(project, _)| project);
        let projects = projects.chain(registry.waiting().projects);
        projects
            .filter_map(|project| {
                creso_ssh::RemotePath::parse(&project).map(|remote| remote.host().to_owned())
            })
            .collect()
    }

    /// The questions of agents that wait for the user.
    pub(crate) fn open_questions(&self) -> Vec<OpenQuestion> {
        let chats = self.workspaces.iter().flat_map(|(path, runtime)| {
            let chats = runtime.sessions.iter();
            chats.map(move |chat| (path, chat))
        });
        let open = chats.filter_map(|(path, chat)| {
            let request = match (&chat.pending_permission, &chat.pending_plan) {
                (Some(permission), _) => permission.request_id.clone(),
                (None, Some(_)) => String::from("plan"),
                // Shown again under another name, it is still the same question.
                (None, None) => chat.setup.waiting().map(|_| String::from("setup"))?,
            };
            Some(OpenQuestion {
                project: path.clone(),
                chat_id: chat.chat_id.clone(),
                request,
                title: chat.title.clone(),
            })
        });
        open.collect()
    }

    /// What happens later without the user.
    #[must_use]
    pub fn waiting(&self) -> Waiting {
        let mut waiting = Waiting::default();
        for (path, runtime) in &self.workspaces {
            for chat in &runtime.sessions {
                if let Some(until) = &chat.usage_limit_continue {
                    waiting.limits.push(LimitWait {
                        project: path.clone(),
                        chat_id: chat.chat_id.clone(),
                        until: until.clone(),
                    });
                }
                let has_messages =
                    !chat.prompt_queue.is_empty() || !chat.scheduled_prompts.is_empty();
                // The user has to resume a paused chat first.
                if has_messages && !chat.queue_paused || chat.usage_limit_continue.is_some() {
                    waiting.projects.insert(path.clone());
                }
            }
        }
        // What is not loaded yet waits as well.
        for path in &self.resuming.projects {
            let limits = self.resuming.limits.iter();
            let limits = limits.filter(|wait| wait.project == *path);
            waiting.limits.extend(limits.cloned());
            waiting.projects.insert(path.clone());
        }
        waiting
    }

    /// Goes on with what waited when the manager before this one ended.
    pub fn resume_waiting(waiting: Waiting, cx: &mut Cx<'_>) {
        if waiting.is_empty() || !cx.has_global::<Self>() {
            return;
        }
        let projects = waiting.projects.clone();
        cx.update_global::<Self, _>(|registry, _| {
            for path in &projects {
                registry.ensure_workspace_mut(path, false);
            }
            registry.resuming = waiting;
        });
        for path in projects {
            let state = cx.global::<Self>().workspaces.get(&path);
            // An editor may have opened it meanwhile.
            if state.is_some_and(|runtime| runtime.load_state == StoreLoadState::Loaded) {
                Self::resume_project(&path, cx);
            } else {
                Self::load_workspace_store_async(path, cx);
            }
        }
    }

    /// The chats of a project are loaded: those that waited for a usage limit wait again.
    pub(super) fn resume_project(canonical_cwd: &Path, cx: &mut Cx<'_>) {
        let registry = cx.global::<Self>();
        if !registry.resuming.projects.contains(canonical_cwd) {
            return;
        }
        let continues = cx
            .settings()
            .is_none_or(|settings| settings.continue_after_limit);
        cx.update_global::<Self, _>(|registry, _| {
            registry.resuming.projects.remove(canonical_cwd);
            let of_project = |wait: &mut LimitWait| wait.project == canonical_cwd;
            let limits: Vec<_> = registry
                .resuming
                .limits
                .extract_if(.., of_project)
                .collect();
            let runtime = registry.workspaces.get_mut(canonical_cwd);
            let Some(runtime) = runtime.filter(|_| continues) else {
                return;
            };
            for wait in limits {
                let mut chats = runtime.sessions.iter_mut();
                let chat = chats.find(|chat| chat.chat_id == wait.chat_id);
                if let Some(chat) = chat.filter(|chat| !chat.run_state.is_busy()) {
                    chat.usage_limit_continue.get_or_insert(wait.until);
                }
            }
        });
        Self::reschedule_usage_limit_timer(cx);
    }

    /// The chats without a message in the projects that a program shows. Nobody saves them, but
    /// the user may be typing in one.
    fn empty_chats(cx: &Cx<'_>) -> Vec<(PathBuf, StoredChat)> {
        let clients = cx.try_global::<Clients>();
        let (Some(registry), Some(clients)) = (cx.try_global::<Self>(), clients) else {
            return Vec::new();
        };
        let open = clients.all_shown();
        let shown = registry.workspaces.iter();
        let shown = shown.filter(|(path, _)| open.contains(*path));
        let empty = shown.flat_map(|(path, runtime)| {
            let chats = runtime.sessions.iter().filter(|chat| {
                let is_saved = runtime.saved.has(&chat.chat_id);
                !chat.ephemeral && !chat.has_persistable_content() && !is_saved
            });
            chats.map(move |chat| {
                let mut stored = chat.to_stored_chat(false);
                // The agent has nothing to go on with either.
                stored.remote_session_id = None;
                (path.clone(), stored)
            })
        });
        empty.collect()
    }

    /// The empty chats for the next manager, noted when this one began to end.
    pub(crate) fn empty_for_next(&self) -> Vec<Value> {
        let chats = self.empty_chats.iter().map(serde_json::to_value);
        let chats = chats.filter_map(|chat| {
            chat.inspect_err(|err| warn!(%err, "An empty chat is lost"))
                .ok()
        });
        chats.collect()
    }

    /// Takes over the empty chats of the manager before this one.
    pub(crate) fn empty_from_before(empty: Vec<Value>, cx: &mut Cx<'_>) {
        if empty.is_empty() || !cx.has_global::<Self>() {
            return;
        }
        let chats = empty.into_iter().map(serde_json::from_value);
        let chats = chats.filter_map(|chat| {
            chat.inspect_err(|err| warn!(%err, "An empty chat is lost"))
                .ok()
        });
        let chats = chats.collect();
        cx.update_global::<Self, _>(|registry, _| registry.empty_chats = chats);
    }

    /// Stops everything that works, as the user would in every chat, and what would go on by
    /// itself after a usage limit. Planned messages stay.
    pub fn stop_all_work(cx: &mut Cx<'_>) {
        Self::cancel_all_usage_limit_continues(cx);
        let Some(registry) = cx.try_global::<Self>() else {
            return;
        };
        let working = registry.working_chats(cx.time());
        for ((project, chat_id), (kind, _)) in working {
            if kind == WorkKind::Background {
                Self::end_chat_work(&project, &chat_id, cx);
            } else if let Some(id) = Self::id_of(&project, &chat_id, cx)
                && let Err(err) = Self::cancel_turn(&project, id, cx)
            {
                warn!(%err, chat_id, "Could not stop an agent");
            }
        }
        cx.spawn(async move |cx| {
            cx.background_executor().timer(STOP_LIMIT).await;
            cx.update(|cx| {
                let registry = cx.try_global::<Self>();
                let left = registry.map_or_default(|registry| registry.working_chats(cx.time()));
                for (project, chat_id) in left.into_keys() {
                    Self::end_chat_work(&project, &chat_id, cx);
                }
            });
        })
        .detach();
    }

    fn id_of(project: &Path, chat_id: &str, cx: &Cx<'_>) -> Option<LocalSessionId> {
        let registry = cx.try_global::<Self>()?;
        let chat = registry.workspaces.get(project)?.sessions.iter();
        let mut chat = chat.filter(|chat| chat.chat_id == chat_id);
        chat.next().map(|chat| chat.local_id)
    }

    /// Ends the program of a chat with everything it runs. The chat can go on later.
    fn end_chat_work(project: &Path, chat_id: &str, cx: &mut Cx<'_>) {
        let Some(id) = Self::id_of(project, chat_id, cx) else {
            return;
        };
        let was_busy = Self::with_session_mut(project, id, cx, |chat| {
            chat.clear_permissions();
            chat.pending_plan = None;
            chat.setup.stop();
            chat.run_state.is_busy()
        });
        if was_busy == Some(true) {
            // For everybody who waits for the turn it ended like any other.
            let ended = AgentEvent::TurnCompleted {
                local_id: id,
                stop_reason: Some(String::from("cancelled")),
            };
            Self::apply_agent_event_batch(vec![ended], cx);
        }
        cx.update_global::<Self, _>(|registry, _| registry.close_hub_session(id));
        Self::with_session_mut(project, id, cx, AgentSessionState::mark_parked);
        Self::persist_live_session(project, id, cx);
        Tools::revoke_chat(project, chat_id, cx);
    }

    /// A new version waits to take over as soon as nothing works, or does not any more.
    pub fn set_change_waits(waits: bool, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() || cx.global::<Self>().change_waits == waits {
            return;
        }
        let held = cx.update_global::<Self, _>(|registry, _| {
            registry.change_waits = waits;
            let mut held = Vec::new();
            if !waits {
                for (path, runtime) in &mut registry.workspaces {
                    let chats = std::mem::take(&mut runtime.held_for_change);
                    held.extend(chats.into_iter().map(|chat| (path.clone(), chat)));
                }
            }
            held
        });
        for (path, chat) in held {
            Self::start_prompt_queue(&path, chat, cx);
        }
    }

    /// Chats that wait for the new version go on when it has to wait longer: another chat works.
    pub fn release_held(cx: &mut Cx<'_>) {
        let Some(registry) = cx.try_global::<Self>().filter(|registry| !registry.ends) else {
            return;
        };
        let chats = registry.workspaces.iter().flat_map(|(path, runtime)| {
            let held = runtime.held_for_change.iter();
            held.map(move |chat| (path.clone(), *chat))
        });
        let held: Vec<_> = chats.collect();
        if held.is_empty() || registry.working_chats(cx.time()).is_empty() {
            return;
        }
        for (path, chat) in held {
            cx.update_global::<Self, _>(|registry, _| {
                if let Some(runtime) = registry.workspaces.get_mut(&path) {
                    runtime.held_for_change.retain(|held| *held != chat);
                }
            });
            Self::start_prompt_queue(&path, chat, cx);
        }
    }

    /// The program is about to end: what would be sent from now on waits for the next one.
    pub fn hold_everything(cx: &mut Cx<'_>) {
        if cx.try_global::<Self>().is_none_or(|registry| registry.ends) {
            return;
        }
        // Later no editor is connected any more.
        let empty = Self::empty_chats(cx);
        cx.update_global::<Self, _>(|registry, _| {
            registry.ends = true;
            registry.empty_chats.extend(empty);
        });
    }

    /// Whether a new version waits to take over.
    #[must_use]
    pub const fn change_waits(&self) -> bool {
        self.change_waits
    }

    /// Whether the waiting messages of a chat go out only after the new version took over:
    /// nothing else works, so it does that now. Otherwise a long queue would hold it up.
    pub(super) fn holds_for_change(
        canonical_cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) -> bool {
        let registry = cx.global::<Self>();
        if !registry.change_waits && !registry.ends {
            return false;
        }
        let ends = registry.ends;
        let runtime = registry.workspaces.get(canonical_cwd);
        let chat = runtime.and_then(|runtime| runtime.session(local_id));
        let Some(chat) = chat.filter(|chat| {
            // One the user picked goes out at once.
            !chat.ephemeral
                && !chat.run_state.is_busy()
                && (chat.send_now.is_none() || ends)
                && !chat.queue_paused
                && !chat.prompt_queue.is_empty()
        }) else {
            return false;
        };
        let key = (canonical_cwd.to_path_buf(), chat.chat_id.clone());
        let working = registry.working_chats(cx.time());
        if !ends && working.keys().any(|other| *other != key) {
            return false;
        }
        cx.update_global::<Self, _>(|registry, cx| {
            if let Some(runtime) = registry.workspaces.get_mut(canonical_cwd)
                && !runtime.held_for_change.contains(&local_id)
            {
                runtime.held_for_change.push(local_id);
            }
            registry.persist_live_session_inner(canonical_cwd, local_id, cx);
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::Waiting;

    #[test]
    fn phones_come_back_only_until_the_computer_starts_again() -> serde_json::Result<()> {
        let first = || Some(String::from("first"));
        let mut waiting = Waiting::default();
        waiting.note_phones(["/work/shop".into()].into(), first);
        let mut read: Waiting = serde_json::from_slice(&serde_json::to_vec(&waiting)?)?;
        assert_eq!(read.phones(first).len(), 1);
        for later in [Some(String::from("second")), None] {
            assert!(read.phones(|| later).is_empty());
        }
        waiting.note_phones(["/work/shop".into()].into(), || None);
        assert!(waiting.phones(|| None).is_empty(), "nobody knows");
        assert!(read.forget_phones() && read.phones(first).is_empty());
        assert!(!read.forget_phones());
        Ok(())
    }
}
