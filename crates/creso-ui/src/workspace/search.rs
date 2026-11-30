//! Project-wide search inputs and async search execution.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use creso_projects::{
    SearchFileFilters, TextSearchHit, TextSearchResult, search_project_text_with_progress,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext, Context, Entity, Subscription, Window};

use super::{CresoWorkspace, MAX_PROJECT_SEARCH_HITS};
use crate::git_panel::SidebarTab;

/// Debounce delay so typing does not restart a full-project scan on every keystroke.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);

/// Toggle state for project text search and the explorer ignore policy.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ProjectSearchPrefs {
    pub case_sensitive: bool,
    pub respect_gitignore: bool,
    pub explorer_respect_gitignore: bool,
}

impl Default for ProjectSearchPrefs {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            respect_gitignore: true,
            explorer_respect_gitignore: true,
        }
    }
}

pub(crate) struct ProjectSearchInputs {
    pub(crate) query: Entity<InputState>,
    pub(crate) include: Entity<InputState>,
    pub(crate) exclude: Entity<InputState>,
    pub(crate) in_progress: bool,
    _subscriptions: [Subscription; 3],
}

enum SearchStreamEvent {
    Batch(Vec<TextSearchHit>),
    Done(Result<(), String>),
}

struct ProjectSearchRequest {
    root: PathBuf,
    query: String,
    case_sensitive: bool,
    respect_gitignore: bool,
    include: String,
    exclude: String,
}

impl CresoWorkspace {
    pub(super) fn create_search_inputs(
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> ProjectSearchInputs {
        let [query, include, exclude] =
            ["Find in Project…", "e.g. ./src, .rs", "e.g. tests, .snap"].map(|placeholder| {
                cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
            });
        let subscriptions = [&query, &include, &exclude].map(|input| {
            cx.subscribe_in(
                input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        this.run_project_search_async(window, cx);
                    }
                    InputEvent::Change => {
                        this.schedule_project_search(window, cx);
                    }
                    _ => {}
                },
            )
        });
        ProjectSearchInputs {
            query,
            include,
            exclude,
            in_progress: false,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn focus_project_search(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.sidebar_visible = true;
        self.sidebar_tab = SidebarTab::Search;
        self.project_search_inputs
            .query
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn toggle_search_case_sensitivity(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.search_prefs.case_sensitive = !self.search_prefs.case_sensitive;
        self.run_project_search_async(window, cx);
    }

    pub(crate) fn toggle_search_gitignore(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.search_prefs.respect_gitignore = !self.search_prefs.respect_gitignore;
        self.run_project_search_async(window, cx);
    }

    fn schedule_project_search(&mut self, window: &Window, cx: &Context<'_, Self>) {
        self.project_search_task = None;
        self.project_search_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.run_project_search_async(window, cx);
            });
        }));
    }

    pub(super) fn run_project_search_async(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.project_search_task = None;
        self.project_search_inputs.in_progress = false;
        self.search_results = None;
        cx.notify();

        let Some(request) = self.project_search_request(cx) else {
            return;
        };
        let (tx, rx) = async_channel::bounded::<SearchStreamEvent>(64);
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);

        self.project_search_inputs.in_progress = true;
        self.search_results = Some(Ok(TextSearchResult::default()));
        cx.notify();

        self.project_search_task = Some(cx.spawn_in(window, async move |this, cx| {
            let search_task = cx.background_executor().spawn(async move {
                run_search_worker(&request, &tx, worker_cancel);
            });

            while let Ok(event) = rx.recv().await {
                match event {
                    SearchStreamEvent::Batch(batch) => {
                        let alive = this.update(cx, |ws, cx| {
                            append_search_batch(ws, batch);
                            cx.notify();
                        });
                        if alive.is_err() {
                            cancel.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                    SearchStreamEvent::Done(done) => {
                        let _ = this.update(cx, |ws, cx| {
                            finish_search(ws, done);
                            cx.notify();
                        });
                        break;
                    }
                }
            }

            cancel.store(true, Ordering::Relaxed);
            search_task.await;
            let _ = this.update(cx, |ws, cx| {
                ws.project_search_inputs.in_progress = false;
                cx.notify();
            });
        }));
    }

    fn project_search_request(&self, cx: &Context<'_, Self>) -> Option<ProjectSearchRequest> {
        let root = self.project_index.as_ref()?.root_path.clone();
        let query = self
            .project_search_inputs
            .query
            .read(cx)
            .value()
            .to_string();
        if query.trim().is_empty() {
            return None;
        }
        Some(ProjectSearchRequest {
            root,
            query,
            case_sensitive: self.search_prefs.case_sensitive,
            respect_gitignore: self.search_prefs.respect_gitignore,
            include: self
                .project_search_inputs
                .include
                .read(cx)
                .value()
                .to_string(),
            exclude: self
                .project_search_inputs
                .exclude
                .read(cx)
                .value()
                .to_string(),
        })
    }
}

fn run_search_worker(
    request: &ProjectSearchRequest,
    tx: &async_channel::Sender<SearchStreamEvent>,
    worker_cancel: Arc<AtomicBool>,
) {
    let tx_progress = tx.clone();
    let result = search_project_text_with_progress(
        &request.root,
        &request.query,
        request.case_sensitive,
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
        Ok(_) => Ok(()),
        Err(err) => Err(err.to_string()),
    };
    let _ = tx.send_blocking(SearchStreamEvent::Done(done));
}

fn append_search_batch(ws: &mut CresoWorkspace, batch: Vec<TextSearchHit>) {
    match &mut ws.search_results {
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
            ws.search_results = Some(Ok(TextSearchResult {
                hits: batch,
                truncated: false,
            }));
        }
    }
}

fn finish_search(ws: &mut CresoWorkspace, done: Result<(), String>) {
    ws.project_search_inputs.in_progress = false;
    if let Err(err) = done {
        ws.search_results = Some(Err(err));
        return;
    }
    if let Some(Ok(result)) = &mut ws.search_results
        && result.hits.len() >= MAX_PROJECT_SEARCH_HITS
    {
        result.truncated = true;
    }
}
