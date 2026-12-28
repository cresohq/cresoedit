use crate::workspace::editor_context_menu::with_editor_context_menu;
use crate::workspace::render_cx::RenderCx;
use crate::workspace::{CresoWorkspace, merge_conflicts, navigation};
use creso_core::{Document, DocumentId, PaneId};
use creso_kit::component::{
    ActiveTheme,
    input::{Editor, EditorState, Enter, Escape, IndentInline, OutdentInline, Redo, Undo},
};
use creso_kit::{
    AnyElement, Entity, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Styled, div, px,
};

impl CresoWorkspace {
    pub(super) fn render_pane_body(
        &self,
        pane_id: PaneId,
        active_doc_id: Option<DocumentId>,
        duplicate: bool,
        cx: &RenderCx<'_>,
    ) -> AnyElement {
        active_doc_id.map_or_else(
            || self.render_welcome_screen(cx).into_any_element(),
            |doc_id| {
                if duplicate {
                    let title = self.tabs.document(doc_id).map_or_else(
                        || String::from(tr!("app.shared.file")),
                        Document::display_name,
                    );
                    return div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr!(
                            "app.pane_body.is_already_active_in_another_pane",
                            title
                        ))
                        .into_any_element();
                }

                if self.markdown_previews.contains_key(&doc_id) {
                    return self.render_markdown_preview(doc_id, cx);
                }

                if self.tabs.document(doc_id).is_some_and(Document::is_custom)
                    || crate::workspace::custom_editor::text_tabs::shown(self, doc_id)
                {
                    return crate::workspace::custom_editor::workspace::render_document(
                        self, doc_id, cx,
                    );
                }

                if self.tabs.document(doc_id).is_some_and(Document::is_media) {
                    return self.render_video_document(doc_id);
                }

                if self.tabs.document(doc_id).is_some_and(Document::is_image) {
                    return self.render_image_document(pane_id, doc_id, cx);
                }

                self.render_text_editor_body(pane_id, doc_id, cx)
            },
        )
    }

    pub(super) fn render_text_editor_body(
        &self,
        pane_id: PaneId,
        doc_id: DocumentId,
        cx: &RenderCx<'_>,
    ) -> AnyElement {
        self.editors.get(&doc_id).map_or_else(
            || self.render_welcome_screen(cx).into_any_element(),
            |slot| {
                let editor = with_editor_context_menu(
                    self,
                    Editor::new(&slot.state),
                    pane_id,
                    doc_id,
                    cx.weak_entity(),
                );
                let editor_area = self.render_editor_area(pane_id, doc_id, editor, &slot.state, cx);
                let body = div()
                    .flex()
                    .flex_col()
                    .capture_action(cx.listener(move |this, _: &Escape, window, cx| {
                        if crate::inline_edit::reject_from_editor(this, doc_id, window, cx) {
                            cx.stop_propagation();
                            return;
                        }
                        if merge_conflicts::reject_from_editor(this, doc_id, window, cx) {
                            cx.stop_propagation();
                            return;
                        }
                        crate::snippets::escape_snippet_session(this, doc_id, window, cx);
                        this.escape_occurrence_selection(doc_id, window, cx);
                    }))
                    .capture_action(cx.listener(move |this, action: &Enter, window, cx| {
                        if action.secondary
                            && (crate::inline_edit::accept_from_editor(this, doc_id, window, cx)
                                || merge_conflicts::accept_from_editor(this, doc_id, window, cx))
                        {
                            cx.stop_propagation();
                        }
                    }))
                    .capture_action(cx.listener(move |this, _: &IndentInline, window, cx| {
                        crate::snippets::move_snippet_stop(this, doc_id, true, window, cx);
                    }))
                    .capture_action(cx.listener(move |this, _: &OutdentInline, window, cx| {
                        crate::snippets::move_snippet_stop(this, doc_id, false, window, cx);
                    }))
                    .capture_action(cx.listener(move |this, _: &Undo, _, _| {
                        crate::snippets::end_snippet_session(this, doc_id);
                    }))
                    .capture_action(cx.listener(move |this, _: &Redo, _, _| {
                        crate::snippets::end_snippet_session(this, doc_id);
                    }))
                    .capture_action(cx.listener(
                        move |this, _: &creso_kit::component::input::Copy, _, cx| {
                            this.with_chat(cx, |chat, cx| chat.capture_editor_copy(doc_id, cx));
                        },
                    ))
                    .capture_action(cx.listener(
                        move |this, _: &creso_kit::component::input::Cut, window, cx| {
                            this.capture_editor_cut(doc_id, window, cx);
                        },
                    ))
                    .on_action(cx.listener(
                        move |this, _: &creso_kit::component::input::Search, window, cx| {
                            this.open_file_find(doc_id, window, cx);
                        },
                    ))
                    .children(crate::workspace::custom_editor::text_tabs::render_bar(
                        self, doc_id, cx,
                    ))
                    .children(self.render_editor_breadcrumbs(doc_id, cx))
                    .children(self.render_file_find(doc_id, cx))
                    .flex_1()
                    .min_h(px(0.0))
                    .size_full()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .size_full()
                            .min_h(px(0.0))
                            .child(editor_area)
                            .children(crate::minimap::render_minimap(self, doc_id, cx)),
                    );
                // These sit outside the body, so the body's editor shortcuts (copy and cut of the
                // line, Esc) do not reach the prompt field of an inline edit.
                let conflicts = merge_conflicts::render_overlay(self, doc_id, cx);
                let inline_edit = crate::inline_edit::render_overlay(self, doc_id, cx);
                if conflicts.is_none() && inline_edit.is_none() {
                    return body.into_any_element();
                }
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .size_full()
                    .child(body)
                    .children(conflicts)
                    .children(inline_edit)
                    .into_any_element()
            },
        )
    }

    /// The editor with its overlays (swatches, blame, link cursors, URL tooltip).
    fn render_editor_area(
        &self,
        pane_id: PaneId,
        doc_id: DocumentId,
        editor: Editor,
        state: &Entity<EditorState>,
        cx: &RenderCx<'_>,
    ) -> creso_kit::Div {
        let scaled_font = px(self.config.font_size * self.config.ui_scale);
        div()
                            .relative()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            // Re-paint URL hand-cursor hitboxes only when Cmd/Ctrl toggles on a
                            // buffer that actually has URL link decorations (never on Shift).
                            .on_modifiers_changed(cx.listener(
                                move |this, event: &creso_kit::ModifiersChangedEvent, _, cx| {
                                    let active =
                                        event.modifiers.secondary(cx) && !event.modifiers.alt;
                                    if let Some(slot) = this.editors.get_mut(&doc_id)
                                        && slot.last_url_link_modifier != active
                                    {
                                        slot.last_url_link_modifier = active;
                                        if !slot.url_links.get_ranges(cx).is_empty() {
                                            cx.notify();
                                        }
                                    }
                                },
                            ))
                            .on_mouse_move(cx.listener(
                                move |this, event: &creso_kit::MouseMoveEvent, _, cx| {
                                    crate::language_tools::decorations::on_editor_mouse_move(
                                        this, doc_id, event, cx,
                                    );
                                },
                            ))
                            .capture_any_mouse_down(cx.listener(
                                move |this, event: &MouseDownEvent, window, cx| {
                                    if crate::language_tools::decorations::on_editor_mouse_down(
                                        this, doc_id, event, window, cx,
                                    ) {
                                        cx.stop_propagation();
                                        window.prevent_default();
                                        return;
                                    }
                                    if event.button == MouseButton::Left && !event.modifiers.alt {
                                        this.finish_occurrence_selection(doc_id);
                                    }
                                    navigation::note_editor_click(this, doc_id, event, window, cx);
                                },
                            ))
                            .child(
                                editor
                                    .bordered(false)
                                    // GPUI places floating menus beside the text in the input
                                    // layout. The default gap shrinks the text when a menu opens.
                                    .gap_0()
                                    .text_size(scaled_font)
                                    .size_full(),
                            )
                            .children(self.render_color_swatches(doc_id, cx))
                            .children(self.editors.get(&doc_id).and_then(
                                crate::language_tools::decorations::render_tooltip,
                            ))
                            .children(self.render_inline_blame(pane_id, doc_id, cx))
                            .children(self.render_url_link_cursors(doc_id, cx))
                            .child(crate::editor_urls::render_url_hover_tooltip(
                                state.clone(),
                            ))
    }
}
