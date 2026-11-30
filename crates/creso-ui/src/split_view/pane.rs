use super::{DragBadgeView, DraggedEditorTab, DraggedSidebarFiles};
use crate::window_chrome::{traffic_light_drag_spacer, window_drag_flex_fill};
use crate::workspace::CresoWorkspace;
use creso_core::{Document, DocumentId, DropZone, EditorPane, LanguageId, PaneId};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, AppContext, Context, Div, DragMoveEvent, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, StatefulInteractiveElement, Styled, div, px,
    relative, rems,
};
use std::collections::HashSet;

impl CresoWorkspace {
    pub(super) fn render_editor_pane(
        &self,
        pane: &EditorPane,
        reserve_top_left_traffic_lights: bool,
        rendered_docs: &mut HashSet<DocumentId>,
        cx: &Context<'_, Self>,
    ) -> AnyElement {
        let pane_id = pane.id;
        let is_focused = self.layout.focused_pane() == pane_id;
        let multi_pane = self.layout.pane_count() > 1;
        let hover_zone = self
            .drag_hover
            .filter(|hover| hover.pane_id == pane_id)
            .map(|hover| hover.zone);

        let body = self.render_pane_body(pane.id, pane.active_doc, rendered_docs, cx);

        let mut content_area = div()
            .id(("pane-drop-area", pane_id.raw()))
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .size_full()
            .on_drag_move::<DraggedSidebarFiles>(cx.listener(
                move |this, event: &DragMoveEvent<DraggedSidebarFiles>, _, cx| {
                    this.update_pane_drag_hover(pane_id, event.bounds, event.event.position, cx);
                },
            ))
            .on_drag_move::<DraggedEditorTab>(cx.listener(
                move |this, event: &DragMoveEvent<DraggedEditorTab>, _, cx| {
                    this.update_pane_drag_hover(pane_id, event.bounds, event.event.position, cx);
                },
            ))
            .on_drop::<DraggedSidebarFiles>(cx.listener(
                move |this, drag: &DraggedSidebarFiles, window, cx| {
                    let zone = this
                        .drag_hover
                        .filter(|h| h.pane_id == pane_id)
                        .map_or(DropZone::Center, |h| h.zone);
                    this.drag_hover = None;
                    Self::handle_sidebar_files_drop(pane_id, zone, drag.paths.clone(), window, cx);
                },
            ))
            .on_drop::<DraggedEditorTab>(cx.listener(
                move |this, drag: &DraggedEditorTab, window, cx| {
                    let zone = this
                        .drag_hover
                        .filter(|h| h.pane_id == pane_id)
                        .map_or(DropZone::Center, |h| h.zone);
                    this.drag_hover = None;
                    this.handle_tab_drop(pane_id, zone, drag.source_pane, drag.doc_id, window, cx);
                },
            ))
            .child(body);

        if let Some(zone) = hover_zone {
            content_area = content_area.child(Self::render_drop_zone_overlay(zone, cx));
        }

        div()
            .id(("editor-pane", pane_id.raw()))
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .size_full()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.focus_pane(pane_id, window, cx);
            }))
            .child(self.render_pane_tab_bar(
                pane,
                is_focused,
                multi_pane,
                reserve_top_left_traffic_lights,
                cx,
            ))
            .child(content_area)
            .into_any_element()
    }

    fn render_new_tab_button(pane_id: PaneId, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let active_text = theme.foreground;
        let inactive_text = theme.muted_foreground;
        let hover_surface = theme.secondary_hover;

        div().flex().items_center().px_1().child(
            div()
                .id(("pane-tab-add", pane_id.raw()))
                .flex()
                .items_center()
                .justify_center()
                .w(rems(1.35))
                .h(rems(1.35))
                .rounded_sm()
                .cursor_pointer()
                .text_sm()
                .text_color(inactive_text)
                .hover(move |s| s.bg(hover_surface).text_color(active_text))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.layout.set_focused_pane(pane_id);
                    this.create_new_tab(LanguageId::Rust, window, cx);
                }))
                .child("+"),
        )
    }

    fn render_pane_tab_bar(
        &self,
        pane: &EditorPane,
        is_focused: bool,
        multi_pane: bool,
        reserve_top_left_traffic_lights: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let bar_surface = theme.tab_bar;
        let border_color = theme.border;
        let focus_accent = theme.primary;
        let pane_id = pane.id;

        let mut tab_strip = div()
            .flex()
            .flex_row()
            .items_stretch()
            .h_full()
            .flex_1()
            .overflow_hidden();

        for doc_id in pane.visible_tabs() {
            if let Some(doc) = self.tabs.document(doc_id) {
                let is_active = self.active_diff.is_none() && pane.active_doc == Some(doc_id);
                let is_preview = pane.preview == Some(doc_id);
                tab_strip = tab_strip.child(
                    self.render_draggable_tab(pane_id, doc, is_active, is_focused, is_preview, cx),
                );
            }
        }

        if self.config.show_tab_bar_new_button {
            tab_strip = tab_strip.child(Self::render_new_tab_button(pane_id, cx));
        }

        // Empty stretch area lets the user drag the window when no dedicated topbar is rendered.
        tab_strip = tab_strip.child(window_drag_flex_fill(("pane-tab-bar-drag", pane_id.raw())));

        let mut bar = div()
            .id(("pane-tab-bar", pane_id.raw()))
            .flex()
            .flex_row()
            .items_stretch()
            .justify_between()
            .h(rems(1.85))
            .w_full()
            .bg(bar_surface)
            .border_b_1()
            .border_color(if multi_pane && is_focused {
                focus_accent
            } else {
                border_color
            });

        bar = bar
            .on_drop::<DraggedSidebarFiles>(cx.listener(
                move |this, drag: &DraggedSidebarFiles, window, cx| {
                    this.drag_hover = None;
                    Self::handle_sidebar_files_drop(
                        pane_id,
                        DropZone::Center,
                        drag.paths.clone(),
                        window,
                        cx,
                    );
                },
            ))
            .on_drop::<DraggedEditorTab>(cx.listener(
                move |this, drag: &DraggedEditorTab, window, cx| {
                    this.drag_hover = None;
                    this.handle_tab_drop(
                        pane_id,
                        DropZone::Center,
                        drag.source_pane,
                        drag.doc_id,
                        window,
                        cx,
                    );
                },
            ));

        // Explicit spacer (not padding) so clicks next to the traffic lights hit a drag region.
        if reserve_top_left_traffic_lights {
            bar = bar.child(traffic_light_drag_spacer());
        }

        bar = bar.child(tab_strip);

        bar = bar.child(self.render_pane_header_actions(pane_id, multi_pane, cx));

        bar
    }

    fn render_pane_header_actions(
        &self,
        pane_id: PaneId,
        multi_pane: bool,
        cx: &Context<'_, Self>,
    ) -> Div {
        let theme = cx.theme();
        let active_text = theme.foreground;
        let inactive_text = theme.muted_foreground;
        let hover_surface = theme.secondary_hover;
        let (working_count, approval_count) = self.agents.status_counts();
        let show_ai_button = !multi_pane || self.layout.focused_pane() == pane_id;

        let mut actions = div().flex().flex_row().items_center().gap_1().pr_1p5();

        if show_ai_button {
            let dot_color = if approval_count > 0 {
                Some(theme.warning)
            } else if working_count > 0 {
                Some(theme.primary)
            } else {
                None
            };
            let mut ai_btn = div()
                .id(("pane-ai-fullscreen-btn", pane_id.raw()))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .bg(if self.agents.fullscreen_open {
                    theme.primary
                } else {
                    theme.secondary
                })
                .border_1()
                .border_color(if approval_count > 0 {
                    theme.warning
                } else {
                    theme.border
                })
                .text_xs()
                .text_color(if self.agents.fullscreen_open {
                    theme.primary_foreground
                } else {
                    active_text
                })
                .hover(move |s| s.bg(hover_surface).text_color(active_text))
                .on_click(cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.toggle_agent_fullscreen(window, cx);
                }));
            if let Some(dot) = dot_color {
                ai_btn = ai_btn.child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(dot));
            }
            ai_btn = ai_btn.child("✦ AI");
            actions = actions.child(ai_btn);
        }

        if multi_pane {
            actions = actions.child(
                div()
                    .id(("pane-close-btn", pane_id.raw()))
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(inactive_text)
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_pane(pane_id, window, cx);
                    }))
                    .child("×"),
            );
        }

        actions
    }

    fn render_draggable_tab(
        &self,
        pane_id: PaneId,
        doc: &Document,
        is_active: bool,
        pane_focused: bool,
        is_preview: bool,
        cx: &Context<'_, Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let bar_surface = theme.tab_bar;
        let active_surface = theme.tab_active;
        let accent = crate::app_state::themes(cx)
            .get(self.active_theme_id())
            .and_then(|s| s.accent)
            .unwrap_or(theme.ring);
        let active_text = theme.foreground;
        let inactive_text = theme.muted_foreground;
        let hover_surface = theme.secondary_hover;
        let dirty_color = theme.warning;

        let doc_id = doc.id();
        let show_dirty = self.show_dirty_indicator(doc);
        let title = doc.display_name();
        let drag_payload = DraggedEditorTab {
            source_pane: pane_id,
            doc_id,
            label: title.clone(),
        };
        let tab_key = (pane_id.raw() << 32) ^ doc_id.raw();

        let mut content = div().flex().flex_row().items_center().gap_1p5();
        if self.config.show_tab_icons {
            content = content.child(self.document_icon(doc, 14., cx));
        }
        let mut title_el = div().text_xs().line_height(rems(1.0));
        if is_preview {
            // Italic marks the tab as ephemeral — the next browsed file replaces it.
            title_el = title_el.italic();
        }
        content = content.child(title_el.child(title));
        if show_dirty {
            content = content.child(div().text_xs().text_color(dirty_color).child("●"));
        }

        let mut tab = div()
            .id(("editor-tab", tab_key))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .h_full()
            .px_2p5()
            .cursor_pointer()
            .bg(if is_active {
                active_surface
            } else {
                bar_surface
            })
            .text_color(if is_active && pane_focused {
                active_text
            } else {
                inactive_text
            })
            .border_t_2()
            .border_color(if is_active { accent } else { bar_surface })
            .hover(move |s| {
                s.bg(if is_active {
                    active_surface
                } else {
                    hover_surface
                })
            })
            .on_drag(drag_payload, |drag, _, _, cx| {
                cx.new(|_| DragBadgeView::new(drag.label.clone()))
            })
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.request_close_tab_in_pane(pane_id, doc_id, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_tab_context_menu(event.position, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.select_tab_in_pane(pane_id, doc_id, window, cx);
            }))
            .child(content);

        if self.config.show_tab_close_button {
            tab = tab.child(
                div()
                    .id(("tab-close", tab_key))
                    .px_1()
                    .rounded_sm()
                    .text_xs()
                    .text_color(inactive_text)
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.request_close_tab_in_pane(pane_id, doc_id, window, cx);
                    }))
                    .child("×"),
            );
        }

        tab
    }

    fn render_drop_zone_overlay(zone: DropZone, cx: &Context<'_, Self>) -> Div {
        let theme = cx.theme();
        let accent = theme.primary;
        let fill = accent.opacity(0.18);
        let label = match zone {
            DropZone::Center => "Open here",
            DropZone::Left => "Split left",
            DropZone::Right => "Split right",
            DropZone::Top => "Split above",
            DropZone::Bottom => "Split below",
        };

        let mut overlay = div()
            .absolute()
            .flex()
            .items_center()
            .justify_center()
            .bg(fill)
            .border_2()
            .border_color(accent)
            .rounded_md()
            .child(
                div()
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .bg(theme.popover)
                    .text_xs()
                    .text_color(theme.popover_foreground)
                    .child(label),
            );

        overlay = match zone {
            DropZone::Center => overlay.inset_1(),
            DropZone::Left => overlay.top_1().bottom_1().left_1().w(relative(0.49)),
            DropZone::Right => overlay.top_1().bottom_1().right_1().w(relative(0.49)),
            DropZone::Top => overlay.top_1().left_1().right_1().h(relative(0.49)),
            DropZone::Bottom => overlay.bottom_1().left_1().right_1().h(relative(0.49)),
        };

        overlay
    }
}
