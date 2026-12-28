//! The Outline (the sidebar's Outline tab): the active file's symbols as a nested, filterable list.
//!
//! Like [`super::FilesView`] it never reads the workspace in `render`. The workspace pushes an
//! [`OutlineSource`] only while the tab is shown; the view then observes the active editor so the
//! highlighted row follows the cursor. Closing the tab drops the observation and the data.

use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::sync::Arc;

use creso_core::DocumentId;
use creso_kit::component::input::{EditorState, Input, InputEvent, InputState, RopeExt as _};
use creso_kit::component::{ActiveTheme, Sizable as _};
use creso_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, ScrollStrategy, StatefulInteractiveElement, StyleRefinement, Styled,
    Subscription, UniformListScrollHandle, WeakEntity, Window, div, px, rems, uniform_list,
};
use creso_projects::SymbolDef;

use super::depth_indent_rems;
use super::indent::TREE_ROW_HEIGHT_REMS;
use super::outline_tree::{OutlineRow, active_row, build_outline_rows};
use crate::workspace::CresoWorkspace;

/// Why the Outline shows (or does not show) symbols.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutlineStatus {
    /// Symbols come from the active editor's last background analysis.
    Ready,
    /// No text editor is active (no tab, an image, a diff).
    NoEditor,
    /// The `symbol_navigation` setting is off.
    Disabled,
    /// The file is larger than `MAX_SYMBOL_NAVIGATION_BYTES`.
    TooLarge,
}

impl OutlineStatus {
    /// Picks the status for the active tab.
    pub(crate) const fn new(
        symbol_navigation: bool,
        has_editor: bool,
        text_len: usize,
        max_bytes: usize,
    ) -> Self {
        if !symbol_navigation {
            Self::Disabled
        } else if !has_editor {
            Self::NoEditor
        } else if text_len > max_bytes {
            Self::TooLarge
        } else {
            Self::Ready
        }
    }

    /// The message shown instead of the list, if any.
    pub(crate) fn empty_message(self, has_symbols: bool) -> Option<&'static str> {
        match self {
            Self::Disabled => Some(tr!(
                "explorer.outline_view.symbol_navigation_is_turned_off_in"
            )),
            Self::NoEditor => Some(tr!("explorer.outline_view.open_a_file_to_see_its")),
            Self::TooLarge => Some(tr!("explorer.outline_view.this_file_is_too_large_for")),
            Self::Ready if has_symbols => None,
            Self::Ready => Some(tr!("explorer.outline_view.no_symbols_in_this_file")),
        }
    }
}

/// What the workspace pushes while the Outline tab is shown.
#[derive(Clone)]
pub(crate) struct OutlineSource {
    pub(crate) doc_id: Option<DocumentId>,
    pub(crate) editor: Option<Entity<EditorState>>,
    /// The editor's cached symbols, shared with the workspace and compared by pointer.
    pub(crate) symbols: Arc<[SymbolDef]>,
    pub(crate) status: OutlineStatus,
}

impl OutlineSource {
    fn same_content(&self, other: &Self) -> bool {
        self.doc_id == other.doc_id
            && self.status == other.status
            && (Arc::ptr_eq(&self.symbols, &other.symbols)
                || (self.symbols.is_empty() && other.symbols.is_empty()))
    }
}

pub(crate) struct OutlineView {
    workspace: WeakEntity<CresoWorkspace>,
    source: Option<OutlineSource>,
    rows: Vec<OutlineRow>,
    /// Index into `rows` of the symbol containing the cursor.
    active: Option<usize>,
    cursor_line: Option<usize>,
    filter: String,
    filter_input: Option<Entity<OutlineFilterView>>,
    scroll: UniformListScrollHandle,
    editor_observation: Option<Subscription>,
    filter_subscription: Option<Subscription>,
}

impl OutlineView {
    pub(crate) fn new(workspace: WeakEntity<CresoWorkspace>) -> Self {
        Self {
            workspace,
            source: None,
            rows: Vec::new(),
            active: None,
            cursor_line: None,
            filter: String::new(),
            filter_input: None,
            scroll: UniformListScrollHandle::new(),
            editor_observation: None,
            filter_subscription: None,
        }
    }

    /// Takes the source the workspace pushes; `None` when the tab is hidden. Redraws only when
    /// the symbols, status, or highlighted row changed.
    pub(crate) fn set_source(&mut self, source: Option<OutlineSource>, cx: &mut Context<'_, Self>) {
        let Some(source) = source else {
            if self.source.take().is_some() {
                self.editor_observation = None;
                self.rows = Vec::new();
                self.active = None;
                self.cursor_line = None;
            }
            return;
        };
        let editor_changed = self.source.as_ref().map(|old| &old.editor) != Some(&source.editor);
        let content_changed = self
            .source
            .as_ref()
            .is_none_or(|old| !old.same_content(&source));
        if !editor_changed && !content_changed {
            return;
        }
        if editor_changed {
            self.editor_observation = source.editor.as_ref().map(|editor| {
                cx.observe(editor, |this, editor, cx| this.follow_cursor(&editor, cx))
            });
        }
        // Opening the tab or switching files scrolls the cursor's symbol into view.
        let reveal = self
            .source
            .as_ref()
            .is_none_or(|old| old.doc_id != source.doc_id);
        self.cursor_line = source.editor.as_ref().map(|editor| cursor_line(editor, cx));
        self.source = Some(source);
        self.rebuild_rows();
        if reveal && let Some(index) = self.active {
            self.scroll.scroll_to_item(index, ScrollStrategy::Center);
        }
        cx.notify();
    }

    /// Moves the highlight with the cursor. Cheap when the cursor stays on its line.
    fn follow_cursor(&mut self, editor: &Entity<EditorState>, cx: &mut Context<'_, Self>) {
        let line = cursor_line(editor, cx);
        if self.cursor_line == Some(line) {
            return;
        }
        self.cursor_line = Some(line);
        let active = self.compute_active();
        if active != self.active {
            self.active = active;
            cx.notify();
        }
    }

    fn symbols(&self) -> &[SymbolDef] {
        self.source
            .as_ref()
            .filter(|source| source.status == OutlineStatus::Ready)
            .map_or(&[], |source| &source.symbols)
    }

    fn rebuild_rows(&mut self) {
        self.rows = build_outline_rows(self.symbols(), &self.filter);
        self.active = self.compute_active();
    }

    fn compute_active(&self) -> Option<usize> {
        active_row(&self.rows, self.symbols(), self.cursor_line?)
    }

    /// The filter field, created on first render. It is its own cached view, so typing in it or
    /// its caret blinking does not rebuild the list.
    fn filter_input(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Entity<OutlineFilterView> {
        if let Some(input) = &self.filter_input {
            return input.clone();
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("explorer.outline_view.filter_symbols"),
                window,
                cx,
            )
        });
        self.filter_subscription = Some(cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let filter = input.read(cx).value().to_string();
                    if filter != this.filter {
                        this.filter = filter;
                        this.rebuild_rows();
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(index) =
                        this.active.or_else(|| (!this.rows.is_empty()).then_some(0))
                    {
                        this.jump_to_row(index, window, cx);
                    }
                }
                _ => {}
            },
        ));
        let view = cx.new(|_| OutlineFilterView { input });
        self.filter_input = Some(view.clone());
        view
    }

    /// Moves the editor caret to the row's symbol and focuses the editor.
    fn jump_to_row(&self, index: usize, window: &mut Window, cx: &mut App) {
        let Some(source) = self.source.as_ref() else {
            return;
        };
        let Some(doc_id) = source.doc_id else {
            return;
        };
        let Some(symbol) = self
            .rows
            .get(index)
            .and_then(|row| self.symbols().get(row.symbol))
        else {
            return;
        };
        let (line, column) = (symbol.line, symbol.column);
        let _ = self.workspace.update(cx, |ws, cx| {
            ws.jump_to_outline_symbol(doc_id, line, column, window, cx);
        });
    }

    fn render_row(
        &self,
        index: usize,
        row: OutlineRow,
        cx: &Context<'_, Self>,
    ) -> Option<AnyElement> {
        let symbol = self.symbols().get(row.symbol)?;
        let theme = cx.theme();
        let active = self.active == Some(index);
        let selected_surface = theme.sidebar_accent;
        let item = div()
            .id(("outline-row", index))
            .h(rems(TREE_ROW_HEIGHT_REMS))
            .flex_shrink_0()
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .pl(depth_indent_rems(row.depth))
            .pr_1()
            .rounded_sm()
            .cursor_pointer()
            .bg(if active {
                selected_surface
            } else {
                theme.sidebar
            })
            .text_color(if active {
                theme.sidebar_accent_foreground
            } else {
                theme.foreground
            })
            .hover(move |s| s.bg(selected_surface))
            .on_click(cx.listener(move |this, _, window, cx| this.jump_to_row(index, window, cx)));
        let item =
            CresoWorkspace::attach_indent_guides(item, row.depth, theme.border.opacity(0.65))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(symbol.kind.badge()),
                )
                .child(div().text_sm().truncate().child(symbol.name.clone()));
        Some(item.into_any_element())
    }
}

/// The Outline's filter field.
pub(crate) struct OutlineFilterView {
    input: Entity<InputState>,
}

impl Render for OutlineFilterView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        // The cached slot has a fixed height: fill it.
        div()
            .size_full()
            .flex()
            .items_center()
            .child(Input::new(&self.input).small().cleanable(true))
    }
}

/// The 1-based line of the editor's cursor.
fn cursor_line(editor: &Entity<EditorState>, cx: &App) -> usize {
    let editor = editor.read(cx);
    let offset = editor.cursor().min(editor.text().len());
    editor.text().offset_to_point(offset).row + 1
}

impl Render for OutlineView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("OutlineView");
        let filter_input = self.filter_input(window, cx);
        let theme = cx.theme();
        // The cached body slot does not stretch its content: fill it.
        let body = div().flex().flex_col().gap_2().size_full().child(
            filter_input.cached(
                StyleRefinement::default()
                    .w_full()
                    .h(rems(1.75))
                    .flex_shrink_0(),
            ),
        );
        let Some(source) = self.source.as_ref() else {
            return body;
        };
        let has_symbols = !self.symbols().is_empty();
        let message = source.status.empty_message(has_symbols).or_else(|| {
            self.rows
                .is_empty()
                .then_some(tr!("explorer.outline_view.no_symbols_match_the_filter"))
        });
        if let Some(message) = message {
            return body.child(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(message),
            );
        }
        body.child(
            div().flex_1().min_h(px(0.0)).w_full().child(
                uniform_list(
                    "outline-rows",
                    self.rows.len(),
                    cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
                        range
                            .filter_map(|index| {
                                let row = *view.rows.get(index)?;
                                view.render_row(index, row, cx)
                            })
                            .collect()
                    }),
                )
                .size_full()
                .min_h(px(0.0))
                .track_scroll(&self.scroll),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::OutlineStatus;

    #[test]
    fn status_prefers_disabled_then_missing_editor_then_size() {
        assert_eq!(
            OutlineStatus::new(false, true, 10, 100),
            OutlineStatus::Disabled
        );
        assert_eq!(
            OutlineStatus::new(false, false, 10, 100),
            OutlineStatus::Disabled
        );
        assert_eq!(
            OutlineStatus::new(true, false, 10, 100),
            OutlineStatus::NoEditor
        );
        assert_eq!(
            OutlineStatus::new(true, true, 101, 100),
            OutlineStatus::TooLarge
        );
        assert_eq!(
            OutlineStatus::new(true, true, 100, 100),
            OutlineStatus::Ready
        );
    }

    #[test]
    fn empty_message_only_when_nothing_to_list() {
        assert_eq!(OutlineStatus::Ready.empty_message(true), None);
        assert!(OutlineStatus::Ready.empty_message(false).is_some());
        assert!(OutlineStatus::Disabled.empty_message(true).is_some());
        assert!(OutlineStatus::NoEditor.empty_message(false).is_some());
        assert!(OutlineStatus::TooLarge.empty_message(false).is_some());
    }
}
