use std::path::PathBuf;
use std::sync::Arc;

use creso_core::{DocumentId, PaneId};
use creso_kit::component::ActiveTheme;
use creso_kit::{Context, IntoElement, ParentElement, Render, Styled, Window, div};

use crate::render_span;

/// Drag token for resizing the bottom terminal height.
#[derive(Debug, Clone, Copy)]
pub struct TerminalResizeDrag;

/// Minimal invisible view used as the drag visual for resize handles.
#[derive(Debug)]
pub struct EmptyDragView;

impl Render for EmptyDragView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("EmptyDragView");
        div()
    }
}

/// Drag payload emitted when dragging one or more files from the sidebar explorer.
///
/// Every selected Explorer row carries the same shared selection, so it is an `Arc`.
#[derive(Debug, Clone)]
pub struct DraggedSidebarFiles {
    pub paths: Arc<[PathBuf]>,
}

/// Drag payload emitted when dragging an open tab from any pane's tab bar.
#[derive(Debug, Clone)]
pub struct DraggedEditorTab {
    pub source_pane: PaneId,
    pub doc_id: DocumentId,
    pub label: String,
}

/// Floating pill preview rendered under the cursor while dragging a file or tab.
#[derive(Debug)]
pub struct DragBadgeView {
    label: String,
}

impl DragBadgeView {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
        }
    }
}

impl Render for DragBadgeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        render_span!("DragBadgeView");
        let theme = cx.theme();
        div()
            .px_2p5()
            .py_1()
            .rounded_md()
            .bg(theme.popover)
            .border_1()
            .border_color(theme.primary)
            .text_xs()
            .text_color(theme.popover_foreground)
            .shadow_md()
            .child(self.label.clone())
    }
}
