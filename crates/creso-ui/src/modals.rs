//! Floating native GPUI modals:
//! - Spotlight-style centered Quick Open (`Cmd+T` / `Cmd+P`) with open-tab switching when empty
//! - Native Settings modal (`Cmd+,` / macOS menu bar → Settings…)
//! - Git Branch Switcher (`Cmd+Shift+B`)

use std::path::{Path, PathBuf};

use std::ops::Range;

use creso_core::{Document, DocumentId, LanguageId};
use creso_projects::{QuickOpenMatch, fuzzy_search_files};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::color_picker::ColorPickerState;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, IconName, Sizable};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, FocusHandle, InteractiveElement,
    IntoElement, MouseButton, ParentElement, ScrollHandle, Stateful, StatefulInteractiveElement,
    Styled, Subscription, Window, div, prelude::FluentBuilder as _, px, rgba,
};

use crate::actions::MODAL_LIST_CONTEXT;
use crate::command_palette::{PaletteCommand, matching_commands};
use crate::onboarding::OnboardingStep;
use crate::settings_modal::SettingsModalState;
use crate::workspace::CresoWorkspace;

mod branches;
pub(crate) mod git_dialog;
pub(crate) mod shell;

pub(crate) use branches::{BranchCreation, BranchPickerMode};
pub(crate) use git_dialog::GitDialogState;
pub(crate) use shell::modal_card;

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
    /// Workspace command matched in `>` mode.
    Command(&'static PaletteCommand),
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

/// Active overlay modal shown on top of the workspace.
pub(crate) enum ActiveModal {
    /// Spotlight-style centered fuzzy file finder & open-tab switcher (`Cmd+T` / `Cmd+P`).
    QuickOpen {
        input: Entity<InputState>,
        selected_index: usize,
        scroll: ScrollHandle,
        _subscription: Subscription,
    },
    /// Git branch switcher & branch creator (`Cmd+Shift+B`).
    BranchSwitcher {
        input: Entity<InputState>,
        selected_index: usize,
        scroll: ScrollHandle,
        mode: BranchPickerMode,
        repo_root: PathBuf,
        _subscription: Subscription,
    },
    /// Name a new branch based on HEAD, a branch, or a commit.
    CreateBranch(BranchCreation),
    /// Rename an active agent chat tab.
    RenameAgentChat {
        local_id: creso_agents::LocalSessionId,
        input: Entity<InputState>,
        _subscription: Subscription,
    },
    /// Pick or create a Git author profile for the current repository.
    GitProfilePicker {
        label_input: Entity<InputState>,
        name_input: Entity<InputState>,
        email_input: Entity<InputState>,
    },
    ThemePicker {
        scroll: gpui_kit::ScrollHandle,
        input: Entity<InputState>,
        selected: Option<String>,
        _subscription: Subscription,
    },
    /// Color picker for a color literal under the cursor / status-bar chip.
    ColorPicker {
        doc_id: DocumentId,
        range: Range<usize>,
        original_literal: String,
        document_revision: u64,
        picker: Entity<ColorPickerState>,
        _subscription: Subscription,
    },
    /// Native Settings UI (`Cmd+,` / macOS menu bar → Settings…).
    Settings(SettingsModalState),
    /// Cursor / VS Code-style Git error or confirmation dialog.
    GitDialog(GitDialogState),
    /// First-run setup wizard (welcome → theme → project → agents → features).
    Onboarding {
        step: OnboardingStep,
        theme_scroll: ScrollHandle,
        focus_handle: FocusHandle,
    },
    /// Disambiguation picker when Go-to-Definition finds multiple equally ranked targets.
    DefinitionPicker {
        symbol: String,
        targets: Vec<creso_projects::DefinitionTarget>,
        selected_index: usize,
        scroll: ScrollHandle,
        focus_handle: FocusHandle,
    },
}

/// Builds the canonical full-window modal backdrop shared by every floating overlay in CresoEdit.
///
/// Guarantees `.occlude()`, vertical/horizontal centering, plus scroll-wheel and mouse-down
/// propagation blocking so hovering or scrolling anywhere inside an overlay can never bleed
/// through to background editors or sidebars.
pub(crate) fn modal_backdrop(
    id: impl Into<ElementId>,
    on_dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x0000_0088))
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_click(on_dismiss)
}

impl CresoWorkspace {
    /// Builds the ordered list of items shown in the Quick Open (`Cmd+T`) palette for `query`.
    ///
    /// When `query` is empty and at least one tab is open, returns open tabs in MRU order with
    /// the previously focused tab first (and the currently active tab at the end) so `Cmd+T` →
    /// `Enter` switches tabs immediately.
    pub(crate) fn quick_open_items(&self, query: &str) -> Vec<QuickOpenItem> {
        if let Some(commands) = matching_commands(query) {
            return commands
                .map(QuickOpenItem::Command)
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
                    .map_or(1, |doc| doc.text().lines().count().max(1));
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
            crate::quick_open_query::QuickOpenMode::File {
                query: file_query,
                line,
                column,
            } => self.quick_open_file_items(active_id, file_query, line, column),
        }
    }

    fn quick_open_file_items(
        &self,
        active_id: Option<DocumentId>,
        file_query: &str,
        line: Option<usize>,
        column: Option<usize>,
    ) -> Vec<QuickOpenItem> {
        let project_root = self
            .project_tree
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

        if self.project_tree.is_some() {
            return fuzzy_search_files(&self.quick_open_files, file_query, QUICK_OPEN_LIMIT)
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

    pub(crate) fn render_active_modal(&self, cx: &Context<'_, Self>) -> Option<AnyElement> {
        let modal = self.active_modal.as_ref()?;

        match modal {
            ActiveModal::ColorPicker { doc_id, picker, .. } => {
                Some(Self::render_color_picker_modal(*doc_id, picker, cx))
            }
            ActiveModal::QuickOpen {
                input,
                selected_index,
                scroll,
                ..
            } => {
                let card = self
                    .render_spotlight_quick_open_card(input, *selected_index, scroll, cx)
                    .into_any_element();
                Some(Self::wrap_modal_backdrop(card, cx))
            }
            ActiveModal::BranchSwitcher {
                input,
                selected_index,
                scroll,
                mode,
                repo_root,
                ..
            } => {
                let card = self
                    .render_branch_switcher_card(
                        input,
                        *selected_index,
                        scroll,
                        mode,
                        repo_root,
                        cx,
                    )
                    .into_any_element();
                Some(Self::wrap_modal_backdrop(card, cx))
            }
            ActiveModal::CreateBranch(form) => {
                let card = self.render_create_branch_card(form, cx).into_any_element();
                Some(Self::wrap_modal_backdrop(card, cx))
            }
            ActiveModal::RenameAgentChat { input, .. } => {
                let card = Self::render_rename_agent_chat_card(input, cx).into_any_element();
                Some(Self::wrap_modal_backdrop(card, cx))
            }
            ActiveModal::GitProfilePicker {
                label_input,
                name_input,
                email_input,
            } => {
                let card = self
                    .render_git_profile_picker_card(label_input, name_input, email_input, cx)
                    .into_any_element();
                Some(Self::wrap_modal_backdrop(card, cx))
            }
            ActiveModal::ThemePicker {
                input,
                selected,
                scroll,
                ..
            } => {
                let card = Self::render_theme_picker(input, selected.as_deref(), scroll, cx)
                    .into_any_element();
                Some(Self::wrap_modal_backdrop(card, cx))
            }
            ActiveModal::Settings(settings) => {
                let card = self.render_settings_card(settings, cx).into_any_element();
                Some(Self::wrap_modal_backdrop(card, cx))
            }
            ActiveModal::GitDialog(dialog) => {
                let card = Self::render_git_dialog_card(dialog, cx).into_any_element();
                Some(Self::wrap_modal_backdrop(card, cx))
            }
            ActiveModal::Onboarding { .. } => {
                let card = self.render_onboarding_modal(cx);
                Some(Self::wrap_modal_backdrop(card, cx))
            }
            ActiveModal::DefinitionPicker {
                symbol,
                targets,
                selected_index,
                scroll,
                focus_handle,
            } => {
                let card = Self::render_definition_picker_card(
                    symbol,
                    targets,
                    *selected_index,
                    scroll,
                    focus_handle,
                    cx,
                )
                .into_any_element();
                Some(Self::wrap_modal_backdrop(card, cx))
            }
        }
    }

    fn wrap_modal_backdrop(card: AnyElement, cx: &Context<'_, Self>) -> AnyElement {
        modal_backdrop(
            "modal-backdrop",
            cx.listener(|this, _, window, cx| {
                this.dismiss_modal(window, cx);
            }),
        )
        .key_context(MODAL_LIST_CONTEXT)
        .child(card)
        .into_any_element()
    }

    fn render_quick_open_list(
        &self,
        items: &[QuickOpenItem],
        command_mode: bool,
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

        if items.is_empty() {
            let empty_msg = if command_mode {
                "No matching commands."
            } else if self.project_tree.is_none() {
                "Drag a folder into the window or press ⌘⇧O to open a project."
            } else {
                "No matching files in the repository."
            };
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
        }
        list
    }

    fn render_spotlight_quick_open_card(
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
        let items = self.quick_open_items(&query);
        let command_mode = query.trim_start().starts_with('>');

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
            .child(self.render_quick_open_list(&items, command_mode, selected_index, scroll, cx))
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
                this.active_diff = None;
                if let Some(target_line) = line {
                    this.open_file_at_location(
                        full_path.clone(),
                        target_line,
                        column.unwrap_or(1),
                        window,
                        cx,
                    );
                } else {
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

    fn render_rename_agent_chat_card(
        input: &Entity<InputState>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let can_submit = !input.read(cx).value().trim().is_empty();

        div()
            .id("rename-agent-chat-card")
            .flex()
            .flex_col()
            .w(px(420.0))
            .gap_3()
            .p_3()
            .rounded_lg()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child("Rename Chat"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Choose a name that stays even if the agent suggests another title."),
            )
            .child(Input::new(input))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-rename-agent-chat")
                            .small()
                            .ghost()
                            .label("Cancel")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.dismiss_modal(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("submit-rename-agent-chat")
                            .small()
                            .primary()
                            .label("Rename")
                            .disabled(!can_submit)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit_rename_agent_chat(window, cx);
                            })),
                    ),
            )
    }

    fn render_git_profile_picker_card(
        &self,
        label_input: &Entity<InputState>,
        name_input: &Entity<InputState>,
        email_input: &Entity<InputState>,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let surface = theme.popover;
        let border_color = theme.border;
        let body_text = theme.popover_foreground;
        let muted_text = theme.muted_foreground;
        let cta_surface = theme.primary;
        let cta_text = theme.primary_foreground;

        let current_identity = self.git_identity.as_ref().map_or_else(
            || String::from("No identity"),
            creso_git::GitIdentity::display_label,
        );

        div()
            .id("git-profile-picker-card")
            .flex()
            .flex_col()
            .w(px(520.0))
            .bg(surface)
            .text_color(body_text)
            .border_1()
            .border_color(border_color)
            .rounded_lg()
            .p_3()
            .gap_2()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_xs()
                    .text_color(muted_text)
                    .child("GIT PROFILE (per repository)"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(body_text)
                    .child(format!("Current: {current_identity}")),
            )
            .child(self.render_git_profile_list(cx))
            .child(div().text_xs().text_color(muted_text).child("Add profile"))
            .child(Input::new(label_input))
            .child(Input::new(name_input))
            .child(Input::new(email_input))
            .child(
                div()
                    .id("git-profile-add-apply")
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(cta_surface)
                    .text_xs()
                    .text_color(cta_text)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        let (label, name, email) = if let Some(ActiveModal::GitProfilePicker {
                            label_input,
                            name_input,
                            email_input,
                        }) = &this.active_modal
                        {
                            (
                                label_input.read(cx).value().to_string(),
                                name_input.read(cx).value().to_string(),
                                email_input.read(cx).value().to_string(),
                            )
                        } else {
                            return;
                        };
                        this.dismiss_modal(window, cx);
                        this.add_git_profile(&label, &name, &email, true, window, cx);
                    }))
                    .child("Save & Apply"),
            )
    }

    fn render_git_profile_list(&self, cx: &Context<'_, Self>) -> impl IntoElement {
        let theme = cx.theme();
        let surface = theme.popover;
        let body_text = theme.popover_foreground;
        let muted_text = theme.muted_foreground;
        let hover = theme.sidebar_accent;
        let danger = theme.danger;
        let active_id = self.git_repo.as_ref().and_then(|repo| {
            self.config
                .git_profile_bindings
                .get(&repo.root().to_string_lossy().to_string())
                .cloned()
        });

        let mut list = div()
            .id("git-profile-list")
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(280.0))
            .overflow_y_scroll();
        if self.config.git_profiles.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .py_2()
                    .text_xs()
                    .text_color(muted_text)
                    .child("No saved profiles yet. Add one below."),
            );
        } else {
            for (idx, profile) in self.config.git_profiles.iter().enumerate() {
                let id = profile.id.clone();
                let id_delete = profile.id.clone();
                let is_active = active_id.as_deref() == Some(profile.id.as_str());
                let title = format!("{} — {} <{}>", profile.label, profile.name, profile.email);
                list = list.child(
                    div()
                        .id(("git-profile-row", idx))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .py_1p5()
                        .rounded_md()
                        .bg(if is_active { hover } else { surface })
                        .hover(move |s| s.bg(hover))
                        .child(
                            div()
                                .id(("git-profile-apply", idx))
                                .flex_1()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.dismiss_modal(window, cx);
                                    this.apply_git_profile(&id, window, cx);
                                }))
                                .child(div().text_xs().text_color(body_text).child(if is_active {
                                    format!("● {title}")
                                } else {
                                    title
                                })),
                        )
                        .child(
                            div()
                                .id(("git-profile-delete", idx))
                                .px_1()
                                .text_xs()
                                .text_color(danger)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_git_profile(&id_delete, cx);
                                }))
                                .child("×"),
                        ),
                );
            }
        }
        list
    }
}
