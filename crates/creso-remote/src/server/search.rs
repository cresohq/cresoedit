//! Searches the chats of a workspace, active and archived, for the phone app. It finds what the
//! search of the editor finds ([`creso_agents::chat_search`]) and sends only the hits.

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use creso_agents::chat_files::ChatFilesError;
use creso_agents::chat_search::{ChatSearchHit, search_active, search_archived};
use creso_agents::{ArchivedChat, ChatSearchQuery, ProviderId, SearchMessage, Snippet};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::warn;

use super::{AppRouterState, SignedJson, not_found_response, shutting_down_response};
use crate::state::chats::SearchedChats;

/// Most hits of one answer.
const MAX_HITS: usize = 50;

pub(super) fn routes() -> Router<Arc<AppRouterState>> {
    Router::new().route(
        "/api/v1/workspaces/{workspace_id}/search",
        post(handle_search),
    )
}

/// A body instead of a URL parameter, so that no proxy logs what the user looks for.
#[derive(Debug, Deserialize)]
struct SearchRequest {
    query: String,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
struct SearchResponse {
    /// Active chats first, then archived ones, each in the order of its list.
    hits: Vec<SearchHitDto>,
    /// Whether more chats match than `hits` has.
    more: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct SearchHitDto {
    chat_id: String,
    title: String,
    provider: ProviderId,
    provider_label: &'static str,
    archived: bool,
    updated_at_secs: u64,
    /// Position of the first matching message in the chat; `null` when only the title matched.
    message_index: Option<usize>,
    /// How many prompts and replies match.
    matching_messages: usize,
    snippet: Vec<SnippetPart>,
}

/// A piece of a snippet. Clients count the characters of a text differently, so matches are not
/// sent as positions.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct SnippetPart {
    text: String,
    /// Whether it matches a word of the query.
    #[serde(rename = "match")]
    is_match: bool,
}

impl From<ChatSearchHit> for SearchHitDto {
    fn from(hit: ChatSearchHit) -> Self {
        Self {
            chat_id: hit.chat_id,
            title: hit.title,
            provider: hit.provider,
            provider_label: hit.provider.display_name(),
            archived: hit.archived,
            updated_at_secs: hit.updated_at_secs,
            message_index: hit.found.message_index,
            matching_messages: hit.found.matching_messages,
            snippet: snippet_parts(&hit.found.snippet),
        }
    }
}

fn snippet_parts(snippet: &Snippet) -> Vec<SnippetPart> {
    let mut parts = Vec::new();
    let mut add = |range: std::ops::Range<usize>, is_match| {
        if let Some(text) = snippet.text.get(range).filter(|text| !text.is_empty()) {
            let text = text.to_owned();
            parts.push(SnippetPart { text, is_match });
        }
    };
    let mut end = 0;
    for mark in &snippet.marks {
        add(end..mark.start, false);
        add(mark.clone(), true);
        end = mark.end;
    }
    add(end..snippet.text.len(), false);
    parts
}

/// Tells a search that nobody waits for it any more. The server drops the handler when the phone
/// closes its connection, which it does as soon as the user types on.
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

async fn handle_search(
    State(state): State<Arc<AppRouterState>>,
    Path(workspace_id): Path<String>,
    SignedJson(request): SignedJson<SearchRequest>,
) -> Response {
    let Some(chats) = state.bridge.searched_chats(&workspace_id) else {
        return not_found_response("Workspace not found");
    };
    let Some(query) = ChatSearchQuery::parse(&request.query) else {
        return Json(SearchResponse::default()).into_response();
    };
    let stop = StopOnDrop(Arc::default());
    let stopped = stop.0.clone();
    let search = tokio::task::spawn_blocking(move || {
        search(&query, &chats, ArchivedChat::load_search_text, || {
            !stopped.load(Ordering::Relaxed)
        })
    });
    let found = tokio::select! {
        biased;
        () = state.wait_for_shutdown() => return shutting_down_response(),
        found = search => found,
    };
    drop(stop);
    match found {
        Ok(found) => Json(found).into_response(),
        Err(error) => {
            warn!(%error, "The chat search failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "The search failed on the computer." })),
            )
                .into_response()
        }
    }
}

/// Reads the chats one after the other until it has enough hits or `wanted` says no.
fn search(
    query: &ChatSearchQuery,
    chats: &SearchedChats,
    load: impl Fn(&ArchivedChat) -> Result<Vec<SearchMessage>, ChatFilesError>,
    wanted: impl Fn() -> bool,
) -> SearchResponse {
    let active = chats.active.iter().take_while(|_| wanted());
    let archived = chats.archived.iter().take_while(|_| wanted());
    let mut found = search_active(query, active).chain(search_archived(
        query,
        archived.map(|chat| &chat.transcript),
        load,
    ));
    let hits = found.by_ref().take(MAX_HITS).map(Into::into).collect();
    SearchResponse {
        hits,
        more: found.next().is_some(),
    }
}
