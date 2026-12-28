//! The composer's `@` menu: fuzzy search over the project's files and folders.
//!
//! Every input that offers the menu (the composer and an open queued- or sent-message edit) has
//! its own [`FileMenuView`]. The menu notifies only itself while the query changes, so typing
//! with the menu open does not render the panel's state again and leaves the cached timeline
//! alone. The menu reuses the Quick Open index the workspace already keeps: nothing runs until
//! an `@word` is typed, and the workspace is read only when that query changes.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use creso_agents::ContextAttachment;
use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::input::{
    Enter, Escape, IndentInline, InlineTokenError, InlineTokenSpan, MoveDown, MoveUp, TextareaState,
};
use creso_kit::component::{ActiveTheme, Icon, Sizable};
use creso_kit::{
    App, Context, Div, Entity, EntityId, Focusable, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Subscription,
    WeakEntity, Window, div, px,
};
use creso_projects::{MentionKind, MentionMatch, MentionSources, project_folders, rank_mentions};

use super::AgentPanelView;
use super::file_mention::{MentionQuery, mention_attachment};
use super::inline_attachments::{inline_token_for_attachment, next_inline_token_id};
use crate::actions::DismissModal;
use crate::workspace::CresoWorkspace;

/// Most entries the menu lists; it scrolls past the first few.
const FILE_MENU_LIMIT: usize = 50;

/// The `@` menu of one input.
pub(super) struct FileMenuView {
    input: WeakEntity<TextareaState>,
    panel: WeakEntity<AgentPanelView>,
    workspace: WeakEntity<CresoWorkspace>,
    query: Option<MentionQuery>,
    /// Start of the `@word` closed with Escape: that word stays plain text until its `@` goes.
    dismissed_at: Option<usize>,
    /// Project folders, derived from the file index when the menu opens or the index changes.
    folders: Vec<String>,
    /// Address and length of the file index `folders` came from.
    folders_from: (usize, usize),
    matches: Vec<MentionMatch>,
    selected: usize,
    scroll: ScrollHandle,
    _input_changes: Subscription,
    _input_blur: Subscription,
}

/// Open files (most recently used first), then recently closed ones.
fn recent_paths(workspace: &CresoWorkspace) -> Vec<PathBuf> {
    workspace
        .tabs
        .recent_documents()
        .into_iter()
        .filter_map(|doc| doc.path().map(Path::to_path_buf))
        .chain(
            workspace
                .tabs
                .recently_closed_paths()
                .map(Path::to_path_buf),
        )
        .collect()
}

/// The byte range of the `@word` at the caret, found without copying the draft.
fn mention_at_caret(input: &TextareaState) -> Option<Range<usize>> {
    MentionQuery::locate(
        input.text(),
        input.selected_range(),
        input.tokens().iter().map(InlineTokenSpan::range),
    )
}

impl FileMenuView {
    pub(super) fn new(
        input: &Entity<TextareaState>,
        panel: WeakEntity<AgentPanelView>,
        workspace: WeakEntity<CresoWorkspace>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        // The menu floats over the conversation, so it closes when the input loses focus.
        let focus = input.focus_handle(cx);
        Self {
            input: input.downgrade(),
            panel,
            workspace,
            query: None,
            dismissed_at: None,
            folders: Vec::new(),
            folders_from: (0, 0),
            matches: Vec::new(),
            selected: 0,
            scroll: ScrollHandle::default(),
            _input_changes: cx.observe(input, |menu, input, cx| menu.sync(&input, cx)),
            _input_blur: cx.on_blur(&focus, window, |menu, _, cx| menu.close(cx)),
        }
    }

    /// The matches while the menu shows.
    fn open_matches(&self) -> Option<&[MentionMatch]> {
        let query = self.query.as_ref()?;
        (self.dismissed_at != Some(query.range.start) && !self.matches.is_empty())
            .then_some(self.matches.as_slice())
    }

    /// Whether the menu shows (the panel draws it only then).
    pub(super) fn is_open(&self) -> bool {
        self.open_matches().is_some()
    }

    pub(super) fn close(&mut self, cx: &mut Context<'_, Self>) {
        if self.query.take().is_some() {
            self.folders = Vec::new();
            self.folders_from = (0, 0);
            self.matches = Vec::new();
            cx.notify();
        }
    }

    fn enabled(&self, cx: &App) -> bool {
        self.panel
            .upgrade()
            .is_some_and(|panel| panel.read(cx).state.config.file_mentions.opens_menu())
    }

    /// Runs on every notify of the input, including cursor blinks: it allocates nothing until
    /// the `@word` at the caret differs from the open query.
    fn sync(&mut self, input: &Entity<TextareaState>, cx: &mut Context<'_, Self>) {
        let enabled = self.enabled(cx);
        let state = input.read(cx);
        let located = enabled.then(|| mention_at_caret(state)).flatten();
        let Some(range) = located else {
            // The closed word stays closed while its `@` is still there.
            if self
                .dismissed_at
                .is_some_and(|start| state.text().get_char(start).ok() != Some('@'))
            {
                self.dismissed_at = None;
            }
            self.close(cx);
            return;
        };
        if self
            .query
            .as_ref()
            .is_some_and(|query| query.matches(state.text(), &range))
        {
            return;
        }
        let query = MentionQuery::new(state.text(), range);
        self.dismissed_at = self
            .dismissed_at
            .filter(|start| *start == query.range.start);
        self.matches = if self.dismissed_at.is_some() {
            Vec::new()
        } else {
            let Some(workspace) = self.workspace.upgrade() else {
                return;
            };
            let workspace = workspace.read(cx);
            let files = &workspace.explorer.quick_open_files;
            let index = (files.as_ptr().addr(), files.len());
            if self.query.is_none() || self.folders_from != index {
                self.folders = project_folders(files);
                self.folders_from = index;
            }
            let recent = recent_paths(workspace);
            let sources = MentionSources {
                root: workspace.explorer.root_path(),
                files,
                folders: &self.folders,
                recent: &recent,
            };
            rank_mentions(&sources, &query.text, FILE_MENU_LIMIT)
        };
        self.query = Some(query);
        self.selected = 0;
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<'_, Self>) -> bool {
        let Some(count) = self.open_matches().map(<[_]>::len) else {
            return false;
        };
        self.selected = self
            .selected
            .saturating_add_signed(delta)
            .min(count.saturating_sub(1));
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
        true
    }

    fn dismiss(&mut self, cx: &mut Context<'_, Self>) -> bool {
        if self.open_matches().is_none() {
            return false;
        }
        self.dismissed_at = self.query.as_ref().map(|query| query.range.start);
        cx.notify();
        true
    }

    /// Replaces the `@word` with the chip for the selected entry (or entry `index`).
    fn accept(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(choice) = self
            .open_matches()
            .and_then(|matches| matches.get(index.unwrap_or(self.selected)))
        else {
            return false;
        };
        let chip = mention_attachment(&choice.path);
        let (Some(input), Some(panel), Some(query)) = (
            self.input.upgrade(),
            self.panel.upgrade(),
            self.query.clone(),
        ) else {
            return false;
        };
        let still_typed = {
            let state = input.read(cx);
            mention_at_caret(state).is_some_and(|range| query.matches(state.text(), &range))
        };
        if !still_typed {
            return false;
        }
        let input_id = input.entity_id();
        // The panel is not notified: the registry is read when the prompt is sent, and closing
        // the menu renders the panel around it again (with the new chip's icon).
        let Some(token_id) = panel.update(cx, |panel, _| {
            panel
                .mention_registry(input_id)
                .is_some()
                .then(|| next_inline_token_id(&mut panel.state.inline_attachment_seq))
        }) else {
            return false;
        };
        let token = inline_token_for_attachment(&token_id, &chip);
        let inserted = input.update(cx, |state, cx| {
            state.replace_range_with_token(query.range, token, window, cx)?;
            let end = state
                .tokens()
                .iter()
                .find(|span| span.token().id().as_ref() == token_id.as_str())
                .map(|span| span.range().end);
            if let Some(end) = end {
                state.set_selected_range(end..end, cx);
                let spaced = state
                    .value()
                    .get(end..)
                    .and_then(|rest| rest.chars().next())
                    .is_some_and(char::is_whitespace);
                if !spaced {
                    state.insert(" ", window, cx);
                }
            }
            state.focus(window, cx);
            Ok::<(), InlineTokenError>(())
        });
        if let Err(error) = inserted {
            tracing::warn!(%error, "Could not insert the picked file into the agent prompt");
            return false;
        }
        panel.update(cx, |panel, _| {
            if let Some(registry) = panel.mention_registry(input_id) {
                registry.insert(token_id, chip);
            }
        });
        self.close(cx);
        true
    }

    fn render_row(
        &self,
        index: usize,
        entry: &MentionMatch,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let highlight = theme.list_active;
        let display = entry.display.trim_end_matches('/');
        let (parent, name) = display.rsplit_once('/').unwrap_or(("", display));
        let (icon, kind) = match entry.kind {
            MentionKind::File => (LucideIcon::FileText, tr!("agents.file_picker.file")),
            MentionKind::Folder => (LucideIcon::Folder, tr!("agents.file_picker.folder")),
        };
        div()
            .id(("agent-file", index))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .text_sm()
            .cursor_pointer()
            .bg(if index == self.selected {
                highlight
            } else {
                theme.popover
            })
            .hover(move |style| style.bg(highlight))
            .child(Icon::new(icon).xsmall().text_color(theme.muted_foreground))
            .child(
                div()
                    .flex_none()
                    .max_w(px(200.0))
                    .truncate()
                    .child(name.to_owned()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(parent.to_owned()),
            )
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(kind),
            )
            .on_click(cx.listener(move |menu, _, window, cx| {
                menu.accept(Some(index), window, cx);
            }))
    }
}

impl Render for FileMenuView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("FileMenuView");
        let Some(matches) = self.open_matches() else {
            return div();
        };
        let theme = cx.theme();
        let shortcut = match matches.get(self.selected).map(|entry| entry.kind) {
            Some(MentionKind::Folder) => tr!("agents.file_picker.enter_attach_folder"),
            _ => tr!("agents.file_picker.enter_attach_file"),
        };
        let list = div()
            .id("agent-file-picker")
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .max_h(px(144.0))
            .children(
                matches
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| self.render_row(index, entry, cx)),
            );
        // Floats above the input instead of pushing it down: a composer that grew would resize
        // the cached timeline above it, and resizing renders it again.
        div()
            // Keeps the input focused (and the menu open) through a click anywhere in the menu.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .absolute()
            .bottom_full()
            .left_0()
            .right_0()
            .mb_1()
            .overflow_hidden()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow_md()
            .child(list)
            .child(
                div()
                    .flex()
                    .gap_x_3()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .border_t_1()
                    .border_color(theme.border)
                    .child(shortcut)
                    .child(tr!("agents.file_picker.esc_close")),
            )
    }
}

/// Builds an action listener that stops the action when the open menu used it.
fn menu_listener<A: 'static>(
    menu: WeakEntity<FileMenuView>,
    handle: impl Fn(&mut FileMenuView, &A, &mut Window, &mut Context<'_, FileMenuView>) -> bool
    + 'static,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    move |action, window, cx| {
        let used = menu
            .update(cx, |menu, cx| {
                menu.is_open() && handle(menu, action, window, cx)
            })
            .unwrap_or(false);
        if used {
            cx.stop_propagation();
        } else {
            cx.propagate();
        }
    }
}

/// Floats `menu` above `field` and routes `↑`, `↓`, `Enter`, `Tab`, and `Esc` to it while it is
/// open. Built from a weak handle, so rows of the retained timeline can use it too.
///
/// A closed menu is left out of the tree, so window-wide redraws do not render it. Reading it
/// here makes the caller render again when it opens or closes.
pub(super) fn with_file_menu(
    menu: &Entity<FileMenuView>,
    field: impl IntoElement,
    cx: &App,
) -> Div {
    let weak = menu.downgrade();
    div()
        .relative()
        // While the menu is open, Enter and Tab never reach the input (or send the prompt),
        // even when attaching fails. Shift+Enter still starts a new line.
        .capture_action(menu_listener(
            weak.clone(),
            |menu, enter: &Enter, window, cx| {
                if enter.secondary || enter.shift {
                    return false;
                }
                menu.accept(None, window, cx);
                true
            },
        ))
        .capture_action(menu_listener(
            weak.clone(),
            |menu, _: &IndentInline, window, cx| {
                menu.accept(None, window, cx);
                true
            },
        ))
        .capture_action(menu_listener(weak.clone(), |menu, _: &MoveUp, _, cx| {
            menu.move_selection(-1, cx)
        }))
        .capture_action(menu_listener(weak.clone(), |menu, _: &MoveDown, _, cx| {
            menu.move_selection(1, cx)
        }))
        // The app binds `escape` to `DismissModal`, which wins over the input's own `Escape`.
        .capture_action(menu_listener(weak.clone(), |menu, _: &DismissModal, _, cx| {
            menu.dismiss(cx)
        }))
        .capture_action(menu_listener(weak, |menu, _: &Escape, _, cx| {
            menu.dismiss(cx)
        }))
        .children(menu.read(cx).is_open().then(|| menu.clone()))
        .child(field)
}

#[cfg(all(test, not(target_os = "linux")))]
impl AgentPanelView {
    /// Entries the composer's `@` menu shows (`perf_harness`).
    pub(crate) fn file_menu_entries_for_perf(&self, cx: &App) -> usize {
        self.file_menu.read(cx).open_matches().map_or(0, <[_]>::len)
    }

    /// The composer's text, its inline tokens, and the chips registered for them.
    pub(crate) fn composer_for_perf(&self, cx: &App) -> (String, usize, usize) {
        let input = self.state.prompt_input.read(cx);
        (
            input.value().to_string(),
            input.tokens().len(),
            self.state.inline_attachments.len(),
        )
    }
}

impl AgentPanelView {
    /// The inline attachments of the composer, queued-message, or sent-message edit `input`.
    fn mention_registry(
        &mut self,
        input: EntityId,
    ) -> Option<&mut HashMap<String, ContextAttachment>> {
        if self.state.prompt_input.entity_id() == input {
            return Some(&mut self.state.inline_attachments);
        }
        self.state.ui_by_chat.values_mut().find_map(|ui| {
            if let Some(edit) = ui
                .queue_edit
                .as_mut()
                .filter(|edit| edit.input.entity_id() == input)
            {
                return Some(&mut edit.inline_attachments);
            }
            ui.rewind_edit
                .as_mut()
                .filter(|edit| edit.input.entity_id() == input)
                .map(|edit| &mut edit.inline_attachments)
        })
    }

    /// Closes every open `@` menu (after the setting was turned off).
    pub(super) fn close_file_menus(&self, cx: &mut App) {
        let menus: Vec<Entity<FileMenuView>> = std::iter::once(self.file_menu.clone())
            .chain(self.state.ui_by_chat.values().flat_map(|ui| {
                let queued = ui.queue_edit.as_ref().map(|edit| edit.file_menu.clone());
                let sent = ui.rewind_edit.as_ref().map(|edit| edit.file_menu.clone());
                queued.into_iter().chain(sent)
            }))
            .collect();
        for menu in menus {
            menu.update(cx, FileMenuView::close);
        }
    }
}
