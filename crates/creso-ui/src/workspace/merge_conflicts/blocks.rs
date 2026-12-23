//! The conflict blocks of one open file and what happens to each: how they follow edits, what a
//! new scan changes, and which ones wait for the agent. No editor and no GPUI views in here.

use std::ops::Range;
use std::rc::Rc;

use creso_agents::LocalSessionId;
use creso_core::merge_conflict::{ConflictBlock, ConflictScan, TextChange};
use gpui_kit::SharedString;

use crate::inline_edit::view::Note;

/// Agent requests running at the same time in one file.
const MAX_RUNNING: usize = 3;

/// Identifies a block for as long as it stands in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct BlockKey(pub(super) u64);

/// One conflict of the file.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Block {
    pub(super) key: BlockKey,
    pub(super) conflict: ConflictBlock,
    pub(super) phase: Phase,
    pub(super) note: Option<Note>,
}

/// Where the agent is with a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Phase {
    /// Nobody works on it.
    Open,
    /// Waits until fewer requests run.
    Queued,
    /// The agent works on the block as it was in `snapshot`.
    Working {
        session: LocalSessionId,
        snapshot: Rc<str>,
    },
    Proposal(Rc<Proposal>),
}

/// The text an agent proposes for a block.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Proposal {
    /// The block the proposal was made for.
    pub(super) snapshot: Rc<str>,
    /// What takes the block's place.
    pub(super) replacement: String,
    /// The proposed lines as the editor draws them.
    pub(super) added: Rc<[SharedString]>,
}

impl Block {
    pub(super) const fn session(&self) -> Option<LocalSessionId> {
        match self.phase {
            Phase::Working { session, .. } => Some(session),
            Phase::Open | Phase::Queued | Phase::Proposal(_) => None,
        }
    }

    /// The block text a request or proposal belongs to.
    fn snapshot(&self) -> Option<&str> {
        match &self.phase {
            Phase::Working { snapshot, .. } => Some(snapshot),
            Phase::Proposal(proposal) => Some(&proposal.snapshot),
            Phase::Open | Phase::Queued => None,
        }
    }

    /// Back to the buttons with `note`. Returns the request to stop.
    pub(super) fn reopen(&mut self, note: Option<Note>) -> Option<LocalSessionId> {
        let session = self.session();
        self.phase = Phase::Open;
        self.note = note;
        session
    }
}

/// The blocks of a file in text order.
#[derive(Debug, Default)]
pub(super) struct Blocks {
    list: Vec<Block>,
    /// Whether markers are left that belong to no block.
    pub(super) damaged: bool,
    next_key: u64,
}

impl Blocks {
    pub(super) fn iter(&self) -> std::slice::Iter<'_, Block> {
        self.list.iter()
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub(super) const fn len(&self) -> usize {
        self.list.len()
    }

    pub(super) fn get(&self, key: BlockKey) -> Option<&Block> {
        self.list.iter().find(|block| block.key == key)
    }

    pub(super) fn get_mut(&mut self, key: BlockKey) -> Option<&mut Block> {
        self.list.iter_mut().find(|block| block.key == key)
    }

    pub(super) fn remove(&mut self, key: BlockKey) -> Option<Block> {
        let index = self.list.iter().position(|block| block.key == key)?;
        Some(self.list.remove(index))
    }

    /// The block around the cursor at `offset`.
    pub(super) fn at(&self, offset: usize) -> Option<&Block> {
        // A block that ends the file without a line break also owns the position after it.
        self.list
            .iter()
            .find(|block| block.conflict.range.contains(&offset))
            .or_else(|| {
                self.list
                    .last()
                    .filter(|block| block.conflict.range.end == offset)
            })
    }

    /// The first block that starts after `offset`, or the first one of the file.
    pub(super) fn next(&self, offset: usize) -> Option<&Block> {
        self.list
            .iter()
            .find(|block| block.conflict.range.start > offset)
            .or_else(|| self.list.first())
    }

    /// The last block that starts before `offset`, or the last one of the file. From inside a
    /// block that is the one before it.
    pub(super) fn previous(&self, offset: usize) -> Option<&Block> {
        let from = self
            .at(offset)
            .map_or(offset, |block| block.conflict.range.start);
        self.list
            .iter()
            .rev()
            .find(|block| block.conflict.range.start < from)
            .or_else(|| self.list.last())
    }

    /// Follows one edit until the next scan. A block that was replaced as a whole is gone, and
    /// one that was edited loses its request or proposal. Returns the requests to stop.
    pub(super) fn follow(&mut self, change: TextChange) -> Vec<LocalSessionId> {
        let mut stopped = Vec::new();
        self.list.retain_mut(|block| {
            let range = block.conflict.range.clone();
            let touched = change.start < range.end && change.old_end > range.start;
            let kept = block.conflict.follow(change);
            if touched && block.snapshot().is_some() {
                stopped.extend(block.reopen(Some(stale_note())));
            }
            kept
        });
        stopped
    }

    /// Takes the result of a new scan. A block that starts where one was before keeps its state,
    /// unless its text (from `text`) is no longer the one its request or proposal is for.
    /// Returns the requests to stop.
    pub(super) fn adopt(
        &mut self,
        scan: ConflictScan,
        text: impl Fn(Range<usize>) -> Option<String>,
    ) -> Vec<LocalSessionId> {
        self.damaged = scan.damaged;
        let mut stopped = Vec::new();
        let mut old = std::mem::take(&mut self.list).into_iter().peekable();
        for conflict in scan.blocks {
            while let Some(gone) =
                old.next_if(|block| block.conflict.range.start < conflict.range.start)
            {
                stopped.extend(gone.session());
            }
            let known = old.next_if(|block| block.conflict.range.start == conflict.range.start);
            let block = if let Some(mut block) = known {
                block.conflict = conflict;
                let stale = block.snapshot().is_some_and(|snapshot| {
                    text(block.conflict.range.clone()).as_deref() != Some(snapshot)
                });
                if stale {
                    stopped.extend(block.reopen(Some(stale_note())));
                }
                block
            } else {
                self.next_key += 1;
                Block {
                    key: BlockKey(self.next_key),
                    conflict,
                    phase: Phase::Open,
                    note: None,
                }
            };
            self.list.push(block);
        }
        stopped.extend(old.filter_map(|block| block.session()));
        stopped
    }

    /// Lets every block nobody works on wait for the agent. Returns whether there was one.
    pub(super) fn queue_open(&mut self) -> bool {
        let mut queued = false;
        for block in &mut self.list {
            if block.phase == Phase::Open {
                block.phase = Phase::Queued;
                block.note = None;
                queued = true;
            }
        }
        queued
    }

    /// The next waiting block, if another request may run.
    pub(super) fn next_to_start(&self) -> Option<BlockKey> {
        let running = self
            .list
            .iter()
            .filter(|block| block.session().is_some())
            .count();
        (running < MAX_RUNNING)
            .then(|| self.list.iter().find(|block| block.phase == Phase::Queued))
            .flatten()
            .map(|block| block.key)
    }

    /// The block the request `session` is for.
    pub(super) fn working_on(&self, session: LocalSessionId) -> Option<&Block> {
        self.list
            .iter()
            .find(|block| block.session() == Some(session))
    }

    pub(super) fn sessions(&self) -> impl Iterator<Item = LocalSessionId> {
        self.list.iter().filter_map(Block::session)
    }
}

pub(super) fn stale_note() -> Note {
    Note::error("The conflict was edited in the meantime, so the agent's result was discarded.")
}

#[cfg(test)]
mod tests;
