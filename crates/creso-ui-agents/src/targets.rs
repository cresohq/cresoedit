//! Places extensions provide for agents. The editor prepares them, because the extensions run in
//! it; the chat logic takes one over with the chat that starts in it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::ProviderId;
use creso_chats::agent_registry::AgentRegistry;
use creso_chats::agent_registry::targets::{ReviewError, Target, Updates};
use creso_chats::context::ReadHost as _;
use creso_chats_client::copy::ChatKey;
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

/// What chats' targets changed, until it is applied or discarded. All windows show the same.
#[derive(Default)]
struct Reviews(HashMap<(PathBuf, String), Arc<TargetReview>>);

impl Global for Reviews {}

/// The changes of a chat's target that wait for the user.
#[must_use]
pub fn open_review(project: &Path, chat_id: &str, cx: &App) -> Option<Arc<TargetReview>> {
    let reviews = cx.try_global::<Reviews>()?;
    let key = (project.to_path_buf(), chat_id.to_owned());
    reviews.0.get(&key).cloned()
}

/// Whether changes of the target of `chat` wait for the user.
#[must_use]
pub fn has_review(chat: ChatKey, cx: &App) -> bool {
    chats::copy(cx)
        .and_then(|copy| copy.chat(chat))
        .is_some_and(|(project, chat)| open_review(project, &chat.chat_id, cx).is_some())
}

/// Keeps the changes of a chat's target for the user; `None` when there are none.
pub fn show_review(
    project: PathBuf,
    chat_id: String,
    review: Option<Arc<TargetReview>>,
    cx: &mut App,
) {
    let mut reviews = std::mem::take(&mut cx.default_global::<Reviews>().0);
    reviews.retain(|(project, chat), _| chats::chat_by_id(project, chat, cx).is_some());
    let key = (project, chat_id);
    match review {
        Some(review) => reviews.insert(key, review),
        None => reviews.remove(&key),
    };
    cx.set_global(Reviews(reviews));
}

/// Drops `review` after it was applied or discarded, unless a newer one took its place.
pub fn finish_review(review: &Arc<TargetReview>, cx: &mut App) {
    let reviews = cx.default_global::<Reviews>();
    reviews.0.retain(|_, shown| !Arc::ptr_eq(shown, review));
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
