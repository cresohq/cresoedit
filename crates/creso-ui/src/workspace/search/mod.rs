//! Project-wide search inputs and async search execution.

mod history;
mod replace_all;
mod replace_report;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use creso_core::DocumentId;
use creso_projects::{
    ProjectSearchSession, SearchFileFilters, TextSearchHit, TextSearchResult, replace_project_text,
    search_project_text_with_progress,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{App, AppContext, Context, Entity, Focusable, Subscription, Window};
use tracing::warn;

use self::history::{ProjectSearchHistoryNav, SearchHistoryField, remember_search_entry};
use self::replace_all::{
    OpenBufferOutcome, OpenBufferReplaceResult, OpenBufferSnapshot, ProjectReplaceRequest,
    replace_in_snapshots,
};
pub(crate) use self::replace_report::ReplaceFailures;
use self::replace_report::replace_outcome_message;
use super::git_worktree::set_editor_value_preserving_view;
use super::{CresoWorkspace, MAX_PROJECT_SEARCH_HITS};
use crate::git_panel::SidebarTab;

/// Debounce delay so typing does not restart a full-project scan on every keystroke.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);

/// Toggle state for project text search (session-local; not persisted).
#[derive(Debug, Clone, Copy)]
pub(crate) struct ProjectSearchPrefs {
    pub case_sensitive: bool,
    pub respect_gitignore: bool,
    /// Show the Replace field and Replace All control (session-local).
    pub replace_mode: bool,
}

impl Default for ProjectSearchPrefs {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            respect_gitignore: true,
            replace_mode: false,
        }
    }
}

pub(crate) struct ProjectSearchInputs {
    pub(crate) query: Entity<InputState>,
    pub(crate) replacement: Entity<InputState>,
    pub(crate) include: Entity<InputState>,
    pub(crate) exclude: Entity<InputState>,
    pub(crate) in_progress: bool,
    /// True while a Project Search → Replace All job is writing files.
    pub(crate) replace_in_progress: bool,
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
        let replacement =
            cx.new(|cx| InputState::new(window, cx).placeholder("Replace in Project…"));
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
                        this.search
                            .inputs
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
            replacement,
            include,
            exclude,
            in_progress: false,
            replace_in_progress: false,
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
        let inputs = &mut self.search.inputs;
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
        let inputs = &self.search.inputs;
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
            SearchHistoryField::Query => self.search.inputs.query.read(cx).value(),
            SearchHistoryField::Include => self.search.inputs.include.read(cx).value(),
            SearchHistoryField::Exclude => self.search.inputs.exclude.read(cx).value(),
        }
        .to_string();

        let entries = match field {
            SearchHistoryField::Query => &mut self.search.inputs.query_history,
            SearchHistoryField::Include => &mut self.search.inputs.include_history,
            SearchHistoryField::Exclude => &mut self.search.inputs.exclude_history,
        };
        let _ = remember_search_entry(entries, &value);
        self.search
            .inputs
            .history_nav
            .cursor_mut(field)
            .abandon_browse();
        if self.explorer.tree.is_some() {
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
            SearchHistoryField::Query => self.search.inputs.query.clone(),
            SearchHistoryField::Include => self.search.inputs.include.clone(),
            SearchHistoryField::Exclude => self.search.inputs.exclude.clone(),
        };
        let current = input.read(cx).value().to_string();
        let entries = match field {
            SearchHistoryField::Query => self.search.inputs.query_history.clone(),
            SearchHistoryField::Include => self.search.inputs.include_history.clone(),
            SearchHistoryField::Exclude => self.search.inputs.exclude_history.clone(),
        };
        let next = {
            let cursor = self.search.inputs.history_nav.cursor_mut(field);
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
        let inputs = &self.search.inputs;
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
        self.search
            .inputs
            .query
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn toggle_search_case_sensitivity(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.search.prefs.case_sensitive = !self.search.prefs.case_sensitive;
        self.run_project_search_async(window, cx);
    }

    pub(crate) fn toggle_search_gitignore(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.search.prefs.respect_gitignore = !self.search.prefs.respect_gitignore;
        self.run_project_search_async(window, cx);
    }

    pub(crate) fn toggle_project_search_replace_mode(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.search.prefs.replace_mode = !self.search.prefs.replace_mode;
        self.search.pending_replace = None;
        if self.search.prefs.replace_mode {
            self.search
                .inputs
                .replacement
                .update(cx, |input, cx| input.focus(window, cx));
        } else {
            self.search
                .inputs
                .query
                .update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    pub(crate) fn request_project_replace_all(&mut self, cx: &mut Context<'_, Self>) {
        if self.search.inputs.replace_in_progress
            || self.search.inputs.in_progress
            || self.search.pending_replace.is_some()
        {
            return;
        }
        let has_matches = matches!(
            &self.search.results,
            Some(Ok(result)) if !result.hits.is_empty()
        );
        if !has_matches {
            return;
        }
        let replacement = self.search.inputs.replacement.read(cx).value().to_string();
        self.search.pending_replace = Some(replacement);
        cx.notify();
    }

    pub(crate) fn confirm_project_replace_all(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(replacement) = self.search.pending_replace.take() else {
            return;
        };
        if self.search.inputs.replace_in_progress {
            return;
        }
        let Some(request) = self.project_replace_request(replacement, cx) else {
            return;
        };

        let snapshots = self.snapshot_open_text_buffers(cx);
        self.search.inputs.replace_in_progress = true;
        self.search.replace_failures = None;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let (request, outcomes) = cx
                .background_executor()
                .spawn(async move {
                    let outcomes = replace_in_snapshots(&request, snapshots);
                    (request, outcomes)
                })
                .await;

            let Ok(open) = this.update_in(cx, |ws, window, cx| {
                ws.apply_replace_to_open_buffers(&request, outcomes, window, cx)
            }) else {
                return;
            };

            let root = request.root.clone();
            let open_files_changed = open.files_changed;
            let open_replacements = open.replacements;
            let disk = cx
                .background_executor()
                .spawn(async move {
                    replace_project_text(
                        &request.root,
                        &request.query,
                        &request.replacement,
                        request.case_sensitive,
                        SearchFileFilters {
                            include: &request.include,
                            exclude: &request.exclude,
                            respect_gitignore: request.respect_gitignore,
                        },
                        &open.skip_paths,
                    )
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                ws.search.inputs.replace_in_progress = false;
                match disk {
                    Ok(summary) => {
                        let message = replace_outcome_message(
                            open_replacements + summary.replacements,
                            open_files_changed + summary.files_changed,
                            summary.failed.len(),
                        );
                        if message.is_error {
                            for failure in &summary.failed {
                                warn!(
                                    path = %failure.full_path.display(),
                                    reason = %failure.reason,
                                    "Project replace all could not change file"
                                );
                            }
                            ws.set_error(message.text);
                            ws.search.replace_failures = Some(ReplaceFailures {
                                root,
                                files: summary.failed,
                            });
                        } else {
                            ws.set_info(message.text);
                        }
                        ws.run_project_search_async(window, cx);
                    }
                    Err(err) => {
                        warn!(error = %err, "Project replace all failed");
                        ws.set_error(err.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn project_replace_request(
        &self,
        replacement: String,
        cx: &Context<'_, Self>,
    ) -> Option<ProjectReplaceRequest> {
        let root = self.explorer.tree.as_ref()?.root_path.clone();
        let query = self.search.inputs.query.read(cx).value().to_string();
        if query.trim().is_empty() {
            return None;
        }
        Some(ProjectReplaceRequest {
            root,
            query,
            replacement,
            case_sensitive: self.search.prefs.case_sensitive,
            respect_gitignore: self.search.prefs.respect_gitignore,
            include: self.search.inputs.include.read(cx).value().to_string(),
            exclude: self.search.inputs.exclude.read(cx).value().to_string(),
        })
    }

    /// Open, editable tabs backed by a file, with their editor.
    fn open_text_buffers(&self) -> Vec<(DocumentId, PathBuf)> {
        self.tabs
            .documents()
            .iter()
            .filter(|doc| doc.can_edit_text() && self.editors.contains_key(&doc.id()))
            .filter_map(|doc| Some((doc.id(), PathBuf::from(doc.path()?))))
            .collect()
    }

    /// Editor revision of `doc_id`, or `None` while an edit is still waiting to be synced.
    fn settled_revision(&self, doc_id: DocumentId) -> Option<u64> {
        self.editors
            .get(&doc_id)
            .filter(|slot| !slot.pending_change.is_pending())
            .map(|slot| slot.revision)
    }

    /// O(1) snapshots of every open tab's text (the rope is shared, not copied).
    fn snapshot_open_text_buffers(&self, cx: &Context<'_, Self>) -> Vec<OpenBufferSnapshot> {
        self.open_text_buffers()
            .into_iter()
            .filter_map(|(doc_id, _)| {
                let slot = self.editors.get(&doc_id)?;
                Some(OpenBufferSnapshot {
                    doc_id,
                    text: slot.state.read(cx).text().clone(),
                    revision: self.settled_revision(doc_id),
                })
            })
            .collect()
    }

    /// Applies the background pass to the tabs open now. A tab edited or opened while the pass
    /// ran is replaced from its current text here instead, so no match is lost.
    fn apply_replace_to_open_buffers(
        &mut self,
        request: &ProjectReplaceRequest,
        mut outcomes: HashMap<DocumentId, OpenBufferOutcome>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> OpenBufferReplaceResult {
        let mut result = OpenBufferReplaceResult::default();
        let mut clean_to_save = Vec::new();

        for (doc_id, path) in self.open_text_buffers() {
            result.skip_paths.insert(path);
            let revision = self.settled_revision(doc_id);
            let replaced = match outcomes.remove(&doc_id) {
                Some(outcome) if revision.is_some() && outcome.revision == revision => {
                    outcome.replaced
                }
                _ => self
                    .editors
                    .get(&doc_id)
                    .and_then(|slot| request.replace_in(&slot.state.read(cx).value())),
            };
            let Some((replaced, count)) = replaced else {
                continue;
            };
            let was_dirty = self
                .tabs
                .document(doc_id)
                .is_some_and(creso_core::Document::is_dirty);
            result.replacements += count;
            result.files_changed += 1;
            if let Some(slot) = self.editors.get_mut(&doc_id) {
                // Replaced text without edit events: a snippet session cannot follow it.
                slot.snippet_session.borrow_mut().end();
                slot.head_text = None;
                slot.revision = slot.revision.wrapping_add(1);
                slot.state.update(cx, |editor, cx| {
                    set_editor_value_preserving_view(editor, &replaced, window, cx);
                });
            }
            if let Some(doc) = self.tabs.document_mut(doc_id) {
                doc.sync_content(&replaced);
            }
            self.refresh_after_text_replaced(doc_id, window, cx);
            if !was_dirty {
                clean_to_save.push(doc_id);
            }
        }

        for doc_id in clean_to_save {
            self.save_document(doc_id, false, window, cx);
        }
        result
    }

    fn schedule_project_search(&mut self, window: &Window, cx: &Context<'_, Self>) {
        self.search.task = None;
        self.search.task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.run_project_search_async(window, cx);
            });
        }));
    }

    pub(super) fn run_project_search_async(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.search.task = None;
        self.search.inputs.in_progress = false;
        self.search.results = None;
        self.search.selected_hit = None;
        self.search.pending_replace = None;
        cx.notify();

        let Some(request) = self.project_search_request(cx) else {
            return;
        };
        let (tx, rx) = async_channel::bounded::<SearchStreamEvent>(64);
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);

        self.search.inputs.in_progress = true;
        self.search.results = Some(Ok(TextSearchResult::default()));
        cx.notify();

        self.search.task = Some(cx.spawn_in(window, async move |this, cx| {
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
                ws.search.inputs.in_progress = false;
                cx.notify();
            });
        }));
    }

    fn project_search_request(&self, cx: &Context<'_, Self>) -> Option<ProjectSearchRequest> {
        let root = self.explorer.tree.as_ref()?.root_path.clone();
        let query = self.search.inputs.query.read(cx).value().to_string();
        if query.trim().is_empty() {
            return None;
        }
        Some(ProjectSearchRequest {
            root,
            query,
            case_sensitive: self.search.prefs.case_sensitive,
            respect_gitignore: self.search.prefs.respect_gitignore,
            include: self.search.inputs.include.read(cx).value().to_string(),
            exclude: self.search.inputs.exclude.read(cx).value().to_string(),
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
            }));
        }
    }
}

fn finish_search(ws: &mut CresoWorkspace, done: Result<(), String>) {
    ws.search.inputs.in_progress = false;
    if let Err(err) = done {
        ws.search.results = Some(Err(err));
        return;
    }
    if let Some(Ok(result)) = &mut ws.search.results
        && result.hits.len() >= MAX_PROJECT_SEARCH_HITS
    {
        result.truncated = true;
    }
}
