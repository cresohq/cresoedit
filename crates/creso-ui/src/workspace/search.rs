//! Project-wide search inputs and async search execution.

use creso_projects::{SearchFileFilters, search_project_text_with_filters};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext, Context, Window};

use super::{CresoWorkspace, MAX_PROJECT_SEARCH_HITS, ProjectSearchInputs};
use crate::git_panel::SidebarTab;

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
            cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Change) {
                    this.run_project_search_async(window, cx);
                }
            })
        });
        ProjectSearchInputs {
            query,
            include,
            exclude,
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

    pub(super) fn run_project_search_async(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        self.project_search_task = None;
        self.search_results = None;
        cx.notify();

        let Some(root) = self.project_index.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };
        let query = self
            .project_search_inputs
            .query
            .read(cx)
            .value()
            .to_string();
        if query.trim().is_empty() {
            return;
        }

        let case_sensitive = self.search_prefs.case_sensitive;
        let respect_gitignore = self.search_prefs.respect_gitignore;
        let include = self
            .project_search_inputs
            .include
            .read(cx)
            .value()
            .to_string();
        let exclude = self
            .project_search_inputs
            .exclude
            .read(cx)
            .value()
            .to_string();
        self.project_search_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    search_project_text_with_filters(
                        &root,
                        &query,
                        case_sensitive,
                        MAX_PROJECT_SEARCH_HITS,
                        SearchFileFilters {
                            include: &include,
                            exclude: &exclude,
                            respect_gitignore,
                        },
                    )
                    .map_err(|err| err.to_string())
                })
                .await;

            let _ = this.update(cx, |ws, cx| {
                ws.search_results = Some(result);
                cx.notify();
            });
        }));
    }
}
