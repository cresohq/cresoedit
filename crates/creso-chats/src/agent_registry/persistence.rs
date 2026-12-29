//! Saving the chats in the background, in the order the logic asks for it.
//!
//! One worker at a time writes, for all projects. A chat that is saved again before its turn came
//! is written once, with its latest state.

mod loading;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use creso_agents::chat_files::{ChatFiles, ChatFilesError, SavedChat};
use creso_agents::{ArchivedChat, StoredChat};
use creso_chats_client::store::{StoreError, StoreProblem};
use creso_core::FolderMove;
use tracing::warn;

use crate::context::{ReadCx, Task};

use super::AgentRegistry;
pub(super) use loading::workspace_dir_exists;

/// Minimum gap between crash-recovery checkpoints of a chat while its agent writes.
///
/// Turn boundaries (`Connected`, `TitleChanged`, `WaitForApproval`, `TurnCompleted`, `Exited`) and
/// application quit still save immediately.
const STREAM_PERSIST_MIN_INTERVAL: Duration = Duration::from_secs(15);

/// When a chat that could not be saved is tried again, unless it changes before.
const RETRY_AFTER: Duration = Duration::from_secs(30);

/// How long the folder of the chats may still belong to a manager that was killed: the system can
/// let go of its connections before its files. Without waiting, the chats would stay away.
const FOLDER_LIMIT: Duration = Duration::from_secs(10);
const FOLDER_PAUSE: Duration = Duration::from_millis(10);

/// Where the chats are.
#[derive(Debug, Clone)]
pub struct ChatFolders {
    /// The folder they are saved in.
    pub chats: PathBuf,
    /// The folder of earlier versions, which is only read.
    pub earlier: PathBuf,
}

impl ChatFolders {
    /// The chats of the user.
    #[must_use]
    pub fn of_user() -> Self {
        Self {
            chats: ChatFiles::default_dir(),
            earlier: creso_agents::WorkspaceChatStore::default_store_dir(),
        }
    }

    /// Both folders inside `folder`, for tests.
    #[must_use]
    pub fn inside(folder: &Path) -> Self {
        Self {
            chats: folder.join("chats"),
            earlier: folder.join("agent-chats"),
        }
    }
}

/// The chats of a project as they were saved.
#[derive(Debug, Default)]
pub(super) struct LoadedChats {
    /// The active chats, last changed first.
    pub chats: Vec<SavedChat>,
    /// When each of them changed is in the chat itself. Last changed first.
    pub archive: Vec<ArchivedChat>,
    /// The last number used in a title.
    pub last_number: u64,
    pub problems: Vec<StoreProblem>,
    /// The chats among them that are newer than on the disk, and why they are not saved.
    pub unsaved: Vec<(String, StoreError)>,
    /// Why nothing could be loaded.
    pub error: Option<StoreError>,
    /// Whether the project folder is there.
    pub folder_exists: bool,
}

type Answer<T> = async_channel::Sender<T>;

/// A chat to save.
struct Save {
    project: PathBuf,
    chat: Box<StoredChat>,
    /// Messages the agent has, or the user has decided about.
    settled: Vec<u64>,
    /// Asks whether the chat is saved before this message is sent.
    before_sending: Option<(u64, Answer<Result<(), StoreError>>)>,
}

impl Save {
    fn is_for(&self, project: &Path, chat_id: &str) -> bool {
        self.project == project && self.chat.id == chat_id
    }

    fn write(&self, files: &mut ChatFiles) -> Result<(), ChatFilesError> {
        if let Some((message, _)) = &self.before_sending {
            files.save_before_sending(&self.project, &self.chat, *message)?;
        } else if self.settled.is_empty() {
            files.save(&self.project, &self.chat)?;
        }
        self.settled
            .iter()
            .try_for_each(|message| files.save_sent(&self.project, &self.chat, *message))
    }
}

enum Job {
    Save(Save),
    Delete {
        project: PathBuf,
        chat_id: String,
    },
    ResumeQueue {
        project: PathBuf,
        chat_id: String,
    },
    Number {
        project: PathBuf,
        number: u64,
    },
    /// The folders of `projects` are about to be renamed, and maybe `folders`.
    BeginMove {
        projects: Vec<FolderMove>,
        folders: Vec<FolderMove>,
        answer: Answer<Result<(), StoreError>>,
    },
    /// They were renamed, or stay as they are.
    FinishMove(Answer<Result<(), StoreError>>),
    Load(PathBuf, Answer<LoadedChats>),
    /// Everything before it is done.
    Settle(PathBuf, Answer<Result<(), StoreError>>),
}

impl Job {
    /// Whether this deletes a chat of `project` or lets its queue go on.
    fn is_in(&self, wanted: &Path) -> bool {
        matches!(
            self,
            Self::Delete { project, .. } | Self::ResumeQueue { project, .. } if project == wanted
        )
    }

    /// Like [`Self::is_in`], for one chat.
    fn is_for(&self, wanted: &Path, id: &str) -> bool {
        self.is_in(wanted)
            && matches!(
                self,
                Self::Delete { chat_id, .. } | Self::ResumeQueue { chat_id, .. } if chat_id == id
            )
    }
}

/// How writing one chat ended.
#[derive(Debug)]
pub(super) struct Written {
    pub project: PathBuf,
    pub chat_id: String,
    pub result: Result<(), StoreError>,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    /// A worker takes the jobs.
    working: bool,
    /// What the logic was not told yet.
    written: Vec<Written>,
    /// Chats that could not be saved. Nothing else may have them any more.
    unsaved: Vec<(Save, StoreError)>,
    /// What else could not be done with a chat, such as deleting it.
    undone: Vec<Job>,
    retry_planned: bool,
}

struct Shared {
    folders: ChatFolders,
    /// Held while writing. `None` until the folder could be opened.
    files: Mutex<Option<ChatFiles>>,
    /// How long to wait for a folder in use, and until when, once it was. After that every try
    /// fails at once.
    patience: Duration,
    waits_until: OnceLock<Instant>,
    queue: Mutex<Queue>,
}

/// Saves and loads the chats of all projects.
pub(super) struct ChatWriter {
    shared: Arc<Shared>,
    last_saved: HashMap<(PathBuf, String), Instant>,
}

impl ChatWriter {
    pub(super) fn new(folders: ChatFolders) -> Self {
        Self {
            shared: Arc::new(Shared {
                folders,
                files: Mutex::new(None),
                patience: FOLDER_LIMIT,
                waits_until: OnceLock::new(),
                queue: Mutex::default(),
            }),
            last_saved: HashMap::new(),
        }
    }

    /// Whether a chat whose agent writes is due to be saved again. Ask before making the copy to
    /// save, so nothing is done for every piece of text.
    pub(super) fn is_checkpoint_due(&self, project: &Path, chat_id: &str, now: Instant) -> bool {
        let last = self
            .last_saved
            .get(&(project.to_path_buf(), chat_id.to_owned()));
        last.is_none_or(|last| now.duration_since(*last) >= STREAM_PERSIST_MIN_INTERVAL)
    }

    /// Saves `chat`. The agent has the messages `settled`, or the user decided about them.
    pub(super) fn save(
        &mut self,
        project: &Path,
        chat: StoredChat,
        settled: Vec<u64>,
        cx: &ReadCx<'_>,
    ) {
        self.note_saved(project, &chat.id, cx.now());
        self.add(
            Job::Save(Save {
                project: project.to_path_buf(),
                chat: Box::new(chat),
                settled,
                before_sending: None,
            }),
            cx,
        );
    }

    /// Saves `chat` with the note that `message` is being sent. Send it when the answer is `Ok`.
    pub(super) fn save_before_sending(
        &mut self,
        project: &Path,
        chat: StoredChat,
        settled: Vec<u64>,
        message: u64,
        cx: &ReadCx<'_>,
    ) -> async_channel::Receiver<Result<(), StoreError>> {
        self.note_saved(project, &chat.id, cx.now());
        let (answer, saved) = async_channel::bounded(1);
        self.add(
            Job::Save(Save {
                project: project.to_path_buf(),
                chat: Box::new(chat),
                settled,
                before_sending: Some((message, answer)),
            }),
            cx,
        );
        saved
    }

    pub(super) fn delete(&mut self, project: &Path, chat_id: &str, cx: &ReadCx<'_>) {
        self.last_saved
            .remove(&(project.to_path_buf(), chat_id.to_owned()));
        self.add(
            Job::Delete {
                project: project.to_path_buf(),
                chat_id: chat_id.to_owned(),
            },
            cx,
        );
    }

    /// Notes that the user lets the waiting messages of a chat be sent.
    pub(super) fn resume_queue(&self, project: &Path, chat_id: &str, cx: &ReadCx<'_>) {
        self.add(
            Job::ResumeQueue {
                project: project.to_path_buf(),
                chat_id: chat_id.to_owned(),
            },
            cx,
        );
    }

    /// Notes that `number` is used in a title.
    pub(super) fn note_number(&self, project: &Path, number: u64, cx: &ReadCx<'_>) {
        self.add(
            Job::Number {
                project: project.to_path_buf(),
                number,
            },
            cx,
        );
    }

    /// Loads the chats of a project after everything before is saved.
    pub(super) fn load(
        &self,
        project: PathBuf,
        cx: &ReadCx<'_>,
    ) -> async_channel::Receiver<LoadedChats> {
        let (answer, loaded) = async_channel::bounded(1);
        self.add(Job::Load(project, answer), cx);
        loaded
    }

    /// Resolves once the chats of `project` are saved, or with why one could not be.
    pub(super) fn settle(&self, project: PathBuf, cx: &ReadCx<'_>) -> Task<Result<(), StoreError>> {
        self.ask(cx, |answer| Job::Settle(project, answer))
    }

    /// Notes that the folders of `projects` are about to be renamed, and maybe `folders`, in which
    /// chats may run. Nothing may be renamed after an error.
    pub(super) fn begin_move(
        &self,
        projects: Vec<FolderMove>,
        folders: Vec<FolderMove>,
        cx: &ReadCx<'_>,
    ) -> Task<Result<(), StoreError>> {
        self.ask(cx, |answer| Job::BeginMove {
            projects,
            folders,
            answer,
        })
    }

    /// Moves the chats of the folders that have their new names now.
    pub(super) fn finish_move(&self, cx: &ReadCx<'_>) -> Task<Result<(), StoreError>> {
        self.ask(cx, Job::FinishMove)
    }

    fn ask(
        &self,
        cx: &ReadCx<'_>,
        job: impl FnOnce(Answer<Result<(), StoreError>>) -> Job,
    ) -> Task<Result<(), StoreError>> {
        let (answer, done) = async_channel::bounded(1);
        self.add(job(answer), cx);
        cx.background_executor().spawn(async move {
            let lost = || StoreError::Other(String::from("saving the chats ended early"));
            done.recv().await.unwrap_or_else(|_| Err(lost()))
        })
    }

    /// Tries the chats that could not be saved again.
    pub(super) fn retry(&self, cx: &ReadCx<'_>) {
        if self.shared.requeue_unsaved() {
            self.work(cx);
        }
    }

    /// Saves everything on this thread, for the end of the program.
    pub(super) fn flush(&self) {
        self.shared.requeue_unsaved();
        self.shared.drain();
        let queue = self.shared.queue();
        for (save, error) in &queue.unsaved {
            warn!(chat_id = %save.chat.id, %error, "A chat could not be saved before the end");
        }
        if !queue.undone.is_empty() {
            warn!(
                chats = queue.undone.len(),
                "Chats could not be deleted before the end"
            );
        }
    }

    /// How writing ended since the last call.
    pub(super) fn take_written(&self) -> Vec<Written> {
        std::mem::take(&mut self.shared.queue().written)
    }

    /// The folder the chats are saved in.
    pub(super) fn dir(&self) -> &Path {
        &self.shared.folders.chats
    }

    fn note_saved(&mut self, project: &Path, chat_id: &str, now: Instant) {
        self.last_saved
            .insert((project.to_path_buf(), chat_id.to_owned()), now);
    }

    fn add(&self, job: Job, cx: &ReadCx<'_>) {
        self.shared.queue().add(job);
        self.work(cx);
    }

    fn work(&self, cx: &ReadCx<'_>) {
        if std::mem::replace(&mut self.shared.queue().working, true) {
            return;
        }
        let shared = Arc::clone(&self.shared);
        cx.spawn(async move |cx| {
            cx.background_executor()
                .spawn(async move { shared.drain() })
                .await;
            cx.update(AgentRegistry::chats_written);
        })
        .detach();
    }

    /// Tries unsaved chats again after a while, once.
    pub(super) fn plan_retry(&self, cx: &ReadCx<'_>) {
        {
            let mut queue = self.shared.queue();
            let is_done = queue.unsaved.is_empty() && queue.undone.is_empty();
            if is_done || queue.retry_planned {
                return;
            }
            queue.retry_planned = true;
        }
        let shared = Arc::downgrade(&self.shared);
        cx.spawn(async move |cx| {
            cx.background_executor().timer(RETRY_AFTER).await;
            let Some(shared) = shared.upgrade() else {
                return;
            };
            shared.queue().retry_planned = false;
            cx.update(|cx| {
                if let Some(registry) = cx.try_global::<AgentRegistry>() {
                    registry.persistence.retry(cx);
                }
            });
        })
        .detach();
    }
}

impl Queue {
    fn add(&mut self, job: Job) {
        let Job::Save(mut save) = job else {
            if let Job::Delete { project, chat_id } = &job {
                self.unsaved
                    .retain(|(unsaved, _)| !unsaved.is_for(project, chat_id));
                self.undone.retain(|job| !job.is_for(project, chat_id));
            }
            self.jobs.push_back(job);
            return;
        };
        // What an earlier version of the chat had to note still counts.
        let mut settled = Vec::new();
        self.unsaved.retain_mut(|(unsaved, _)| {
            let replaced = unsaved.is_for(&save.project, &save.chat.id);
            if replaced {
                settled.append(&mut unsaved.settled);
            }
            !replaced
        });
        settled.append(&mut save.settled);
        save.settled = settled;
        // Only the last job about the chat may be replaced, or a deletion would come undone.
        let last = self.jobs.iter_mut().rev().find_map(|job| match job {
            Job::Save(other) => other
                .is_for(&save.project, &save.chat.id)
                .then_some(Some(other)),
            Job::Delete { project, chat_id } | Job::ResumeQueue { project, chat_id } => {
                (*project == save.project && *chat_id == save.chat.id).then_some(None)
            }
            Job::Load(project, _) | Job::Settle(project, _) => {
                (*project == save.project).then_some(None)
            }
            // The files of the chats change their places.
            Job::BeginMove { .. } | Job::FinishMove(_) => Some(None),
            Job::Number { .. } => None,
        });
        if let Some(Some(waiting)) = last
            && waiting.before_sending.is_none()
        {
            waiting.settled.append(&mut save.settled);
            save.settled = std::mem::take(&mut waiting.settled);
            *waiting = save;
        } else {
            self.jobs.push_back(Job::Save(save));
        }
    }

    /// The next job, or `None` when the worker is done.
    fn next(&mut self) -> Option<Job> {
        let job = self.jobs.pop_front();
        self.working = job.is_some();
        job
    }
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts the chats that could not be saved back in the queue. Returns whether there are any.
    fn requeue_unsaved(&self) -> bool {
        let mut queue = self.queue();
        let unsaved = std::mem::take(&mut queue.unsaved);
        let undone = std::mem::take(&mut queue.undone);
        let any = !unsaved.is_empty() || !undone.is_empty();
        // A newer version of a chat replaced its unsaved one, so the order does not matter.
        for (save, _) in unsaved {
            queue.jobs.push_front(Job::Save(save));
        }
        for job in undone {
            queue.jobs.push_front(job);
        }
        any
    }

    /// Tries what could not be saved of `project` again, before it is loaded.
    fn try_again(&self, project: &Path, files: &mut Option<ChatFiles>) {
        let jobs: Vec<_> = {
            let mut queue = self.queue();
            let of_project = |(save, _): &mut (Save, StoreError)| save.project == project;
            let unsaved: Vec<_> = queue.unsaved.extract_if(.., of_project).collect();
            let undone = queue.undone.extract_if(.., |job| job.is_in(project));
            let undone: Vec<_> = undone.collect();
            let saves = unsaved.into_iter().map(|(save, _)| Job::Save(save));
            undone.into_iter().chain(saves).collect()
        };
        for job in jobs {
            self.run(job, files);
        }
    }

    fn drain(&self) {
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            // Not in the loop's head: the queue would stay locked while the job runs.
            let next = self.queue().next();
            let Some(job) = next else {
                return;
            };
            self.run(job, &mut files);
        }
    }

    fn open<'a>(
        &self,
        files: &'a mut Option<ChatFiles>,
    ) -> Result<&'a mut ChatFiles, ChatFilesError> {
        match files {
            Some(files) => Ok(files),
            None => Ok(files.insert(self.open_folder()?)),
        }
    }

    #[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
    fn open_folder(&self) -> Result<ChatFiles, ChatFilesError> {
        loop {
            let opened = ChatFiles::open(&self.folders.chats);
            if !matches!(opened, Err(ChatFilesError::InUse(_))) {
                return opened;
            }
            let end = self
                .waits_until
                .get_or_init(|| Instant::now() + self.patience);
            if Instant::now() >= *end {
                return opened;
            }
            std::thread::sleep(FOLDER_PAUSE);
        }
    }

    fn run(&self, job: Job, files: &mut Option<ChatFiles>) {
        match job {
            Job::Save(save) => {
                let result = self.open(files).and_then(|files| save.write(files));
                self.saved(save, result);
            }
            Job::Delete { project, chat_id } => {
                let deleted = self
                    .open(files)
                    .and_then(|files| files.delete(&project, &chat_id));
                self.keep_undone(&deleted, || Job::Delete {
                    project: project.clone(),
                    chat_id: chat_id.clone(),
                });
                self.report(project, chat_id, deleted.map(|_| ()));
            }
            Job::ResumeQueue { project, chat_id } => {
                let resumed = self
                    .open(files)
                    .and_then(|files| files.resume_queue(&project, &chat_id));
                self.keep_undone(&resumed, || Job::ResumeQueue {
                    project: project.clone(),
                    chat_id: chat_id.clone(),
                });
                self.report(project, chat_id, resumed);
            }
            Job::Number { project, number } => {
                let noted = self
                    .open(files)
                    .and_then(|files| files.note_chat_number(&project, number));
                // The next start finds the number in the title of the chat.
                if let Err(error) = noted {
                    warn!(%error, "Could not note the number of a chat");
                }
            }
            Job::BeginMove {
                projects,
                folders,
                answer,
            } => {
                let earlier = &self.folders.earlier;
                let begun = self
                    .open(files)
                    .and_then(|files| files.begin_move(earlier, &projects, &folders));
                reply_moved(begun, &answer);
            }
            Job::FinishMove(answer) => {
                let finished = self.open(files).and_then(ChatFiles::finish_move);
                if finished.is_err() {
                    // Whoever opens the folder next goes on.
                    *files = None;
                }
                reply_moved(finished, &answer);
            }
            Job::Load(project, answer) => {
                self.try_again(&project, files);
                let loaded = self.load(&project, files);
                if answer.try_send(loaded).is_err() {
                    tracing::debug!("Nobody waits for the loaded chats any more");
                }
            }
            Job::Settle(project, answer) => {
                let queue = self.queue();
                let mut unsaved = queue.unsaved.iter();
                let failed = unsaved.find(|(save, _)| save.project == project);
                let result = failed.map_or(Ok(()), |(_, error)| Err(error.clone()));
                if answer.try_send(result).is_err() {
                    tracing::debug!("Nobody waits for the chats to be saved any more");
                }
            }
        }
    }

    fn saved(&self, mut save: Save, result: Result<(), ChatFilesError>) {
        let error = result.as_ref().err().map(StoreError::from);
        if let Some((_, answer)) = save.before_sending.take() {
            if let Some(error) = &error
                && !save.settled.is_empty()
            {
                // What the logic saves next takes these notes along.
                self.queue().unsaved.push((save, error.clone()));
            }
            // The logic takes the message back when it is not saved, and saves the chat again.
            if answer.try_send(error.map_or(Ok(()), Err)).is_err() {
                tracing::debug!("The message was given up while it was saved");
            }
            return;
        }
        let (project, chat_id) = (save.project.clone(), save.chat.id.clone());
        if let Some(error) = error
            && !matches!(result, Err(ChatFilesError::Missing(_)))
        {
            self.queue().unsaved.push((save, error));
        }
        self.report(project, chat_id, result);
    }

    /// Keeps a job that failed, to try it again.
    fn keep_undone<T>(&self, result: &Result<T, ChatFilesError>, job: impl FnOnce() -> Job) {
        if let Err(error) = result
            && !matches!(error, ChatFilesError::Missing(_))
        {
            self.queue().undone.push(job());
        }
    }

    fn report(&self, project: PathBuf, chat_id: String, result: Result<(), ChatFilesError>) {
        let result = match result {
            // A missing chat was deleted while its last changes were on their way.
            Ok(()) | Err(ChatFilesError::Missing(_)) => Ok(()),
            Err(error) => {
                warn!(%chat_id, %error, "Could not save a chat");
                Err(StoreError::from(&error))
            }
        };
        self.queue().written.push(Written {
            project,
            chat_id,
            result,
        });
    }
}

fn reply_moved(result: Result<(), ChatFilesError>, answer: &Answer<Result<(), StoreError>>) {
    let result = result
        .inspect_err(|error| warn!(%error, "The chats of a renamed folder did not move"))
        .map_err(|error| StoreError::from(&error));
    if answer.try_send(result).is_err() {
        tracing::debug!("Nobody waits for the chats to move any more");
    }
}

#[cfg(test)]
mod tests;
