//! Backups of unsaved tabs (see [`creso_core::unsaved`]): the app-wide writer every window sends
//! its backups to, and the waits that let a quit finish saving and backing up first.

mod writer;

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use creso_core::{BufferBackup, FolderMove, SlotId, UnsavedStore};
use creso_kit::{App, Global};
use tracing::warn;

pub(crate) use writer::Adopted;
use writer::{Job, Writer};

/// How long a quit waits at most for the backups to reach the disk.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(5);

/// Releases adopted slots without access to the app (see [`UnsavedBackups::releaser`]).
pub(crate) struct SlotReleaser {
    jobs: async_channel::Sender<Job>,
}

impl SlotReleaser {
    /// Lets other windows adopt `slots` again.
    pub(crate) fn release(self, slots: Vec<SlotId>) {
        for slot in slots {
            let _ = self.jobs.try_send(Job::Release(slot));
        }
    }
}

/// The queue of the backup writer. Without it (headless tests) every call does nothing.
pub(crate) struct UnsavedBackups {
    jobs: async_channel::Sender<Job>,
}

impl Global for UnsavedBackups {}

impl UnsavedBackups {
    /// Starts the writer. Its first step lists the backups on disk and removes old ones.
    pub(crate) fn init(cx: &mut App) {
        let (jobs, queue) = async_channel::unbounded::<Job>();
        cx.background_executor()
            .spawn(async move {
                let mut writer = Writer::open(UnsavedStore::default_location(), SystemTime::now());
                while let Ok(job) = queue.recv().await {
                    writer.handle(job);
                }
            })
            .detach();
        cx.set_global(Self { jobs });
    }

    fn send(job: Job, cx: &App) {
        if let Some(backups) = cx.try_global::<Self>()
            && backups.jobs.try_send(job).is_err()
        {
            warn!("Unsaved backup writer stopped");
        }
    }

    /// Makes `slot` hold `buffers` of `project`, then removes the adopted slots in `remove`.
    pub(crate) fn sync(
        slot: SlotId,
        project: Option<PathBuf>,
        buffers: Vec<BufferBackup>,
        remove: Vec<SlotId>,
        cx: &App,
    ) {
        Self::send(
            Job::Sync {
                slot,
                project,
                buffers,
                remove,
            },
            cx,
        );
    }

    /// Lets other windows adopt `slot` (its window closed or left the project).
    pub(crate) fn release(slot: SlotId, cx: &App) {
        Self::send(Job::Release(slot), cx);
    }

    /// Keeps the backups of a project whose folder was renamed. Send it before the project
    /// opens again, which adopts them.
    ///
    /// The receiver gets whether every backup follows; it closes when there are no backups.
    pub(crate) fn follow_folder_move(moved: FolderMove, cx: &App) -> async_channel::Receiver<bool> {
        let (reply, done) = async_channel::bounded(1);
        Self::send(Job::FollowFolderMove { moved, reply }, cx);
        done
    }

    /// Releases `slots` later, when the window that adopted them may already be gone.
    pub(crate) fn releaser(cx: &App) -> Option<SlotReleaser> {
        cx.try_global::<Self>().map(|backups| SlotReleaser {
            jobs: backups.jobs.clone(),
        })
    }

    /// Takes over the backups of `project` (`None`: buffers without a project) that no open
    /// window owns. `None` without a writer.
    pub(crate) fn adopt(
        project: Option<PathBuf>,
        cx: &App,
    ) -> Option<async_channel::Receiver<Adopted>> {
        cx.try_global::<Self>()?;
        let (reply, answer) = async_channel::bounded(1);
        Self::send(Job::Adopt { project, reply }, cx);
        Some(answer)
    }

    /// Answers whether `project` (`None`: buffers without a project) has backups that no open
    /// window owns, without taking them over. `None` without a writer.
    pub(crate) fn has_unowned(
        project: Option<PathBuf>,
        cx: &App,
    ) -> Option<async_channel::Receiver<bool>> {
        cx.try_global::<Self>()?;
        let (reply, answer) = async_channel::bounded(1);
        Self::send(Job::HasUnowned { project, reply }, cx);
        Some(answer)
    }

    /// Resolves once every backup sent so far is written, or after [`FLUSH_TIMEOUT`].
    pub(crate) fn flushed(cx: &App) -> async_channel::Receiver<()> {
        let (reply, answer) = async_channel::bounded(2);
        if cx.has_global::<Self>() {
            let timeout = reply.clone();
            let timer = cx.background_executor().timer(FLUSH_TIMEOUT);
            cx.background_executor()
                .spawn(async move {
                    timer.await;
                    let _ = timeout.try_send(());
                })
                .detach();
            Self::send(Job::Flush(reply), cx);
        } else {
            let _ = reply.try_send(());
        }
        answer
    }
}
