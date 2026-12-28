//! Project Search on the background executor: the request, the streamed batches, and how the
//! workspace takes them in.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use creso_projects::{
    SearchFileFilters, SearchOptions, SearchPattern, TextSearchHit, TextSearchResult,
    search_project_text_with_progress,
};

use super::super::{CresoWorkspace, MAX_PROJECT_SEARCH_HITS};

/// Why a Project Search produced no result list.
pub(super) enum SearchFailure {
    /// The query is not a valid regex: shown at the query field.
    Pattern(String),
    /// An include or exclude glob is invalid: shown as the summary.
    Filter(String),
}

pub(super) enum SearchStreamEvent {
    Batch(Vec<TextSearchHit>),
    /// The end, with the number of files and folders that could not be read.
    Done(Result<usize, SearchFailure>),
}

pub(super) struct ProjectSearchRequest {
    pub(super) root: PathBuf,
    pub(super) query: String,
    pub(super) options: SearchOptions,
    pub(super) respect_gitignore: bool,
    pub(super) include: String,
    pub(super) exclude: String,
}

pub(super) fn run_search_worker(
    request: &ProjectSearchRequest,
    tx: &async_channel::Sender<SearchStreamEvent>,
    worker_cancel: Arc<AtomicBool>,
) {
    // Compiled once here, on the background executor, and shared by every file.
    let pattern = match SearchPattern::from_field(&request.query, request.options) {
        Ok(pattern) => pattern,
        Err(err) => {
            let failure = SearchFailure::Pattern(err.to_string());
            let _ = tx.send_blocking(SearchStreamEvent::Done(Err(failure)));
            return;
        }
    };
    let tx_progress = tx.clone();
    let result = search_project_text_with_progress(
        &request.root,
        &pattern,
        MAX_PROJECT_SEARCH_HITS,
        SearchFileFilters {
            include: &request.include,
            exclude: &request.exclude,
            respect_gitignore: request.respect_gitignore,
        },
        move |batch| {
            if worker_cancel.load(Ordering::Relaxed) {
                return false;
            }
            if batch.is_empty() {
                return true;
            }
            tx_progress
                .send_blocking(SearchStreamEvent::Batch(batch.to_vec()))
                .is_ok()
        },
    );
    let done = match result {
        // Shown in place of the results, like an invalid filter.
        Ok(TextSearchResult {
            error: Some(err), ..
        }) => Err(SearchFailure::Filter(err)),
        Ok(result) => Ok(result.unreadable),
        Err(err) => Err(SearchFailure::Filter(err.to_string())),
    };
    let _ = tx.send_blocking(SearchStreamEvent::Done(done));
}

pub(super) fn append_search_batch(ws: &mut CresoWorkspace, batch: Vec<TextSearchHit>) {
    match &mut ws.search.results {
        Some(Ok(result)) => {
            let remaining = MAX_PROJECT_SEARCH_HITS.saturating_sub(result.hits.len());
            if remaining == 0 {
                result.truncated = true;
            } else if batch.len() > remaining {
                result.hits.extend(batch.into_iter().take(remaining));
                result.truncated = true;
            } else {
                result.hits.extend(batch);
            }
        }
        _ => {
            ws.search.results = Some(Ok(TextSearchResult {
                hits: batch,
                truncated: false,
                unreadable: 0,
                error: None,
            }));
        }
    }
}

pub(super) fn finish_search(ws: &mut CresoWorkspace, done: Result<usize, SearchFailure>) {
    ws.search.inputs.in_progress = false;
    let unreadable = match done {
        Ok(unreadable) => unreadable,
        Err(SearchFailure::Pattern(err)) => {
            ws.search.results = None;
            ws.search.pattern_error = Some(err);
            return;
        }
        Err(SearchFailure::Filter(err)) => {
            ws.search.results = Some(Err(err));
            return;
        }
    };
    if let Some(Ok(result)) = &mut ws.search.results {
        result.unreadable = unreadable;
        if result.hits.len() >= MAX_PROJECT_SEARCH_HITS {
            result.truncated = true;
        }
    }
}

#[cfg(test)]
mod tests;
