//! Places extensions provide for agents. The editor prepares them, because the extensions run in
//! it; the chat logic takes one over with the chat that starts in it.

use std::collections::HashMap;
use std::path::PathBuf;

use creso_agents::ProviderId;
use creso_chats::agent_registry::AgentRegistry;
use creso_chats::agent_registry::targets::{ReviewError, Target, Updates};
use creso_chats::context::ReadHost as _;
use creso_chats_client::protocol::{Answer, Command};
use creso_chats_client::words::ChatError;
use creso_git::client::TargetReview;
use creso_kit::{App, BorrowAppContext as _, Global, Task};

pub use creso_chats::agent_registry::targets::Offer;

use crate::chats;
use crate::editor::AppChats as _;

/// Prepared targets whose chats did not start yet, by the id reserved for the chat.
#[derive(Default)]
struct Waiting(HashMap<String, (Target, Updates)>);

impl Global for Waiting {}

/// Prepares `offer` for a new chat of `provider`. The id returned names it in the
/// [`Command::Start`] that has to follow.
pub fn prepare(
    project: PathBuf,
    provider: ProviderId,
    offer: Offer,
    cx: &mut App,
) -> Task<Result<String, ChatError>> {
    let id = chats::answer(
        Command::ReserveId {
            project: project.clone(),
            provider,
        },
        cx,
    );
    cx.spawn(async move |cx| {
        let Ok(Answer::Chat(id)) = id.recv().await.unwrap_or(Err(ChatError::CliExited)) else {
            return Err(ChatError::RegistryUnavailable);
        };
        let executor = cx.update(|cx| cx.chats_ref().background_executor());
        let chat = id.clone();
        let prepare = async move { offer.prepare(&project, &chat, &executor) };
        let prepared = cx.background_executor().spawn(prepare).await?;
        cx.update(|cx| {
            let waiting = &mut cx.default_global::<Waiting>().0;
            waiting.insert(id.clone(), prepared);
        });
        Ok(id)
    })
}

/// Hands over the target prepared for `chat_id`.
pub(crate) fn take(chat_id: &str, cx: &mut App) -> Option<(Target, Updates)> {
    if !cx.has_global::<Waiting>() {
        return None;
    }
    cx.update_global::<Waiting, _>(|waiting, _| waiting.0.remove(chat_id))
}

/// Closes the target prepared for `chat_id`, whose chat does not start after all.
pub fn give_up(chat_id: &str, cx: &mut App) {
    drop(take(chat_id, cx));
}

/// Reads what the agent of a chat changed in its target. `None` when the target does not run. The
/// error says why that failed; without one, the chat itself shows that the target is not ready.
pub fn review(
    project: PathBuf,
    chat_id: String,
    cx: &App,
) -> Option<Task<Result<TargetReview, Option<String>>>> {
    let registry = cx.chat_state::<AgentRegistry>()?;
    let chat = registry.workspace(&project)?.session_by_chat_id(&chat_id)?;
    let fetch = chat.fetch_target(project.clone())?;
    Some(cx.spawn(async move |cx| {
        let status = match cx.background_executor().spawn(async move { fetch() }).await {
            Ok(review) => return Ok(review),
            Err(ReviewError::Git(error)) => return Err(Some(error)),
            Err(ReviewError::Status(status)) => status,
        };
        cx.update(|cx| {
            let id = AgentRegistry::find_local_id_by_chat_id(&project, &chat_id, &cx.chats_ref());
            if let Some(id) = id {
                AgentRegistry::target_status(&project, id, status, &mut cx.chats());
            }
        });
        Err(None)
    }))
}
