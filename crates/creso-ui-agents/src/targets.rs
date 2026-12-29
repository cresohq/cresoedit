//! Places extensions provide for agents.
//!
//! The extensions run in the editor, so it prepares the places, reports what happens to them, and closes them; the chat logic only knows where the
//! agent of a chat runs and whether that place is ready.

mod place;
#[cfg(all(test, unix))]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_channel::Receiver;
use creso_agents::ProviderId;
use creso_chats_client::copy::ChatKey;
use creso_chats_client::protocol::{Answer, ChatAction, Command, StartTarget};
use creso_chats_client::words::ChatError;
use creso_extension_api::targets::{Phase, Status};
use creso_git::client::TargetReview;
use creso_kit::{App, BorrowAppContext as _, Global, Task};

pub use self::place::Offer;
use self::place::{Place, ReviewError, Updates};
use crate::chats;

/// The prepared places, by the id of their chat. Exists once the first one was prepared.
#[derive(Default)]
struct Places(HashMap<String, Held>);

impl Global for Places {}

struct Held {
    project: PathBuf,
    place: Place,
    /// What is reported once the chat runs.
    updates: Option<Updates>,
}

/// Prepares `offer` for a new chat of `provider`. What is returned belongs in the
/// [`Command::Start`] that has to follow.
pub fn prepare(
    project: PathBuf,
    provider: ProviderId,
    offer: Offer,
    cx: &mut App,
) -> Task<Result<StartTarget, ChatError>> {
    let id = chats::answer(
        Command::ReserveId {
            project: project.clone(),
            provider,
        },
        cx,
    );
    cx.spawn(async move |cx| {
        let Ok(Answer::Chat(chat_id)) = id.recv().await.unwrap_or(Err(ChatError::CliExited)) else {
            return Err(ChatError::RegistryUnavailable);
        };
        let executor = cx.background_executor().clone();
        let (cwd, chat, background) = (project.clone(), chat_id.clone(), executor.clone());
        let prepare = async move { offer.prepare(&cwd, &chat, &background) };
        let (info, place, updates) = executor.spawn(prepare).await?;
        cx.update(|cx| {
            let held = Held {
                project,
                place,
                updates: Some(updates),
            };
            let places = &mut cx.default_global::<Places>().0;
            places.insert(chat_id.clone(), held);
        });
        Ok(StartTarget { chat_id, info })
    })
}

/// Closes the place prepared for `chat_id`, whose chat does not start after all.
pub fn give_up(chat_id: &str, cx: &mut App) {
    if cx.has_global::<Places>() {
        let place = cx.update_global::<Places, _>(|places, _| places.0.remove(chat_id));
        drop(place);
    }
}

/// The chat `chat_id` runs in its place: the logic hears what happens to it.
pub(crate) fn started(chat_id: &str, cx: &mut App) {
    let watched = cx.has_global::<Places>().then(|| {
        cx.update_global::<Places, _>(|places, _| {
            let held = places.0.get_mut(chat_id)?;
            Some((held.project.clone(), held.updates.take()?))
        })
    });
    let Some((project, updates)) = watched.flatten() else {
        return;
    };
    let chat_id = chat_id.to_owned();
    cx.spawn(async move |cx| {
        loop {
            let refreshed = updates.recv().await.is_ok();
            let ask = cx.update(|cx| {
                let places = cx.try_global::<Places>()?;
                Some(places.0.get(&chat_id)?.place.ask_status())
            });
            let Some(ask) = ask else {
                break;
            };
            let status = if refreshed {
                cx.background_executor().spawn(async move { ask() }).await
            } else {
                place::gone()
            };
            let ended = status.state == Phase::Ended;
            cx.update(|cx| report(&project, &chat_id, status, cx));
            if ended {
                break;
            }
        }
    })
    .detach();
}

/// Tells the logic the state of the place of a chat.
fn report(project: &Path, chat_id: &str, status: Status, cx: &mut App) {
    let command = Command::Chat {
        project: project.to_path_buf(),
        chat_id: chat_id.to_owned(),
        action: ChatAction::TargetStatus {
            state: status.state,
            message: status.message,
        },
    };
    chats::tell(command, cx);
}

/// Closes the places of chats that are gone or whose place ended.
pub(crate) fn close_unused(cx: &mut App) {
    let Some(places) = cx
        .try_global::<Places>()
        .filter(|places| !places.0.is_empty())
    else {
        return;
    };
    let unused: Vec<String> = (places.0.iter())
        .filter(|(_, held)| held.updates.is_none())
        .filter(|(chat_id, held)| {
            chats::chat_by_id(&held.project, chat_id, cx)
                .and_then(|chat| chat.target.as_ref())
                .is_none_or(|target| !target.live)
        })
        .map(|(chat_id, _)| chat_id.clone())
        .collect();
    for chat_id in unused {
        give_up(&chat_id, cx);
    }
}

/// Closes every place. Each receiver closes once one of them is closed.
pub(crate) fn close_all(cx: &mut App) -> Vec<Receiver<()>> {
    if !cx.has_global::<Places>() {
        return Vec::new();
    }
    let places = std::mem::take(&mut cx.global_mut::<Places>().0);
    places
        .into_values()
        .map(|held| held.place.close())
        .collect()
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
    let place = &cx.try_global::<Places>()?.0.get(&chat_id)?.place;
    let read = place.review(project.clone(), chat_id.clone());
    Some(cx.spawn(async move |cx| {
        let status = match cx.background_executor().spawn(async move { read() }).await {
            Ok(review) => return Ok(review),
            Err(ReviewError::Git(error)) => return Err(Some(error)),
            Err(ReviewError::Status(status)) => status,
        };
        cx.update(|cx| report(&project, &chat_id, status, cx));
        Err(None)
    }))
}
