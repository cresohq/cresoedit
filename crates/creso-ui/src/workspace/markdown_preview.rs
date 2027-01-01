//! Read-only Markdown previews for open files and generated content.

use crate::editor_urls::visible_editor_byte_range;
use crate::workspace::render_cx::RenderCx;
use creso_core::{Document, DocumentId, LanguageId, PaneId};
use creso_kit::component::ActiveTheme;
use creso_kit::component::input::{
    Copy, Cut, EditorState, GoToDefinition, Paste, SelectAll, ToggleCodeActions,
};
use creso_kit::component::native_menu::NativeMenu;
use creso_kit::component::text::{TextView, TextViewState};
use creso_kit::{
    Action, AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Styled, Window, div, rems,
};

use super::CresoWorkspace;

/// Live preview tab: source document, retained render state, and scroll offset.
pub(crate) struct MarkdownPreview {
    pub(crate) source_id: DocumentId,
    view: Entity<TextViewState>,
    #[cfg(test)]
    pub(crate) code_blocks_built: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

#[derive(Action, Clone, PartialEq, Eq)]
#[action(namespace = creso)]
pub(crate) struct OpenMarkdownPreview {
    pane_id: PaneId,
    source_id: DocumentId,
}

/// Previews (from `(preview, source)` pairs) that show `changed` and must take its new text.
fn previews_showing(
    previews: impl IntoIterator<Item = (DocumentId, DocumentId)>,
    changed: DocumentId,
) -> Vec<DocumentId> {
    previews
        .into_iter()
        .filter_map(|(preview, source)| (source == changed).then_some(preview))
        .collect()
}

fn is_markdown(doc: &Document) -> bool {
    !doc.is_image()
        && (doc.language() == LanguageId::Markdown
            || doc
                .path()
                .is_some_and(|path| LanguageId::from_path(path) == LanguageId::Markdown))
}

/// The text right-click menu of a Markdown editor, which adds Open Markdown Preview.
pub(super) fn markdown_editor_menu(
    menu: NativeMenu,
    state: &EditorState,
    preview: OpenMarkdownPreview,
) -> NativeMenu {
    let no_selection = state.selected_range().is_empty();
    menu.menu_with_disabled(
        tr!("workspace.markdown_preview.go_to_definition"),
        state.lsp().definition_provider.is_none(),
        Box::new(GoToDefinition),
    )
    .menu_with_disabled(
        tr!("workspace.markdown_preview.show_code_actions"),
        state.lsp().code_action_providers.is_empty(),
        Box::new(ToggleCodeActions),
    )
    .separator()
    .menu_with_disabled(tr!("common.cut"), no_selection, Box::new(Cut))
    .menu_with_disabled(tr!("common.copy"), no_selection, Box::new(Copy))
    .menu(tr!("common.paste"), Box::new(Paste))
    .separator()
    .menu(
        tr!("workspace.markdown_preview.select_all"),
        Box::new(SelectAll),
    )
    .separator()
    .menu(
        tr!("workspace.markdown_preview.open_markdown_preview"),
        Box::new(preview),
    )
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
        self.insert_markdown_preview(preview_id, preview_id, content, cx);
        self.activate_open_tab(preview_id, window, cx);
        preview_id
    }

    /// The Open Markdown Preview action of `source_id` in `pane_id`, when it shows Markdown.
    pub(crate) fn markdown_preview_action(
        &self,
        pane_id: PaneId,
        source_id: DocumentId,
    ) -> Option<OpenMarkdownPreview> {
        self.tabs
            .document(source_id)
            .is_some_and(is_markdown)
            .then_some(OpenMarkdownPreview { pane_id, source_id })
    }

    pub(crate) fn on_open_markdown_preview(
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
            self.scroll_preview_to_editor(preview_id, source_id, cx);
            self.select_tab_in_pane(preview_pane, preview_id, window, cx);
            return;
        }

        let name = tr!(
            "workspace.markdown_preview.preview",
            source = source.display_name()
        );
        let text = source.text();
        let preview_id = self.tabs.open_scratch(name, LanguageId::Markdown, "");
        self.insert_markdown_preview(preview_id, source_id, &text, cx);
        self.scroll_preview_to_editor(preview_id, source_id, cx);
        self.pin_edited_preview(source_id, cx);
        self.layout.open_in_pane(pane_id, preview_id);
        self.select_tab_in_pane(pane_id, preview_id, window, cx);
    }

    /// Shows in the preview what is at the top of the editor of `source_id`.
    fn scroll_preview_to_editor(
        &self,
        preview_id: DocumentId,
        source_id: DocumentId,
        cx: &mut Context<'_, Self>,
    ) {
        // An editor that was not drawn yet has no position.
        let Some(visible) = self
            .editors
            .get(&source_id)
            .and_then(|slot| visible_editor_byte_range(slot.state.read(cx)))
        else {
            return;
        };
        if let Some(preview) = self.markdown_previews.get(&preview_id) {
            preview.view.update(cx, |view, cx| {
                view.scroll_to_source(visible.start, cx);
            });
        }
    }

    fn insert_markdown_preview(
        &mut self,
        preview_id: DocumentId,
        source_id: DocumentId,
        text: &str,
        cx: &mut Context<'_, Self>,
    ) {
        let view = cx.new(|cx| TextViewState::markdown(text, cx).scrollable(rems(60.), rems(1.5)));
        self.markdown_previews.insert(
            preview_id,
            MarkdownPreview {
                source_id,
                view,
                #[cfg(test)]
                code_blocks_built: std::sync::Arc::default(),
            },
        );
    }

    /// The text shown by the open preview of `source_id`.
    #[cfg(all(test, unix))]
    pub(super) fn previewed_text(
        &self,
        source_id: DocumentId,
        cx: &creso_kit::App,
    ) -> Option<String> {
        let preview = self.markdown_preview_for_source(source_id)?;
        let view = &self.markdown_previews.get(&preview)?.view;
        Some(view.read(cx).rendered_text().as_str().to_owned())
    }

    /// The line of `source_id` its open preview starts with.
    #[cfg(test)]
    pub(crate) fn previewed_line(
        &self,
        source_id: DocumentId,
        cx: &creso_kit::App,
    ) -> Option<usize> {
        let preview = self.markdown_preview_for_source(source_id)?;
        let top = self.markdown_previews.get(&preview)?.view.read(cx);
        let text = self.tabs.document(source_id)?.text();
        Some(text.get(..top.source_at_top()?)?.lines().count())
    }

    fn markdown_preview_for_source(&self, source_id: DocumentId) -> Option<DocumentId> {
        self.markdown_previews
            .iter()
            .find_map(|(&preview, state)| (state.source_id == source_id).then_some(preview))
    }

    /// Pushes the current source buffer into every open Markdown preview of it.
    ///
    /// Call it after every change to the source text: typing (the editor change handler) and
    /// replacements without edit events ([`Self::refresh_after_text_replaced`]). Does nothing,
    /// and copies no text, when no preview of `source_id` is open.
    ///
    /// Returns whether any preview was updated (so the caller can notify).
    pub(super) fn sync_markdown_previews_for_source(
        &self,
        source_id: DocumentId,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let sources = self
            .markdown_previews
            .iter()
            .map(|(&preview, state)| (preview, state.source_id));
        let views: Vec<_> = previews_showing(sources, source_id)
            .into_iter()
            .filter_map(|preview| self.markdown_previews.get(&preview))
            .map(|preview| preview.view.clone())
            .collect();
        if views.is_empty() {
            return false;
        }
        let Some(text) = self.tabs.document(source_id).map(Document::text) else {
            return false;
        };
        for view in views {
            view.update(cx, |state, cx| {
                state.set_text(&text, cx);
            });
        }
        true
    }

    pub(super) fn close_markdown_preview_for_tab(&mut self, doc_id: DocumentId) {
        if self.markdown_previews.remove(&doc_id).is_some() {
            return;
        }
        if let Some(preview_id) = self.markdown_preview_for_source(doc_id) {
            self.markdown_previews.remove(&preview_id);
            self.layout.remove_doc_everywhere(preview_id);
            self.tabs.close_by_id(preview_id);
        }
    }

    pub(crate) fn render_markdown_preview(
        &self,
        preview_id: DocumentId,
        cx: &RenderCx<'_>,
    ) -> AnyElement {
        let Some(preview) = self.markdown_previews.get(&preview_id) else {
            return div().size_full().into_any_element();
        };
        let body = TextView::new(&preview.view).selectable(true);
        #[cfg(test)]
        let body = {
            let built = preview.code_blocks_built.clone();
            body.code_block_actions(move |_, _, _| {
                built.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                div()
            })
        };
        div()
            .id(("markdown-preview", preview_id.raw()))
            .size_full()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(body.size_full())
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::previews_showing;
    use creso_core::DocumentId;

    fn id(raw: u64) -> DocumentId {
        DocumentId::new(raw)
    }

    #[test]
    fn no_previews_need_nothing() {
        assert_eq!(previews_showing([], id(1)), Vec::<DocumentId>::new());
    }

    #[test]
    fn only_previews_of_the_changed_source_update() {
        let previews = [(id(10), id(1)), (id(11), id(2)), (id(12), id(1))];
        assert_eq!(previews_showing(previews, id(1)), vec![id(10), id(12)]);
    }

    #[test]
    fn a_change_to_an_unpreviewed_document_updates_nothing() {
        let previews = [(id(10), id(1)), (id(11), id(2))];
        assert_eq!(previews_showing(previews, id(3)), Vec::<DocumentId>::new());
    }

    #[test]
    fn a_standalone_preview_is_its_own_source() {
        assert_eq!(previews_showing([(id(5), id(5))], id(5)), vec![id(5)]);
    }
}
