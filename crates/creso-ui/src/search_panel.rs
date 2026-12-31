//! Sidebar panel for project-wide full-text search (`Cmd+Shift+F`).

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::button::{Button, ButtonVariants};
use creso_kit::component::input::{Input, InputState, MoveDown, MoveUp};
use creso_kit::component::{ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable};
use creso_kit::{
    AnyElement, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};
use creso_projects::{TextSearchHit, TextSearchResult};

use crate::actions::{
    PROJECT_SEARCH_CONTEXT, SearchToggle, ToggleSearchMatchCase, ToggleSearchRegex,
    ToggleSearchWholeWord,
};
use crate::workspace::CresoWorkspace;

/// The match count of a finished search, and how much of the project it could not look at.
fn finished_summary(result: &TextSearchResult) -> String {
    let matches = match result.hits.len() {
        count if result.truncated => tr!("app.search_panel.matches_limit_reached", count),
        0 => String::from(tr!("app.search_panel.no_matches")),
        count => tr_n!("app.search_panel.matches", count),
    };
    if result.unreadable == 0 {
        return matches;
    }
    let gaps = tr_n!("app.search_panel.could_not_be_read", result.unreadable);
    format!("{matches} · {gaps}")
}

impl CresoWorkspace {
    pub(crate) fn render_search_panel(&self, cx: &Context<'_, Self>) -> AnyElement {
        render_span!("render_search_panel");
        let theme = cx.theme();
        let muted_color = theme.muted_foreground;

        if self.explorer.tree.is_none() {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .gap_2()
                .child(div().text_xs().text_color(muted_color).child(
                    crate::actions::shortcut_text(tr_template!(
                        "app.search_panel.open_a_project_with_or_drag"
                    )),
                ))
                .into_any_element();
        }

        let summary_text = self.search_summary_text(cx);

        let mut panel = div()
            .id("project-search-panel")
            .key_context(PROJECT_SEARCH_CONTEXT)
            // Capture Input's MoveUp/MoveDown before the single-line no-op handler so ↑/↓
            // walk search history like VS Code / Cursor.
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                this.navigate_project_search_history(true, window, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                this.navigate_project_search_history(false, window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &ToggleSearchMatchCase, window, cx| {
                this.toggle_project_search_option(SearchToggle::MatchCase, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSearchRegex, window, cx| {
                this.toggle_project_search_option(SearchToggle::Regex, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSearchWholeWord, window, cx| {
                this.toggle_project_search_option(SearchToggle::WholeWord, window, cx);
            }))
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_color)
                            .min_w(px(0.0))
                            .truncate()
                            .child(tr!("app.search_panel.project_search")),
                    )
                    .child(self.render_search_options(cx)),
            )
            .child(Input::new(&self.search.inputs.query));

        // An invalid regex is reported at the field, in place of a result summary.
        let pattern_error = self.search.pattern_error.clone();
        if let Some(error) = &pattern_error {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(theme.danger)
                    .child(error.clone()),
            );
        }

        if self.search.prefs.replace_mode {
            panel = panel.child(self.render_search_replace_row(cx));
        }

        panel = panel
            .child(Self::render_search_filter(
                tr!("app.search_panel.files_to_include"),
                &self.search.inputs.include,
                cx,
            ))
            .child(Self::render_search_filter(
                tr!("app.search_panel.files_to_exclude"),
                &self.search.inputs.exclude,
                cx,
            ))
            .children(
                pattern_error
                    .is_none()
                    .then(|| div().text_xs().text_color(muted_color).child(summary_text)),
            );

        if let Some(confirm) = self.render_project_replace_confirm(cx) {
            panel = panel.child(confirm);
        }
        if let Some(failures) = self.render_project_replace_failures(cx) {
            panel = panel.child(failures);
        }

        panel
            .child(self.render_search_hits_scroll(cx))
            .into_any_element()
    }

    /// The line under the filters: progress, the match count, or an invalid filter.
    fn search_summary_text(&self, cx: &Context<'_, Self>) -> String {
        match &self.search.results {
            None if self.search.inputs.query.read(cx).value().trim().is_empty() => {
                String::from(tr!("app.search_panel.enter_a_search_term"))
            }
            None => String::from(tr!("app.search_panel.searching")),
            Some(Err(error)) => error.clone(),
            Some(Ok(result)) if self.search.inputs.in_progress => match result.hits.len() {
                0 => String::from(tr!("app.search_panel.searching")),
                count => tr_n!("app.search_panel.searching_matches_so_far", count),
            },
            Some(Ok(result)) => finished_summary(result),
        }
    }

    fn render_search_options(&self, cx: &Context<'_, Self>) -> Div {
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .child(
                Button::new("search-replace-toggle")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Replace)
                    .tooltip(tr!("app.shared.show_or_hide_replace"))
                    .selected(self.search.prefs.replace_mode)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_project_search_replace_mode(window, cx);
                    })),
            )
            .children(
                [
                    (
                        "search-case-toggle",
                        LucideIcon::CaseSensitive,
                        SearchToggle::MatchCase,
                        self.search.prefs.options.case_sensitive,
                    ),
                    (
                        "search-whole-word-toggle",
                        LucideIcon::WholeWord,
                        SearchToggle::WholeWord,
                        self.search.prefs.options.whole_word,
                    ),
                    (
                        "search-regex-toggle",
                        LucideIcon::Regex,
                        SearchToggle::Regex,
                        self.search.prefs.options.regex,
                    ),
                ]
                .map(|(id, icon, toggle, selected)| {
                    Button::new(id)
                        .ghost()
                        .xsmall()
                        .icon(icon)
                        .tooltip(toggle.tooltip())
                        .selected(selected)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle_project_search_option(toggle, window, cx);
                        }))
                }),
            )
            .child(
                Button::new("search-gitignore-toggle")
                    .ghost()
                    .xsmall()
                    .icon(Icon::default().path("sidebar/source-control.svg").xsmall())
                    .tooltip(if self.search.prefs.respect_gitignore {
                        tr!("app.search_panel.gitignore_is_on_click_to_show")
                    } else {
                        tr!("app.search_panel.gitignore_is_off_click_to_hide")
                    })
                    .selected(self.search.prefs.respect_gitignore)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_search_gitignore(window, cx);
                    })),
            )
    }

    fn render_search_replace_row(&self, cx: &Context<'_, Self>) -> Div {
        let no_matches = match &self.search.results {
            Some(Ok(result)) => result.hits.is_empty(),
            _ => true,
        };
        let busy = self.search.inputs.replace_in_progress
            || self.search.inputs.in_progress
            || self.search.pending_replace.is_some();

        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(Input::new(&self.search.inputs.replacement)),
            )
            .child(
                Button::new("project-replace-all")
                    .label(tr!("app.shared.replace_all"))
                    .disabled(no_matches || busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.request_project_replace_all(cx);
                    })),
            )
    }

    fn render_project_replace_confirm(&self, cx: &Context<'_, Self>) -> Option<Div> {
        let _replacement = self.search.pending_replace.as_ref()?;
        let theme = cx.theme();
        let (files, matches, truncated) = match &self.search.results {
            Some(Ok(result)) => {
                let mut paths = result
                    .hits
                    .iter()
                    .map(|hit| hit.full_path.as_path())
                    .collect::<Vec<_>>();
                paths.sort_unstable();
                paths.dedup();
                (paths.len(), result.hits.len(), result.truncated)
            }
            _ => (0, 0, false),
        };
        let prompt = if truncated {
            tr!(
                "app.search_panel.replace_all_matches_for_this_search",
                matches,
                files
            )
        } else {
            tr!(
                "app.search_panel.replace_matches_across_files",
                matches,
                files
            )
        };

        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded_md()
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.danger)
                .child(div().text_xs().text_color(theme.foreground).child(prompt))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            div()
                                .id("project-confirm-replace")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .bg(theme.danger)
                                .text_xs()
                                .text_color(theme.danger_foreground)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_project_replace_all(window, cx);
                                }))
                                .child(tr!("app.shared.replace_all")),
                        )
                        .child(
                            div()
                                .id("project-cancel-replace")
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.search.pending_replace = None;
                                    cx.notify();
                                }))
                                .child(tr!("common.cancel")),
                        ),
                ),
        )
    }

    /// Files the last Replace All could not change, with the reason; click a row to open it.
    fn render_project_replace_failures(&self, cx: &Context<'_, Self>) -> Option<Div> {
        let failures = self.search.replace_failures.as_ref()?;
        let root = &self.explorer.tree.as_ref()?.root_path;
        if failures.files.is_empty() || &failures.root != root {
            return None;
        }
        let theme = cx.theme();
        let mut rows = div()
            .id("project-replace-failure-rows")
            .flex()
            .flex_col()
            .max_h(px(140.))
            .overflow_y_scroll();
        for (index, failure) in failures.files.iter().enumerate() {
            let path = failure.full_path.clone();
            let label = self
                .config
                .file_display
                .format_path(&failure.relative_path)
                .to_owned();
            rows = rows.child(
                div()
                    .id(("project-replace-failure", index))
                    .flex()
                    .gap_1()
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.sidebar_accent))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_file_at_location(path.clone(), 1, 1, window, cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .min_w(px(0.))
                            .flex_1()
                            .truncate()
                            .text_color(theme.foreground)
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(theme.muted_foreground)
                            .child(failure.reason.to_string()),
                    ),
            );
        }

        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_md()
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.danger)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.foreground)
                                .child(failures.heading()),
                        )
                        .child(
                            Button::new("project-replace-failures-dismiss")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .tooltip(tr!("common.dismiss"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.search.replace_failures = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(rows),
        )
    }

    fn render_search_filter(
        label: &'static str,
        input: &Entity<InputState>,
        cx: &Context<'_, Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(label),
            )
            .child(Input::new(input))
    }

    fn render_search_hits_scroll(&self, cx: &Context<'_, Self>) -> Div {
        let mut inner = div()
            .id("project-search-scroll")
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .gap_1();

        if let Some(Ok(result)) = &self.search.results {
            for (idx, hit) in result.hits.iter().enumerate() {
                inner = inner.child(self.render_search_hit_row(idx, hit, cx));
            }
        }

        div().flex_1().min_h(px(0.0)).w_full().child(inner)
    }

    fn render_search_hit_row(
        &self,
        index: usize,
        hit: &TextSearchHit,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let selected = self.search.selected_hit == Some(index);
        let sidebar_surface = if selected {
            theme.sidebar_accent
        } else {
            theme.sidebar
        };
        let hover_surface = theme.sidebar_accent;
        let file_text = theme.foreground;
        let preview_text = theme.muted_foreground;

        let target_path = hit.full_path.clone();
        let line_number = hit.line_number;
        let column = hit.column;
        let file_path = self
            .config
            .file_display
            .format_path(&hit.relative_path)
            .to_owned();
        let preview = hit.line_preview.clone();
        let select_chars = u32::try_from(hit.match_chars).unwrap_or(u32::MAX);

        div()
            .id(("search-hit-row", index))
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .bg(sidebar_surface)
            .hover(move |s| s.bg(hover_surface))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.search.selected_hit = Some(index);
                this.open_file_at_location_selecting(
                    target_path.clone(),
                    line_number,
                    column,
                    select_chars,
                    window,
                    cx,
                );
                cx.notify();
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(file_text)
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.file_icon(
                        Some(&hit.full_path),
                        creso_core::LanguageId::from_path(&hit.full_path),
                        16.,
                        cx,
                    ))
                    .child(div().min_w(px(0.)).flex_1().truncate().child(file_path))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(preview_text)
                            .child(tr!("app.search_panel.line", line_number)),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(preview_text)
                    .overflow_hidden()
                    .child(preview),
            )
    }
}

#[cfg(test)]
mod tests {
    use creso_projects::{TextSearchHit, TextSearchResult};

    use super::finished_summary;

    #[test]
    fn the_summary_says_when_files_could_not_be_read() {
        let mut result = TextSearchResult::default();
        assert_eq!(finished_summary(&result), "No matches");
        result.unreadable = 1;
        assert_eq!(
            finished_summary(&result),
            "No matches · 1 file or folder could not be read"
        );
        let hit = TextSearchHit {
            full_path: "/p/a.rs".into(),
            relative_path: String::from("a.rs"),
            line_number: 1,
            column: 1,
            match_chars: 1,
            line_preview: String::from("a"),
        };
        result.hits = vec![hit.clone(), hit];
        result.unreadable = 3;
        assert_eq!(
            finished_summary(&result),
            "2 matches · 3 files or folders could not be read"
        );
        result.truncated = true;
        assert_eq!(
            finished_summary(&result),
            "2+ matches (limit reached) · 3 files or folders could not be read"
        );
    }
}
