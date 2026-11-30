//! Project-wide search inputs and async search execution.

mod history;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use creso_projects::{
    ProjectSearchSession, SearchFileFilters, TextSearchHit, TextSearchResult,
    search_project_text_with_progress,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext, Context, Entity, Focusable, Subscription, Window};

use self::history::{ProjectSearchHistoryNav, SearchHistoryField, remember_search_entry};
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
    /// Per-workspace ↑/↓ history (newest last), restored from [`ProjectSearchSession`].
    query_history: Vec<String>,
    include_history: Vec<String>,
    exclude_history: Vec<String>,
    history_nav: ProjectSearchHistoryNav,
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
        let subscriptions = [
            (&query, SearchHistoryField::Query),
            (&include, SearchHistoryField::Include),
            (&exclude, SearchHistoryField::Exclude),
        ]
        .map(|(input, field)| {
            cx.subscribe_in(
                input,
                window,
                move |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        this.run_project_search_async(window, cx);
                    }
                    InputEvent::Change => {
                        this.project_search_inputs
                            .history_nav
                            .cursor_mut(field)
                            .abandon_browse();
                        this.schedule_project_search(window, cx);
                    }
                    InputEvent::Blur => {
                        this.remember_search_field_history(field, cx);
                    }
                    InputEvent::Focus => {}
                },
            )
        });
        ProjectSearchInputs {
            query,
            include,
            exclude,
            in_progress: false,
            query_history: Vec::new(),
            include_history: Vec::new(),
            exclude_history: Vec::new(),
            history_nav: ProjectSearchHistoryNav::default(),
            _subscriptions: subscriptions,
        }
    }

    /// Restores Project Search fields and history from the per-workspace session.
    pub(crate) fn restore_project_search_session(
        &mut self,
        session: ProjectSearchSession,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let inputs = &mut self.project_search_inputs;
        inputs.query_history = session.query_history;
        inputs.include_history = session.include_history;
        inputs.exclude_history = session.exclude_history;
        inputs.history_nav = ProjectSearchHistoryNav::default();
        inputs.query.update(cx, |input, cx| {
            input.set_value(session.query, window, cx);
        });
        inputs.include.update(cx, |input, cx| {
            input.set_value(session.include, window, cx);
        });
        inputs.exclude.update(cx, |input, cx| {
            input.set_value(session.exclude, window, cx);
        });
    }

    /// Snapshot of the current Project Search fields + history for `projects.toml`.
    pub(crate) fn current_project_search_session(&self, cx: &App) -> ProjectSearchSession {
        let inputs = &self.project_search_inputs;
        ProjectSearchSession {
            query: inputs.query.read(cx).value().to_string(),
            include: inputs.include.read(cx).value().to_string(),
            exclude: inputs.exclude.read(cx).value().to_string(),
            query_history: inputs.query_history.clone(),
            include_history: inputs.include_history.clone(),
            exclude_history: inputs.exclude_history.clone(),
        }
    }

    /// Saves one Project Search field into history when focus leaves that field.
    pub(crate) fn remember_search_field_history(
        &mut self,
        field: SearchHistoryField,
        cx: &mut Context<'_, Self>,
    ) {
        let value = match field {
            SearchHistoryField::Query => self.project_search_inputs.query.read(cx).value(),
            SearchHistoryField::Include => self.project_search_inputs.include.read(cx).value(),
            SearchHistoryField::Exclude => self.project_search_inputs.exclude.read(cx).value(),
        }
        .to_string();

        let entries = match field {
            SearchHistoryField::Query => &mut self.project_search_inputs.query_history,
            SearchHistoryField::Include => &mut self.project_search_inputs.include_history,
            SearchHistoryField::Exclude => &mut self.project_search_inputs.exclude_history,
        };
        let _ = remember_search_entry(entries, &value);
        self.project_search_inputs
            .history_nav
            .cursor_mut(field)
            .abandon_browse();
        if self.project_index.is_some() {
            self.save_active_project_session(cx);
        }
    }

    /// Applies Arrow Up / Down history for the focused Project Search field.
    pub(crate) fn navigate_project_search_history(
        &mut self,
        older: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(field) = self.focused_search_history_field(window, cx) else {
            return;
        };
        let input = match field {
            SearchHistoryField::Query => self.project_search_inputs.query.clone(),
            SearchHistoryField::Include => self.project_search_inputs.include.clone(),
            SearchHistoryField::Exclude => self.project_search_inputs.exclude.clone(),
        };
        let current = input.read(cx).value().to_string();
        let entries = match field {
            SearchHistoryField::Query => self.project_search_inputs.query_history.clone(),
            SearchHistoryField::Include => self.project_search_inputs.include_history.clone(),
            SearchHistoryField::Exclude => self.project_search_inputs.exclude_history.clone(),
        };
        let next = {
            let cursor = self.project_search_inputs.history_nav.cursor_mut(field);
            if older {
                cursor.older(&entries, &current)
            } else {
                cursor.newer(&entries)
            }
        };
        let Some(value) = next else {
            return;
        };
        input.update(cx, |state, cx| {
            state.set_value(value, window, cx);
            state.select_all(window, cx);
        });
        self.schedule_project_search(window, cx);
        cx.notify();
    }

    fn focused_search_history_field(
        &self,
        window: &Window,
        cx: &Context<'_, Self>,
    ) -> Option<SearchHistoryField> {
        let inputs = &self.project_search_inputs;
        if inputs.query.read(cx).focus_handle(cx).is_focused(window) {
            Some(SearchHistoryField::Query)
        } else if inputs.include.read(cx).focus_handle(cx).is_focused(window) {
            Some(SearchHistoryField::Include)
        } else if inputs.exclude.read(cx).focus_handle(cx).is_focused(window) {
            Some(SearchHistoryField::Exclude)
        } else {
            None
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
