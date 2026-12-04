//! Read-only Markdown previews for open files and generated content.

use creso_core::{Document, DocumentId, LanguageId, PaneId};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{
    Copy, Cut, Editor, GoToDefinition, Paste, SelectAll, ToggleCodeActions,
};
use gpui_kit::component::text::TextView;
use gpui_kit::{
    Action, AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div,
};

use super::CresoWorkspace;

#[derive(Action, Clone, PartialEq, Eq)]
#[action(namespace = creso, no_json)]
pub(super) struct OpenMarkdownPreview {
    pane_id: PaneId,
    source_id: DocumentId,
}

fn is_markdown(doc: &Document) -> bool {
    !doc.is_image()
        && (doc.language() == LanguageId::Markdown
            || doc
                .path()
                .is_some_and(|path| LanguageId::from_path(path) == LanguageId::Markdown))
}

impl CresoWorkspace {
    pub(crate) fn open_markdown_preview(
        &mut self,
        name: impl Into<String>,
        content: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> DocumentId {
        let preview_id = self.tabs.open_scratch(name, LanguageId::Markdown, content);
        // A standalone preview stores its Markdown in its own tab document.
        self.markdown_previews.insert(preview_id, preview_id);
        self.activate_open_tab(preview_id, window, cx);
        preview_id
    }

    pub(crate) fn with_markdown_preview_menu(
        &self,
        editor: Editor,
        pane_id: PaneId,
        source_id: DocumentId,
    ) -> Editor {
        let Some(slot) = self.editors.get(&source_id) else {
            return editor;
        };
        if !self.tabs.document(source_id).is_some_and(is_markdown) {
            return editor;
        }
        let state = slot.state.clone();
        editor.context_menu(move |menu, _, cx| {
            let state = state.read(cx);
            let no_selection = state.selected_range().is_empty();
            menu.menu_with_disabled(
                "Go to Definition",
                state.lsp().definition_provider.is_none(),
                Box::new(GoToDefinition),
            )
            .menu_with_disabled(
                "Show Code Actions",
                state.lsp().code_action_providers.is_empty(),
                Box::new(ToggleCodeActions),
            )
            .separator()
            .menu_with_disabled("Cut", no_selection, Box::new(Cut))
            .menu_with_disabled("Copy", no_selection, Box::new(Copy))
            .menu("Paste", Box::new(Paste))
            .separator()
            .menu("Select All", Box::new(SelectAll))
            .separator()
            .menu(
                "Open Markdown Preview",
                Box::new(OpenMarkdownPreview { pane_id, source_id }),
            )
        })
    }

    pub(super) fn on_open_markdown_preview(
        &mut self,
        action: &OpenMarkdownPreview,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let OpenMarkdownPreview { pane_id, source_id } = *action;
        let Some(source) = self.tabs.document(source_id).filter(|doc| is_markdown(doc)) else {
            return;
        };
        if !self
            .layout
            .pane(pane_id)
            .is_some_and(|pane| pane.contains(source_id))
        {
            return;
        }

        if let Some(preview_id) = self.markdown_preview_for_source(source_id)
            && let Some(preview_pane) = self.layout.all_pane_ids().into_iter().find(|&pane| {
                self.layout
                    .pane(pane)
                    .is_some_and(|pane| pane.contains(preview_id))
            })
        {
            self.select_tab_in_pane(preview_pane, preview_id, window, cx);
            return;
        }

        let name = format!("{} (Preview)", source.display_name());
        let preview_id = self.tabs.open_scratch(name, LanguageId::Markdown, "");
        self.markdown_previews.insert(preview_id, source_id);
        self.pin_edited_preview(source_id, cx);
        self.layout.open_in_pane(pane_id, preview_id);
        self.select_tab_in_pane(pane_id, preview_id, window, cx);
    }

    fn markdown_preview_for_source(&self, source_id: DocumentId) -> Option<DocumentId> {
        self.markdown_previews
            .iter()
            .find_map(|(&preview, &source)| (source == source_id).then_some(preview))
    }

    pub(super) fn close_markdown_preview_for_tab(&mut self, doc_id: DocumentId) {
        if self.markdown_previews.remove(&doc_id).is_some() {
            self.markdown_preview_scrolls.borrow_mut().remove(&doc_id);
            return;
        }
        if let Some(preview_id) = self.markdown_preview_for_source(doc_id) {
            self.markdown_previews.remove(&preview_id);
            self.markdown_preview_scrolls
                .borrow_mut()
                .remove(&preview_id);
            self.layout.remove_doc_everywhere(preview_id);
            self.tabs.close_by_id(preview_id);
        }
    }

    pub(crate) fn render_markdown_preview(
        &self,
        preview_id: DocumentId,
        source_id: DocumentId,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let scroll = self
            .markdown_preview_scrolls
            .borrow_mut()
            .entry(preview_id)
            .or_default()
            .clone();
        div()
            .id(("markdown-preview", preview_id.raw()))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .w_full()
                    .max_w(gpui_kit::rems(60.))
                    .mx_auto()
                    .p_6()
                    .children(self.tabs.document(source_id).map(|source| {
                        TextView::markdown(("markdown-content", preview_id.raw()), source.text())
                            .selectable(true)
                    })),
            )
            .into_any_element()
    }
}
