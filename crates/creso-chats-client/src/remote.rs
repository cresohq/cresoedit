//! What the Remote Companion shows, on its way from the chat logic to the program that serves the
//! phones. Transcripts and archives are long, so what the other side has is not sent again.

use std::collections::BTreeMap;
use std::sync::Arc;

use creso_remote::WorkspaceSnapshot;
use serde::{Deserialize, Serialize};

/// The projects on the phone, by workspace id.
pub type Snapshots = BTreeMap<String, WorkspaceSnapshot>;

/// All projects, without what the other side has already.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RemoteChanges(BTreeMap<String, ProjectChanges>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ProjectChanges {
    /// Without the messages and archive the other side has.
    snapshot: WorkspaceSnapshot,
    /// How many of its messages each chat keeps, in the order of the chats.
    kept_messages: Vec<usize>,
    keeps_archive: bool,
}

/// What the other side has. Both sides keep one and change it in step.
#[derive(Debug, Default)]
pub struct RemoteShadow(Snapshots);

impl RemoteShadow {
    /// What the other side needs to have `next` as well.
    pub fn changes(&mut self, next: Snapshots) -> RemoteChanges {
        let changes = next.iter().map(|(id, snapshot)| {
            let before = self.0.get(id);
            let mut snapshot = snapshot.clone();
            let kept_messages = (snapshot.active_chats.iter_mut())
                .map(|chat| {
                    let old = before.map_or(&[][..], |old| messages(old, &chat.summary.chat_id));
                    let kept = old.iter().zip(&chat.messages);
                    let kept = kept.take_while(|(old, new)| Arc::ptr_eq(old, new)).count();
                    chat.messages.drain(..kept);
                    kept
                })
                .collect();
            let archive = &snapshot.archived_chats;
            let keeps_archive = before.is_some_and(|old| Arc::ptr_eq(&old.archived_chats, archive));
            if keeps_archive {
                snapshot.archived_chats = Arc::default();
            }
            let changes = ProjectChanges {
                snapshot,
                kept_messages,
                keeps_archive,
            };
            (id.clone(), changes)
        });
        let changes = RemoteChanges(changes.collect());
        self.0 = next;
        changes
    }

    /// Takes over what the other side found with [`Self::changes`].
    pub fn apply(&mut self, changes: RemoteChanges) -> Snapshots {
        let next = changes.0.into_iter().map(|(id, change)| {
            let mut snapshot = change.snapshot;
            let before = self.0.get(&id);
            for (chat, kept) in snapshot.active_chats.iter_mut().zip(change.kept_messages) {
                let old = before.map_or(&[][..], |old| messages(old, &chat.summary.chat_id));
                let kept = old.iter().take(kept).cloned();
                chat.messages.splice(..0, kept);
            }
            if let Some(old) = before.filter(|_| change.keeps_archive) {
                snapshot.archived_chats = Arc::clone(&old.archived_chats);
            }
            (id, snapshot)
        });
        self.0 = next.collect();
        self.0.clone()
    }
}

/// The messages of the chat `chat_id`.
fn messages<'a>(
    snapshot: &'a WorkspaceSnapshot,
    chat_id: &str,
) -> &'a [Arc<creso_agents::ChatMessage>] {
    let mut chats = snapshot.active_chats.iter();
    let chat = chats.find(|chat| chat.summary.chat_id == chat_id);
    chat.map_or(&[], |chat| &chat.messages)
}
