use std::path::{Path, PathBuf};

use creso_core::{Document, DocumentId, LanguageId};
use creso_projects::{QuickOpenMatch, fuzzy_search_files};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, ParentElement, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::command_palette::{PaletteCommand, matching_commands};
use crate::workspace::CresoWorkspace;

/// Maximum number of results displayed in the Spotlight Quick Open palette.
pub(crate) const QUICK_OPEN_LIMIT: usize = 14;

/// A single entry displayed in the Quick Open palette (`Cmd+T`).
pub(crate) enum QuickOpenItem {
    /// Currently open editor tab (shown immediately when the search box is empty).
    OpenTab(QuickOpenTab),
    /// File matched from the active project index, optionally with a `:line[:col]` suffix.
    ProjectFile {
        matched: QuickOpenMatch,
        line: Option<usize>,
        column: Option<usize>,
    },
    /// Jump to a 1-based line/column in the currently active editor (`:42` or `:42:10`).
    GoToLine {
        line: usize,
        column: usize,
        max_lines: usize,
    },
    /// Symbol in the current file (`@symbol`) or across the project (`#symbol`).
    Symbol {
        symbol: creso_projects::SymbolDef,
        in_current_file: bool,
    },
    /// TODO Explorer marker (`!`, `!todo login`).
    Marker(creso_projects::MarkerHit),
    /// Workspace command matched in `>` mode.
    Command(&'static PaletteCommand),
    /// Environment switch or action (`>Environment`).
    Environment {
        label: String,
        choice: crate::environments::EnvironmentChoice,
    },
    /// Workspace profile switch (`>Workspace Profile`).
    Profile {
        label: String,
        choice: crate::workspace_profiles::ProfileChoice,
    },
    /// Command contributed by an enabled add-on.
    AddonCommand {
        addon_id: String,
        command: String,
        label: String,
    },
}

pub(crate) struct QuickOpenTab {
    pub(crate) doc_id: DocumentId,
    name: String,
    parent_dir: String,
    path: Option<PathBuf>,
    language: LanguageId,
    is_active: bool,
    is_dirty: bool,
}

impl CresoWorkspace {
    /// Builds the ordered list of items shown in the Quick Open (`Cmd+T`) palette for `query`.
    ///
    /// When `query` is empty and at least one tab is open, returns open tabs in MRU order with
    /// the previously focused tab first (and the currently active tab at the end) so `Cmd+T` →
    /// `Enter` switches tabs immediately.
    pub(crate) fn quick_open_items(&self, query: &str, cx: &App) -> Vec<QuickOpenItem> {
        if let Some(commands) = matching_commands(query, &self.config) {
            return commands
                .map(QuickOpenItem::Command)
                .chain(self.environment_quick_open_items(query, cx))
                .chain(
                    crate::workspace_profiles::quick_open_items(self, query, cx)
                        .into_iter()
                        .map(|(label, choice)| QuickOpenItem::Profile { label, choice }),
                )
                .chain(self.matching_addon_commands(query).into_iter().map(
                    |(addon_id, command, label)| QuickOpenItem::AddonCommand {
                        addon_id,
                        command,
                        label,
                    },
                ))
                .collect();
        }

        let trimmed = query.trim();
        let active_id = self.active_focused_doc_id();

        match crate::quick_open_query::parse_quick_open_mode(trimmed) {
            crate::quick_open_query::QuickOpenMode::GoToLine { line, column } => {
                let max_lines = active_id
                    .and_then(|id| self.tabs.document(id))
                    .map_or(1, |doc| doc.line_count().max(1));
                let target_line = line.unwrap_or(1).clamp(1, max_lines);
                vec![QuickOpenItem::GoToLine {
                    line: target_line,
                    column: column.unwrap_or(1),
                    max_lines,
                }]
            }
            crate::quick_open_query::QuickOpenMode::FileSymbols(filter) => self
                .active_document_symbols(Some(filter))
                .into_iter()
                .map(|symbol| QuickOpenItem::Symbol {
                    symbol,
                    in_current_file: true,
                })
                .collect(),
            crate::quick_open_query::QuickOpenMode::ProjectSymbols(filter) => {
                if !self.config.symbol_navigation {
                    return Vec::new();
                }
                self.symbols.index.read().map_or_default(|index| {
                    index
                        .search_symbols(filter, QUICK_OPEN_LIMIT)
                        .into_iter()
                        .cloned()
                        .map(|symbol| QuickOpenItem::Symbol {
                            symbol,
                            in_current_file: false,
                        })
                        .collect()
                })
            }
            crate::quick_open_query::QuickOpenMode::Markers(filter) => {
                crate::todo_explorer::quick_open_hits(self, filter)
                    .into_iter()
                    .map(QuickOpenItem::Marker)
                    .collect()
            }
            crate::quick_open_query::QuickOpenMode::File {
                query: file_query,
                line,
                column,
            } => self.quick_open_file_items(active_id, file_query, line, column),
        }
    }

    /// `Environment: …` entries of the active project (only read in `>` mode).
    fn environment_quick_open_items(&self, query: &str, cx: &App) -> Vec<QuickOpenItem> {
        let Some(project) = crate::environments::active_root(self)
            .and_then(|root| crate::environments::project(cx, &root))
        else {
            return Vec::new();
        };
        let filter = query.trim_start().trim_start_matches('>');
        crate::environments::quick_open_entries(&project.set, filter)
            .into_iter()
            .map(|(label, choice)| QuickOpenItem::Environment { label, choice })
            .collect()
    }

    fn quick_open_file_items(
        &self,
        active_id: Option<DocumentId>,
        file_query: &str,
        line: Option<usize>,
        column: Option<usize>,
    ) -> Vec<QuickOpenItem> {
        let project_root = self
            .explorer
            .tree
            .as_ref()
            .map(|idx| idx.root_path.as_path());

        let build_tab_item = |doc: &Document| {
            let parent_dir = doc.path().map_or_else(
                || String::from("Untitled"),
                |path| {
                    let display = project_root
                        .and_then(|root| path.strip_prefix(root).ok())
                        .unwrap_or(path);
                    display
                        .parent()
                        .and_then(Path::to_str)
                        .filter(|p| !p.is_empty())
                        .unwrap_or("")
                        .to_owned()
                },
            );
            QuickOpenItem::OpenTab(QuickOpenTab {
                doc_id: doc.id(),
                name: doc.display_name(),
                parent_dir,
                path: doc.path().map(Path::to_path_buf),
                language: doc.language(),
                is_active: active_id == Some(doc.id()),
                is_dirty: self.show_dirty_indicator(doc),
            })
        };

        if file_query.is_empty() && line.is_none() {
            let recent = self.tabs.recent_documents();
            if !recent.is_empty() {
                let mut others = Vec::with_capacity(recent.len());
                let mut current = None;
                for doc in recent {
                    if active_id == Some(doc.id()) {
                        current = Some(build_tab_item(doc));
                    } else {
                        others.push(build_tab_item(doc));
                    }
                }
                if let Some(active_item) = current {
                    others.push(active_item);
                }
                others.truncate(QUICK_OPEN_LIMIT);
                return others;
            }
        }

        if self.explorer.tree.is_some() {
            return fuzzy_search_files(
                &self.explorer.quick_open_files,
                file_query,
                QUICK_OPEN_LIMIT,
            )
            .into_iter()
            .map(|matched| QuickOpenItem::ProjectFile {
                matched,
                line,
                column,
            })
            .collect();
        }

        let needle = file_query.to_ascii_lowercase();
        self.tabs
            .recent_documents()
            .into_iter()
            .filter(|doc| {
                needle.is_empty()
                    || doc.display_name().to_ascii_lowercase().contains(&needle)
                    || doc
                        .path()
                        .and_then(Path::to_str)
                        .is_some_and(|p| p.to_ascii_lowercase().contains(&needle))
            })
            .take(QUICK_OPEN_LIMIT)
            .map(build_tab_item)
            .collect()
    }

    fn render_quick_open_list(
        &self,
        items: &[QuickOpenItem],
        query: &str,
        selected_index: usize,
        scroll: &ScrollHandle,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let muted_text = cx.theme().muted_foreground;
        let clamped_selected = if items.is_empty() {
            0
        } else {
            selected_index.min(items.len().saturating_sub(1))
        };

        let mut list = div()
            .id("quick-open-results")
            .track_scroll(scroll)
            .flex()
            .flex_col()
            .max_h(px(380.0))
            .overflow_y_scroll()
            .gap_0p5();

        let command_mode = query.trim_start().starts_with('>');
        let marker_filter = crate::todo_explorer::is_marker_query(query)
            .then(|| query.trim_start().trim_start_matches('!'));
        let marker_note =
            marker_filter.and_then(|raw| crate::todo_explorer::list_note(self, raw, items.len()));
        if items.is_empty() {
            let empty_msg = marker_note.map_or_else(
                || {
                    if command_mode {
                        SharedString::from("No matching commands.")
                    } else if self.explorer.tree.is_none() {
                        crate::actions::shortcut_text(
                            "Drag a folder into the window or press {open_folder} to open a project.",
                        )
                    } else {
                        SharedString::from("No matching files in the repository.")
                    }
                },
                SharedString::from,
            );
            list = list.child(
                div()
                    .px_3()
                    .py_4()
                    .text_xs()
                    .text_color(muted_text)
                    .child(empty_msg),
            );
        } else {
            for (idx, item) in items.iter().enumerate() {
                list = list.child(self.render_quick_open_item_row(
                    idx,
                    item,
                    idx == clamped_selected,
                    cx,
                ));
            }
            if let Some(note) = marker_note {
                list = list.child(crate::todo_explorer::note_row(note, cx));
            }
        }
        list
    }

    pub(super) fn render_spotlight_quick_open_card(
        &self,
        input: &Entity<InputState>,
        selected_index: usize,
        scroll: &ScrollHandle,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let surface = theme.popover;
        let border_color = theme.border;
        let body_text = theme.popover_foreground;

        let query = input.read(cx).value().to_string();
        let items = self.quick_open_items(&query, cx);

        div()
            .id("quick-open-card")
            .flex()
            .flex_col()
            .w(px(820.0))
            .bg(surface)
            .text_color(body_text)
            .border_1()
            .border_color(border_color)
            .rounded_xl()
            .shadow_xl()
            .p_3()
            .gap_2p5()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .bg(theme.sidebar)
                    .border_1()
                    .border_color(border_color)
                    .child(Icon::new(IconName::Search).small())
                    .child(div().flex_1().child(Input::new(input))),
            )
            .child(self.render_quick_open_list(&items, &query, selected_index, scroll, cx))
    }

    fn render_quick_open_item_row(
        &self,
        index: usize,
        item: &QuickOpenItem,
        is_selected: bool,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        match item {
            QuickOpenItem::OpenTab(tab) => self
                .render_quick_open_tab_row(index, tab, is_selected, cx)
                .into_any_element(),
            QuickOpenItem::ProjectFile {
                matched,
                line,
                column,
            } => self
                .render_quick_open_file_row(index, matched, *line, *column, is_selected, cx)
                .into_any_element(),
            QuickOpenItem::GoToLine {
                line,
                column,
                max_lines,
            } => Self::render_quick_open_go_to_line_row(
                index,
                *line,
                *column,
                *max_lines,
                is_selected,
                cx,
            )
            .into_any_element(),
            QuickOpenItem::Symbol {
                symbol,
                in_current_file,
            } => {
                Self::render_quick_open_symbol_row(index, symbol, *in_current_file, is_selected, cx)
                    .into_any_element()
            }
            QuickOpenItem::Marker(hit) => {
                crate::todo_explorer::marker_row(index, hit, is_selected, cx).into_any_element()
            }
            QuickOpenItem::Command(command) => {
                let command = *command;
                Self::render_quick_open_command_row(
                    index,
                    command.label,
                    is_selected,
                    cx,
                    move |ws, window, cx| {
                        command.run(ws, window, cx);
                    },
                )
                .into_any_element()
            }
            QuickOpenItem::Environment { label, choice } => {
                let choice = choice.clone();
                Self::render_quick_open_command_row(
                    index,
                    label,
                    is_selected,
                    cx,
                    move |ws, window, cx| {
                        ws.dismiss_modal(window, cx);
                        crate::environments::choose(ws, choice.clone(), window, cx);
                    },
                )
                .into_any_element()
            }
            QuickOpenItem::Profile { label, choice } => {
                let choice = choice.clone();
                Self::render_quick_open_command_row(
                    index,
                    label,
                    is_selected,
                    cx,
                    move |ws, window, cx| {
                        ws.dismiss_modal(window, cx);
                        crate::workspace_profiles::choose(ws, choice.clone(), window, cx);
                    },
                )
                .into_any_element()
            }
            QuickOpenItem::AddonCommand {
                addon_id,
                command,
                label,
            } => {
                let addon_id = addon_id.clone();
                let command = command.clone();
                Self::render_quick_open_command_row(
                    index,
                    label,
                    is_selected,
                    cx,
                    move |ws, window, cx| {
                        ws.run_addon_command(&addon_id, command.clone(), window, cx);
                    },
                )
                .into_any_element()
            }
        }
    }

    fn render_quick_open_command_row(
        index: usize,
        label: &str,
        is_selected: bool,
        cx: &Context<'_, Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<'_, Self>) + 'static,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let selected_surface = theme.sidebar_accent;

        div()
            .id(("quick-open-command-row", index))
            .px_3()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .bg(if is_selected {
                selected_surface
            } else {
                theme.popover
            })
            .text_color(if is_selected {
                theme.sidebar_accent_foreground
            } else {
                theme.popover_foreground
            })
            .text_sm()
            .hover(move |row| row.bg(selected_surface))
            .on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
            .child(label.to_owned())
    }

    fn render_quick_open_tab_row(
        &self,
        index: usize,
        tab: &QuickOpenTab,
        is_selected: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let selected_surface = theme.sidebar_accent;
        let selected_text = theme.sidebar_accent_foreground;
        let default_text = theme.popover_foreground;
        let muted_text = theme.muted_foreground;
        let active_badge = theme.primary;
        let dirty_dot = theme.warning;

        let doc_id = tab.doc_id;
        let lang_name = tab.language.display_name();

        div()
            .id(("quick-open-tab-row", index))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_3()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .bg(if is_selected {
                selected_surface
            } else {
                theme.popover
            })
            .text_color(if is_selected {
                selected_text
            } else {
                default_text
            })
            .hover(move |s| s.bg(selected_surface))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dismiss_modal(window, cx);
                crate::workspace::navigation::record_jump_origin(this, cx);
                this.activate_open_tab(doc_id, window, cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .overflow_hidden()
                    .child(self.file_icon(tab.path.as_deref(), tab.language, 16., cx))
                    .when(tab.is_dirty, |row| {
                        row.child(div().text_xs().text_color(dirty_dot).child("●"))
                    })
                    .child(
                        div()
                            .text_sm()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .child(tab.name.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_xs()
                            .text_color(muted_text)
                            .truncate()
                            .child(tab.parent_dir.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .when(tab.is_active, |row| {
                        row.child(div().text_xs().text_color(active_badge).child("Active"))
                    })
                    .child(div().text_xs().text_color(muted_text).child(lang_name)),
            )
    }

    fn render_quick_open_file_row(
        &self,
        index: usize,
        item: &QuickOpenMatch,
        line: Option<usize>,
        column: Option<usize>,
        is_selected: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let selected_surface = theme.sidebar_accent;
        let selected_text = theme.sidebar_accent_foreground;
        let default_text = theme.popover_foreground;
        let muted_text = theme.muted_foreground;

        let full_path = item.full_path.clone();
        let path_ref = Path::new(&item.relative_path);
        let file_name = path_ref
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&item.relative_path)
            .to_owned();
        let parent_dir = path_ref
            .parent()
            .and_then(Path::to_str)
            .filter(|p| !p.is_empty())
            .unwrap_or("")
            .to_owned();
        let lang_name = match (line, column) {
            (Some(l), Some(c)) => format!(":{l}:{c} · {}", item.language.display_name()),
            (Some(l), None) => format!(":{l} · {}", item.language.display_name()),
            (None, _) => item.language.display_name().to_owned(),
        };

        div()
            .id(("quick-open-row", index))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .px_3()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .bg(if is_selected {
                selected_surface
            } else {
                theme.popover
            })
            .text_color(if is_selected {
                selected_text
            } else {
                default_text
            })
            .hover(move |s| s.bg(selected_surface))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.dismiss_modal(window, cx);
                this.git.active_diff = None;
                if let Some(target_line) = line {
                    this.open_file_at_location(
                        full_path.clone(),
                        target_line,
                        column.unwrap_or(1),
                        window,
                        cx,
                    );
                } else {
                    crate::workspace::navigation::record_jump_origin(this, cx);
                    this.preview_file(full_path.clone(), true, None, window, cx);
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .overflow_hidden()
                    .child(self.file_icon(Some(path_ref), item.language, 16., cx))
                    .child(
                        div()
                            .text_sm()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .child(file_name),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_xs()
                            .text_color(muted_text)
                            .truncate()
                            .child(parent_dir),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(muted_text)
                    .child(lang_name),
            )
    }
}
