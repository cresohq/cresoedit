//! What a client waits for that takes longer.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use async_channel::Sender;
use creso_agents::{LocalSessionId, ProviderId};
use creso_chats_client::ephemeral::EphemeralResult;
use creso_chats_client::protocol::{Answer, SignInCode, TurnEnd};

use super::commands::find;
use super::{Asker, ChatPath, ClientId, Clients, client};
use crate::agent_registry::AgentRegistry;
use crate::context::{Cx, Reads};
use crate::words::ChatError;

/// The requests of a client that are not answered yet but end when it goes, by number.
#[derive(Debug, Default)]
pub(super) struct Late {
    /// Hidden sessions that answer a one-time request, with the window that asked.
    once: BTreeMap<u64, LocalSessionId>,
    /// Chats whose turns the client watches.
    turns: BTreeMap<u64, ChatPath>,
    /// Images it reads for a chat, by the number of the paste.
    pub(super) pastes: BTreeSet<(ChatPath, u64)>,
    /// Chats it rewinds.
    pub(super) rewinds: BTreeSet<ChatPath>,
    /// Where the code of a running sign-in goes.
    sign_ins: HashMap<ProviderId, Sender<String>>,
}

impl Late {
    pub(super) fn forget(&mut self, number: u64) {
        self.once.remove(&number);
        self.turns.remove(&number);
    }

    pub(super) fn drop_all(self, cx: &mut Cx<'_>) {
        for local_id in self.once.into_values() {
            AgentRegistry::discard_ephemeral_session(local_id, cx);
        }
        for (project, chat_id) in self.turns.into_values() {
            AgentRegistry::unwatch_turn_end(&project, &chat_id, cx);
        }
        // Both keep others from sending in the chat.
        for ((project, chat_id), paste) in self.pastes {
            if let Ok(id) = find(&project, &chat_id, cx) {
                AgentRegistry::finish_paste(&project, id, paste, None, cx);
            }
        }
        for (project, chat_id) in self.rewinds {
            if let Ok(id) = find(&project, &chat_id, cx) {
                AgentRegistry::finish_rewind(&project, id, None, cx);
            }
        }
    }
}

/// The hidden session `local_id` answers `asker`.
pub(super) fn answers_once(asker: Asker, local_id: LocalSessionId, cx: &mut Cx<'_>) {
    if let Some(client) = client(asker.client, cx) {
        client.late.once.insert(asker.number, local_id);
    }
}

/// Gives up the one-time request `number`.
pub(super) fn drop_once(id: ClientId, number: u64, cx: &mut Cx<'_>) {
    let session = client(id, cx).and_then(|client| client.late.once.remove(&number));
    if let Some(local_id) = session {
        AgentRegistry::discard_ephemeral_session(local_id, cx);
        let asker = Asker { client: id, number };
        asker.answer(Err(ChatError::ChatClosed), cx);
    }
}

/// Answers the one-time requests of a client whose hidden sessions ended with their window.
pub(super) fn end_closed_once(id: ClientId, cx: &mut Cx<'_>) {
    let Some(client) = client(id, cx) else {
        return;
    };
    let once: Vec<_> = client.late.once.iter().map(|(n, id)| (*n, *id)).collect();
    for (number, local_id) in once {
        let registry = cx.try_global::<AgentRegistry>();
        if registry.is_none_or(|registry| !registry.session_index.contains_key(&local_id)) {
            let asker = Asker { client: id, number };
            asker.answer(Err(ChatError::ChatClosed), cx);
        }
    }
}

/// Who waits for the hidden session `local_id`.
fn once_asker(local_id: LocalSessionId, cx: &Cx<'_>) -> Option<Asker> {
    let clients = Reads::<Clients>::try_state(cx)?;
    clients.list.iter().find_map(|(id, client)| {
        let mut once = client.late.once.iter();
        let (number, _) = once.find(|(_, session)| **session == local_id)?;
        Some(Asker {
            client: *id,
            number: *number,
        })
    })
}

/// The hidden session `local_id` ended: whoever asked gets the result.
pub(crate) fn once_ended(local_id: LocalSessionId, result: EphemeralResult, cx: &mut Cx<'_>) {
    if let Some(asker) = once_asker(local_id, cx) {
        asker.answer(Ok(Answer::Once(result)), cx);
    }
}

/// Answers `asker` when the turn of a chat ends.
pub(super) fn watch_turn(
    asker: Asker,
    project: &Path,
    chat_id: &str,
    own_limits: bool,
    cx: &mut Cx<'_>,
) {
    // Only the last one that asks hears it.
    end_watches(project, chat_id, cx);
    if let Some(client) = client(asker.client, cx) {
        let chat = (project.to_path_buf(), chat_id.to_owned());
        client.late.turns.insert(asker.number, chat);
    }
    let answer = move |end: TurnEnd, cx: &mut Cx<'_>| asker.answer(Ok(Answer::TurnEnded(end)), cx);
    if own_limits {
        AgentRegistry::watch_pilot_turn_end(project, chat_id.to_owned(), answer, cx);
    } else {
        AgentRegistry::watch_turn_end(project, chat_id.to_owned(), answer, cx);
    }
    AgentRegistry::fire_if_over(project, chat_id, cx);
}

/// Nobody waits for the end of the turn any more.
pub(super) fn unwatch_turn(project: &Path, chat_id: &str, cx: &mut Cx<'_>) {
    AgentRegistry::unwatch_turn_end(project, chat_id, cx);
    end_watches(project, chat_id, cx);
}

/// Answers whoever waits for the end of the turn that they will not hear it.
fn end_watches(project: &Path, chat_id: &str, cx: &mut Cx<'_>) {
    let clients = Reads::<Clients>::try_state(cx);
    let clients = clients.into_iter().flat_map(|clients| &clients.list);
    let waiting: Vec<Asker> = clients
        .flat_map(|(id, client)| client.late.turns.iter().map(move |turn| (*id, turn)))
        .filter(|(_, (_, chat))| chat.0 == project && chat.1 == chat_id)
        .map(|(client, (number, _))| Asker {
            client,
            number: *number,
        })
        .collect();
    for asker in waiting {
        asker.answer(Err(ChatError::ChatClosed), cx);
    }
}

/// Keeps where the code of a sign-in goes.
pub(super) fn sign_in_started(
    id: ClientId,
    provider: ProviderId,
    code: Sender<String>,
    cx: &mut Cx<'_>,
) {
    if let Some(client) = client(id, cx) {
        client.late.sign_ins.insert(provider, code);
    }
}

/// Hands the code to the sign-in, or ends it. Returns whether one waited for it.
pub(super) fn sign_in_code(
    id: ClientId,
    provider: ProviderId,
    code: Option<SignInCode>,
    cx: &mut Cx<'_>,
) -> bool {
    client(id, cx)
        .and_then(|client| client.late.sign_ins.remove(&provider))
        .is_some_and(|sender| code.is_none_or(|code| sender.try_send(code.0).is_ok()))
}
