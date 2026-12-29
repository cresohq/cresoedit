//! The local history of files while no editor shows a project.
//!
//! One program at a time records a project (`creso-history` keeps a lock): the editor that shows
//! it, or this one while an agent works there and no editor does. When it changes hands, the
//! running turns are told again, so that the next one can see what nobody recorded in between.

mod recorder;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use creso_chats_client::protocol::{EditorAnswer, ForEditor, FromLogic, Question};
use creso_chats_client::turns::TurnActivity;
use creso_history::{ChatFileChange, HistoryLimits, HistoryStore, TurnRef};
use tracing::warn;

use self::recorder::{Ending, Recorder};
use crate::agent_registry::AgentRegistry;
use crate::clients::{ClientId, Clients};
use crate::context::{Cx, Holds, Reads, Task};
use crate::editors::ReadEditors;

/// What this program records, and what the running turns did.
#[derive(Debug)]
pub struct History {
    /// Where the histories of all projects are.
    folder: PathBuf,
    recorders: HashMap<PathBuf, Recorder>,
    /// They only write what they saw last.
    ending: Vec<Ending>,
    running: BTreeMap<(PathBuf, TurnRef), Claims>,
}

impl Default for History {
    fn default() -> Self {
        Self::in_folder(creso_history::data_root())
    }
}

impl History {
    #[must_use]
    pub(crate) fn in_folder(folder: PathBuf) -> Self {
        Self {
            folder,
            recorders: HashMap::new(),
            ending: Vec::new(),
            running: BTreeMap::new(),
        }
    }

    /// Leaves `project` to others once everything was written.
    fn stop(&mut self, project: &Path) {
        self.ending.retain(|ending| !ending.is_over());
        let recorder = self.recorders.remove(project);
        self.ending.extend(recorder.map(Recorder::stop));
    }

    /// What the running turns of `project` announced so far.
    fn claims(&self, project: &Path) -> Vec<TurnActivity> {
        let turns = self.running.iter();
        let turns = turns.filter(|((at, _), _)| at == project);
        turns
            .flat_map(|((_, turn), claims)| claims.told_again(turn))
            .collect()
    }
}

/// The files a running turn announced, and when first and last.
#[derive(Debug)]
struct Claims {
    label: String,
    started: SystemTime,
    files: BTreeMap<PathBuf, (SystemTime, SystemTime)>,
}

impl Claims {
    fn told_again(&self, turn: &TurnRef) -> Vec<TurnActivity> {
        let files = self.files.iter();
        let claims = files.flat_map(|(file, (first, last))| [(file, first), (file, last)]);
        let claims = claims.map(|(file, at)| TurnActivity {
            turn: turn.clone(),
            label: self.label.clone(),
            started: self.started,
            at: *at,
            claim: Some(vec![file.clone()]),
            ended: false,
        });
        claims.collect()
    }
}

/// Whether file changes are recorded at all.
pub(crate) fn is_on(cx: &(impl ReadEditors + ?Sized)) -> bool {
    cx.settings()
        .is_some_and(|settings| settings.history.enabled)
}

fn state<'a>(cx: &'a mut Cx<'_>) -> &'a mut History {
    if !Reads::<History>::has_state(cx) {
        Holds::<History>::put_state(cx, History::default());
    }
    // Nothing a client sees.
    Holds::<History>::state_mut(cx)
}

/// The editor that records `project`.
fn editor(project: &Path, cx: &Cx<'_>) -> Option<ClientId> {
    Reads::<Clients>::try_state(cx)?.showing(project)
}

/// Starts and stops to record after a change: an agent began or ended to work, or a window was
/// opened or closed.
pub(crate) fn look(cx: &mut Cx<'_>) {
    let mut works: Vec<PathBuf> = Vec::new();
    if is_on(cx)
        && let Some(registry) = cx.try_global::<AgentRegistry>()
    {
        let chats = registry.working_chats(cx.time()).into_keys();
        works.extend(chats.map(|(project, _)| project));
        works.dedup();
        works.retain(|project| !creso_ssh::is_remote(project) && editor(project, cx).is_none());
    }
    if works.is_empty() && !Reads::<History>::has_state(cx) {
        return;
    }
    let left = state(cx).recorders.keys();
    let left: Vec<PathBuf> = left.filter(|at| !works.contains(at)).cloned().collect();
    for project in left {
        state(cx).stop(&project);
    }
    for project in works {
        record(&project, cx);
    }
}

/// Records `project` from now on, with what its turns did already.
fn record<'a>(project: &Path, cx: &'a mut Cx<'_>) -> Option<&'a Recorder> {
    let settings = cx.settings().map(|settings| settings.history);
    let limits = settings.as_ref().map_or_default(HistoryLimits::from);
    let state = state(cx);
    if !state.recorders.contains_key(project) {
        let store = HistoryStore::new(project, &state.folder, limits);
        let recorder = Recorder::start(store, state.claims(project))
            .inspect_err(|err| warn!(%err, "Could not record what agents change"))
            .ok()?;
        state.recorders.insert(project.to_path_buf(), recorder);
    }
    state.recorders.get(project)
}

/// An editor shows `project` from now on, and records it.
pub(crate) fn hand_to_editor(id: ClientId, project: &Path, cx: &mut Cx<'_>) {
    if !Reads::<History>::has_state(cx) {
        return;
    }
    let state = state(cx);
    state.stop(project);
    for activity in state.claims(project) {
        let project = project.to_path_buf();
        let activity = ForEditor::TurnActivity { project, activity };
        cx.deliver(id, FromLogic::Editor(activity));
    }
}

/// Everything that was seen is written before this returns.
pub(crate) fn finish(cx: &mut Cx<'_>) {
    if Reads::<History>::has_state(cx) {
        let state = state(cx);
        let recorders = std::mem::take(&mut state.recorders).into_values();
        let ending = std::mem::take(&mut state.ending).into_iter();
        for ending in ending.chain(recorders.map(Recorder::stop)) {
            ending.wait();
        }
    }
}

impl dyn crate::context::Host + '_ {
    /// A turn announced files it changes, or ended.
    pub(crate) fn record_turn_activity(&mut self, activity: TurnActivity, project: &Path) {
        if !is_on(self) || creso_ssh::is_remote(project) {
            return;
        }
        let key = (project.to_path_buf(), activity.turn.clone());
        let running = &mut state(self).running;
        if activity.ended {
            running.remove(&key);
        } else {
            let claims = running.entry(key).or_insert_with(|| Claims {
                label: activity.label.clone(),
                started: activity.started,
                files: BTreeMap::new(),
            });
            for file in activity.claim.iter().flatten() {
                let span = claims.files.entry(file.clone());
                span.or_insert((activity.at, activity.at)).1 = activity.at;
            }
        }
        if let Some(id) = editor(project, self) {
            let project = project.to_path_buf();
            let activity = ForEditor::TurnActivity { project, activity };
            self.deliver(id, FromLogic::Editor(activity));
        } else if let Some(recorder) = record(project, self) {
            recorder.note(activity);
        }
    }

    /// Files the turns of a chat changed, read from the local history.
    pub(crate) fn chat_file_changes(
        &mut self,
        project: &Path,
        chat_id: &str,
    ) -> Task<Vec<ChatFileChange>> {
        if !is_on(self) || creso_ssh::is_remote(project) {
            return Task::ready(Vec::new());
        }
        if editor(project, self).is_some() {
            let answer = self.ask_editor(Question::ChangedFiles {
                project: project.to_path_buf(),
                chat_id: chat_id.to_owned(),
            });
            return self.spawn(async move |_| match answer.recv().await {
                Ok(EditorAnswer::ChangedFiles(files)) => files,
                _ => Vec::new(),
            });
        }
        let settings = self.settings().map(|settings| &settings.history);
        let limits = settings.map_or_default(HistoryLimits::from);
        let state = state(self);
        if let Some(recorder) = state.recorders.get(project) {
            let changes = recorder.changes_of(chat_id);
            return self.spawn(async move |_| changes.recv().await.unwrap_or_default());
        }
        // Nobody records there. Loading a history also removes what is over the limits.
        let store = HistoryStore::new(project, &state.folder, limits);
        let chat_id = chat_id.to_owned();
        let read = async move {
            let changes = store.chat_changes(&chat_id);
            changes.unwrap_or_else(|err| {
                warn!(%err, "Local history could not list the files a chat changed");
                Vec::new()
            })
        };
        let read = self.background_executor().spawn(read);
        self.spawn(async move |_| read.await)
    }
}

#[cfg(test)]
mod tests;
