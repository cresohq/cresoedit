//! Sidebar panel for project-wide full-text search (`Cmd+Shift+F`).

use creso_projects::TextSearchHit;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState, MoveDown, MoveUp};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, IconName, Selectable, Sizable};
use gpui_kit::{
    AnyElement, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::actions::PROJECT_SEARCH_CONTEXT;
use crate::workspace::CresoWorkspace;

impl CresoWorkspace {
    pub(crate) fn render_search_panel(&self, cx: &Context<'_, Self>) -> AnyElement {
        let theme = cx.theme();
        let muted_color = theme.muted_foreground;

        if self.project_tree.is_none() {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(muted_color)
                        .child("Open a project with ⌘⇧O or drag in a folder to search its files."),
                )
                .into_any_element();
        }

        let summary_text = match &self.search_results {
            None if self
                .project_search_inputs
                .query
                .read(cx)
                .value()
                .trim()
                .is_empty() =>
            {
                String::from("Enter a search term")
            }
            None => String::from("Searching…"),
            Some(Err(error)) => error.clone(),
            Some(Ok(result)) if self.project_search_inputs.in_progress => match result.hits.len() {
                0 => String::from("Searching…"),
                1 => String::from("Searching… (1 match so far)"),
                count => format!("Searching… ({count} matches so far)"),
            },
            Some(Ok(result)) => match result.hits.len() {
                count if result.truncated => format!("{count}+ matches (limit reached)"),
                0 => String::from("No matches"),
                1 => String::from("1 match"),
                count => format!("{count} matches"),
            },
        };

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
                            .child("PROJECT SEARCH (⌘⇧F)"),
                    )
                    .child(self.render_search_options(cx)),
            )
            .child(Input::new(&self.project_search_inputs.query));

        if self.search_prefs.replace_mode {
            panel = panel.child(self.render_search_replace_row(cx));
        }

        panel = panel
            .child(Self::render_search_filter(
                "Files to include",
                &self.project_search_inputs.include,
                cx,
            ))
            .child(Self::render_search_filter(
                "Files to exclude",
                &self.project_search_inputs.exclude,
                cx,
            ))
            .child(div().text_xs().text_color(muted_color).child(summary_text));

        if let Some(confirm) = self.render_project_replace_confirm(cx) {
            panel = panel.child(confirm);
        }

        panel
            .child(self.render_search_hits_scroll(cx))
            .into_any_element()
    }

    fn render_search_options(&self, cx: &Context<'_, Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Button::new("search-replace-toggle")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Replace)
                    .tooltip("Show or hide Replace")
                    .selected(self.search_prefs.replace_mode)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_project_search_replace_mode(window, cx);
                    })),
            )
            .child(
                Button::new("search-case-toggle")
                    .ghost()
                    .xsmall()
                    .icon(IconName::CaseSensitive)
                    .tooltip("Match case")
                    .selected(self.search_prefs.case_sensitive)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_search_case_sensitivity(window, cx);
                    })),
            )
            .child(
                Button::new("search-gitignore-toggle")
                    .ghost()
                    .xsmall()
                    .icon(Icon::default().path("sidebar/source-control.svg").xsmall())
                    .tooltip(if self.search_prefs.respect_gitignore {
                        ".gitignore is on. Click to show ignored files."
                    } else {
                        ".gitignore is off. Click to hide ignored files."
                    })
                    .selected(self.search_prefs.respect_gitignore)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_search_gitignore(window, cx);
                    })),
            )
    }

    fn render_search_replace_row(&self, cx: &Context<'_, Self>) -> Div {
        let no_matches = match &self.search_results {
            Some(Ok(result)) => result.hits.is_empty(),
            _ => true,
        };
        let busy = self.project_search_inputs.replace_in_progress
            || self.project_search_inputs.in_progress
            || self.pending_project_replace.is_some();

        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(Input::new(&self.project_search_inputs.replacement)),
            )
            .child(
                Button::new("project-replace-all")
                    .label("Replace All")
                    .disabled(no_matches || busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.request_project_replace_all(cx);
                    })),
            )
    }

    fn render_project_replace_confirm(&self, cx: &Context<'_, Self>) -> Option<Div> {
        let _replacement = self.pending_project_replace.as_ref()?;
        let theme = cx.theme();
        let (files, matches, truncated) = match &self.search_results {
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
            format!("Replace all matches for this search? ({matches}+ shown across {files}+ files)")
        } else {
            format!("Replace {matches} matches across {files} files?")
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
                                .child("Replace All"),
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
                                    this.pending_project_replace = None;
                                    cx.notify();
                                }))
                                .child("Cancel"),
                        ),
                ),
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

        if let Some(Ok(result)) = &self.search_results {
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
        let selected = self.selected_search_hit == Some(index);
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
        let select_chars = u32::try_from(
            self.project_search_inputs
                .query
                .read(cx)
                .value()
                .chars()
                .count(),
        )
        .unwrap_or(u32::MAX);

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
                this.selected_search_hit = Some(index);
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
                            .child(format!("Line {line_number}")),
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
