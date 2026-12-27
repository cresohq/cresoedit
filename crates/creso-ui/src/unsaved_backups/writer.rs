//! The backup writer: applies backup jobs to the [`UnsavedStore`] one after another, so a
//! later job always sees what an earlier one wrote. GPUI-free; runs on the background executor.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::SystemTime;

use creso_core::{BufferBackup, FolderMove, MAX_SLOT_AGE, RestoredBuffer, SlotId, UnsavedStore};
use tracing::warn;

/// Buffers taken over from slots that no open window owns.
#[derive(Debug, Default)]
pub(crate) struct Adopted {
    /// The slots the buffers came from. Remove them once the buffers are backed up again.
    pub(crate) slots: Vec<SlotId>,
    /// The buffers, slot after slot.
    pub(crate) buffers: Vec<RestoredBuffer>,
}

/// One unit of work for the writer.
pub(crate) enum Job {
    /// Makes `slot` hold `buffers` of `project`, then removes the slots in `remove`.
    Sync {
        slot: SlotId,
        project: Option<PathBuf>,
        buffers: Vec<BufferBackup>,
        remove: Vec<SlotId>,
    },
    /// The window that wrote `slot` closed or left its project: the slot can be adopted.
    Release(SlotId),
    /// Takes over every unowned slot of `project` and replies with its buffers.
    Adopt {
        project: Option<PathBuf>,
        reply: async_channel::Sender<Adopted>,
    },
    /// Replies whether `project` has slots that no open window owns, without taking them.
    HasUnowned {
        project: Option<PathBuf>,
        reply: async_channel::Sender<bool>,
    },
    /// A project folder was renamed: its slots name the new path from now on.
    FollowFolderMove {
        moved: FolderMove,
        reply: async_channel::Sender<bool>,
    },
    /// Replies once every earlier job is done.
    Flush(async_channel::Sender<()>),
}

/// The store, the slots on disk, and the slots open windows own.
pub(crate) struct Writer {
    store: UnsavedStore,
    /// Every slot on disk and its project. Kept in memory so adopting reads nothing when no
    /// backups exist.
    slots: HashMap<SlotId, Option<PathBuf>>,
    /// Slots written or adopted by a window that is still open.
    owned: HashSet<SlotId>,
    /// Slots whose last write failed, with the adopted slots to remove once one succeeds. Their
    /// next write rewrites every text, since the files in the slot may be outdated.
    failed: HashMap<SlotId, Vec<SlotId>>,
}

impl Writer {
    /// Lists the slots on disk and removes those older than [`MAX_SLOT_AGE`]. Reads only the
    /// store folder when it holds no backups.
    pub(crate) fn open(store: UnsavedStore, now: SystemTime) -> Self {
        let slots = match store.scan(MAX_SLOT_AGE, now) {
            Ok(slots) => slots
                .into_iter()
                .map(|slot| (slot.id, slot.project))
                .collect(),
            Err(err) => {
                warn!(?err, "Could not list unsaved backups");
                HashMap::new()
            }
        };
        Self {
            store,
            slots,
            owned: HashSet::new(),
            failed: HashMap::new(),
        }
    }

    pub(crate) fn handle(&mut self, job: Job) {
        match job {
            Job::Sync {
                slot,
                project,
                buffers,
                remove,
            } => self.sync(slot, project, buffers, remove),
            Job::Release(slot) => {
                self.owned.remove(&slot);
            }
            Job::Adopt { project, reply } => {
                let adopted = self.adopt(project.as_ref());
                if let Err(err) = reply.try_send(adopted) {
                    // The window closed: the slots wait for the next window of the project.
                    for slot in err.into_inner().slots {
                        self.owned.remove(&slot);
                    }
                }
            }
            Job::HasUnowned { project, reply } => {
                let _ = reply.try_send(self.has_unowned(project.as_ref()));
            }
            Job::FollowFolderMove { moved, reply } => {
                let _ = reply.try_send(self.follow_folder_move(&moved));
            }
            Job::Flush(reply) => {
                let _ = reply.try_send(());
            }
        }
    }

    fn sync(
        &mut self,
        slot: SlotId,
        project: Option<PathBuf>,
        mut buffers: Vec<BufferBackup>,
        mut remove: Vec<SlotId>,
    ) {
        self.owned.insert(slot.clone());
        if let Some(earlier) = self.failed.remove(&slot) {
            for buffer in &mut buffers {
                buffer.text_changed = true;
            }
            remove.extend(earlier);
        }
        if let Err(err) = self.store.write_slot(&slot, project.as_deref(), &buffers) {
            // Adopted slots stay until their buffers are safely written somewhere else.
            warn!(?err, "Could not back up unsaved tabs");
            self.failed.insert(slot, remove);
            return;
        }
        if buffers.is_empty() {
            self.slots.remove(&slot);
        } else {
            self.slots.insert(slot, project);
        }
        for old in remove {
            match self.store.remove_slot(&old) {
                Ok(()) => {
                    self.slots.remove(&old);
                    self.owned.remove(&old);
                }
                Err(err) => warn!(?err, "Could not remove an adopted unsaved backup"),
            }
        }
    }

    fn follow_folder_move(&mut self, moved: &FolderMove) -> bool {
        let mut complete = true;
        for (slot, project) in &mut self.slots {
            if let Err(err) = self.store.follow_folder_move(slot, moved) {
                warn!(
                    ?err,
                    "Could not update an unsaved backup of a renamed project"
                );
                complete = false;
                continue;
            }
            if let Some(project) = project {
                moved.apply(project);
            }
        }
        complete
    }

    fn has_unowned(&self, project: Option<&PathBuf>) -> bool {
        self.slots
            .iter()
            .any(|(id, slot_project)| slot_project.as_ref() == project && !self.owned.contains(id))
    }

    fn adopt(&mut self, project: Option<&PathBuf>) -> Adopted {
        let mut slots: Vec<SlotId> = self
            .slots
            .iter()
            .filter(|(id, slot_project)| {
                slot_project.as_ref() == project && !self.owned.contains(id)
            })
            .map(|(id, _)| id.clone())
            .collect();
        slots.sort();
        let mut adopted = Adopted::default();
        for slot in slots {
            match self.store.read_slot(&slot) {
                Ok(buffers) => {
                    self.owned.insert(slot.clone());
                    adopted.buffers.extend(buffers);
                    adopted.slots.push(slot);
                }
                Err(err) => warn!(?err, slot = slot.as_str(), "Could not read unsaved backup"),
            }
        }
        adopted
    }
}

#[cfg(test)]
mod tests;
