use super::{DragBadgeView, DraggedEditorTab, DraggedSidebarFiles};
use crate::window_chrome::{has_traffic_lights, left_corner, right_corner, window_drag_flex_fill};
use crate::window_frame::HeldCorners;
use crate::workspace::{CresoWorkspace, render_cx::RenderCx};
use creso_core::{Document, DocumentId, DropZone, EditorPane, LanguageId, PaneId};
use creso_kit::component::InteractiveElementExt as _;
use creso_kit::component::button::{Button, ButtonVariants as _};
use creso_kit::component::menu::{DropdownMenu, PopupMenuItem};
use creso_kit::component::scroll::ScrollableMask;
use creso_kit::component::{ActiveTheme, Sizable};
use creso_kit::{
    AnyElement, AppContext, ClickEvent, Div, DragMoveEvent, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Point, ScrollHandle, Stateful,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder as _, px, relative, rems,
};

/// Height of a pane's tab bar.
pub(crate) const TAB_BAR_REMS: f32 = 1.85;

/// Horizontal scroll step (logical pixels) when clicking the tab-bar `‹` / `›` buttons.
const TAB_SCROLL_STEP_PX: f32 = 180.0;

/// Computes the next clamped horizontal scroll offset (`[-max_x, 0.0]`) after adding `delta_x`.
///
/// Positive `delta_x` scrolls toward the left (earlier tabs); negative `delta_x` scrolls right.
fn step_horizontal_scroll(current_x: f32, max_x: f32, delta_x: f32) -> f32 {
    if !max_x.is_finite() || max_x <= 0.0 {
        return 0.0;
    }
    let current = if current_x.is_finite() {
        current_x
    } else {
        0.0
    };
    (current + delta_x).clamp(-max_x, 0.0)
}

/// Background / border emphasis for a tab in the strip.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TabHighlight {
    Active,
    Selected,
    Normal,
}

/// Visual state for a single editor tab in the strip.
#[derive(Clone, Copy)]
struct TabAppearance {
    highlight: TabHighlight,
    pane_focused: bool,
    preview: bool,
}

impl CresoWorkspace {
    pub(super) fn render_editor_pane(
        &self,
        pane: &EditorPane,
        corners: HeldCorners,
        duplicate: bool,
        cx: &RenderCx<'_>,
    ) -> AnyElement {
        render_span!("editor_pane");
        let pane_id = pane.id;
        let is_focused = self.layout.focused_pane() == pane_id;
        let multi_pane = self.layout.pane_count() > 1;
        let hover_zone = self
            .tab_bar
            .drag_hover
            .filter(|hover| hover.pane_id == pane_id)
            .map(|hover| hover.zone);

        let body = self.render_pane_body(pane.id, pane.active_doc, duplicate, cx);

        let mut content_area = div()
            .id(("pane-drop-area", pane_id.raw()))
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .size_full()
            .overflow_hidden()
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
                        .tab_bar
                        .drag_hover
                        .filter(|h| h.pane_id == pane_id)
                        .map_or(DropZone::Center, |h| h.zone);
                    this.tab_bar.drag_hover = None;
                    this.handle_sidebar_files_drop(pane_id, zone, drag.paths.to_vec(), window, cx);
                },
            ))
            .on_drop::<DraggedEditorTab>(cx.listener(
                move |this, drag: &DraggedEditorTab, window, cx| {
                    let zone = this
                        .tab_bar
                        .drag_hover
                        .filter(|h| h.pane_id == pane_id)
                        .map_or(DropZone::Center, |h| h.zone);
                    this.tab_bar.drag_hover = None;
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
            .overflow_hidden()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.focus_pane(pane_id, window, cx);
            }))
            .child(self.render_pane_tab_bar(pane, is_focused, multi_pane, corners, cx))
            .child(content_area)
            .into_any_element()
    }

    fn render_new_tab_button(pane_id: PaneId, cx: &RenderCx<'_>) -> Div {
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
        corners: HeldCorners,
        cx: &RenderCx<'_>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let pane_id = pane.id;
        let scroll_handle = self
            .tab_bar
            .scrolls
            .borrow_mut()
            .entry(pane_id)
            .or_default()
            .clone();
        let tab_strip = self.render_scrollable_tab_strip(pane, is_focused, &scroll_handle, cx);

        let mut bar = div()
            .id(("pane-tab-bar", pane_id.raw()))
            .flex()
            .flex_row()
            .items_stretch()
            .justify_between()
            .h(rems(TAB_BAR_REMS))
            .w_full()
            .bg(theme.tab_bar)
            .border_b_1()
            .border_color(if multi_pane && is_focused {
                theme.primary
            } else {
                theme.border
            });
        bar = Self::attach_tab_bar_drops(bar, pane_id, cx);
        bar.children(left_corner(corners.left, &self.status.window_frame, cx))
            .child(tab_strip)
            .child(
                self.render_pane_header_actions(pane, multi_pane, &scroll_handle, cx)
                    // In a narrow pane the window buttons matter more.
                    .when(corners.right && !has_traffic_lights(), |actions| {
                        actions.min_w_0().overflow_hidden()
                    }),
            )
            .children(right_corner(corners.right, &self.status.window_frame, cx))
    }

    fn render_scrollable_tab_strip(
        &self,
        pane: &EditorPane,
        pane_focused: bool,
        scroll_handle: &ScrollHandle,
        cx: &RenderCx<'_>,
    ) -> impl IntoElement {
        let pane_id = pane.id;
        let mut tabs_row = div()
            .id(("pane-tab-strip", pane_id.raw()))
            .flex()
            .flex_row()
            .items_stretch()
            .h_full()
            .flex_1()
            .overflow_x_scroll()
            .lock_scroll_axis()
            .track_scroll(scroll_handle);

        for doc_id in pane.visible_tabs() {
            if let Some(doc) = self.tabs.document(doc_id) {
                let highlight = if self.git.active_diff.is_none() && pane.active_doc == Some(doc_id)
                {
                    TabHighlight::Active
                } else if self.tab_bar.selected_pane == Some(pane_id)
                    && self.tab_bar.selected.contains(&doc_id)
                {
                    TabHighlight::Selected
                } else {
                    TabHighlight::Normal
                };
                let appearance = TabAppearance {
                    highlight,
                    pane_focused,
                    preview: pane.preview == Some(doc_id),
                };
                tabs_row = tabs_row.child(self.render_draggable_tab(pane_id, doc, appearance, cx));
            }
        }
        if self.config.show_tab_bar_new_button {
            tabs_row = tabs_row.child(Self::render_new_tab_button(pane_id, cx));
        }
        // Empty stretch area lets the user drag the window when no dedicated topbar is rendered.
        tabs_row = tabs_row.child(window_drag_flex_fill(("pane-tab-bar-drag", pane_id.raw())));

        div()
            .id(("pane-tab-scroll", pane_id.raw()))
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .overflow_x_hidden()
            .child(tabs_row)
            .child(
                ScrollableMask::vertical_wheel(scroll_handle).id(("pane-tab-wheel", pane_id.raw())),
            )
    }

    fn attach_tab_bar_drops(
        bar: Stateful<Div>,
        pane_id: PaneId,
        cx: &RenderCx<'_>,
    ) -> Stateful<Div> {
        bar.on_drop::<DraggedSidebarFiles>(cx.listener(
            move |this, drag: &DraggedSidebarFiles, window, cx| {
                this.tab_bar.drag_hover = None;
                this.handle_sidebar_files_drop(
                    pane_id,
                    DropZone::Center,
                    drag.paths.to_vec(),
                    window,
                    cx,
                );
            },
        ))
        .on_drop::<DraggedEditorTab>(cx.listener(
            move |this, drag: &DraggedEditorTab, window, cx| {
                this.tab_bar.drag_hover = None;
                this.handle_tab_drop(
                    pane_id,
                    DropZone::Center,
                    drag.source_pane,
                    drag.doc_id,
                    window,
                    cx,
                );
            },
        ))
    }

    /// Scrolls `pane_id`'s tab bar horizontally by `delta_x` pixels (positive = left, negative = right).
    pub(crate) fn scroll_tab_bar_by(&self, pane_id: PaneId, delta_x: f32) {
        let handle = self
            .tab_bar
            .scrolls
            .borrow_mut()
            .entry(pane_id)
            .or_default()
            .clone();
        let current = handle.offset();
        let max_x = f32::from(handle.max_offset().x);
        let next_x = step_horizontal_scroll(f32::from(current.x), max_x, delta_x);
        handle.set_offset(Point::new(px(next_x), current.y));
    }

    /// Ensures the active tab inside `pane_id` is scrolled into view inside its tab strip.
    pub(crate) fn scroll_active_tab_into_view(&self, pane_id: PaneId) {
        let Some(pane) = self.layout.pane(pane_id) else {
            return;
        };
        let Some(active_id) = pane.active_doc else {
            return;
        };
        let Some(index) = pane.visible_tabs().position(|id| id == active_id) else {
            return;
        };
        let handle = self
            .tab_bar
            .scrolls
            .borrow_mut()
            .entry(pane_id)
            .or_default()
            .clone();
        handle.scroll_to_item(index);
    }

    fn render_pane_header_actions(
        &self,
        pane: &EditorPane,
        multi_pane: bool,
        scroll_handle: &ScrollHandle,
        cx: &RenderCx<'_>,
    ) -> Div {
        let theme = cx.theme();
        let active_text = theme.foreground;
        let inactive_text = theme.muted_foreground;
        let hover_surface = theme.secondary_hover;
        let pane_id = pane.id;
        let cur_x = f32::from(scroll_handle.offset().x);
        let max_x = f32::from(scroll_handle.max_offset().x);
        let has_overflow = max_x > 1.0;

        let mut actions = div().flex().flex_row().items_center().gap_0p5().pr_1p5();

        if has_overflow {
            actions = actions
                .child(Self::render_tab_scroll_btn(pane_id, true, cur_x < -1.0, cx))
                .child(Self::render_tab_scroll_btn(
                    pane_id,
                    false,
                    -cur_x < max_x - 1.0,
                    cx,
                ));
        }

        if let Some(dropdown) = self.render_open_tabs_dropdown(pane, has_overflow, cx) {
            actions = actions.child(dropdown);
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

    fn render_tab_scroll_btn(
        pane_id: PaneId,
        scroll_left: bool,
        enabled: bool,
        cx: &RenderCx<'_>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let active_text = theme.foreground;
        let inactive_text = theme.muted_foreground;
        let disabled_text = theme.muted_foreground.opacity(0.35);
        let hover_surface = theme.secondary_hover;
        let id = if scroll_left {
            ("pane-tabs-scroll-left", pane_id.raw())
        } else {
            ("pane-tabs-scroll-right", pane_id.raw())
        };
        let delta = if scroll_left {
            TAB_SCROLL_STEP_PX
        } else {
            -TAB_SCROLL_STEP_PX
        };
        div()
            .id(id)
            .px_1()
            .py_0p5()
            .rounded_sm()
            .text_xs()
            .text_color(if enabled {
                inactive_text
            } else {
                disabled_text
            })
            .when(enabled, |el| {
                el.cursor_pointer()
                    .hover(move |s| s.bg(hover_surface).text_color(active_text))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.scroll_tab_bar_by(pane_id, delta);
                        cx.notify();
                    }))
            })
            .child(if scroll_left { "‹" } else { "›" })
    }

    fn render_open_tabs_dropdown(
        &self,
        pane: &EditorPane,
        has_overflow: bool,
        cx: &RenderCx<'_>,
    ) -> Option<impl IntoElement> {
        let pane_id = pane.id;
        let open_tabs: Vec<(DocumentId, String, bool)> = pane
            .visible_tabs()
            .filter_map(|doc_id| {
                let doc = self.tabs.document(doc_id)?;
                let label = self.open_tabs_menu_label(doc);
                let is_active = self.git.active_diff.is_none() && pane.active_doc == Some(doc_id);
                Some((doc_id, label, is_active))
            })
            .collect();

        if open_tabs.len() <= 1 && !has_overflow {
            return None;
        }
        let workspace = cx.weak_entity();
        Some(
            Button::new(("pane-tabs-list-menu", pane_id.raw()))
                .ghost()
                .xsmall()
                .compact()
                .label("▾")
                .dropdown_menu(move |mut menu, _, _| {
                    for (doc_id, label, is_active) in &open_tabs {
                        let ws = workspace.clone();
                        let doc_id = *doc_id;
                        menu = menu.item(
                            PopupMenuItem::new(label.clone())
                                .checked(*is_active)
                                .on_click(move |_, window, cx| {
                                    let _ = ws.update(cx, |this, cx| {
                                        this.set_single_tab_selection(pane_id, doc_id);
                                        this.activate_tab_in_pane(pane_id, doc_id, window, cx);
                                    });
                                }),
                        );
                    }
                    menu
                }),
        )
    }

    fn render_draggable_tab(
        &self,
        pane_id: PaneId,
        doc: &Document,
        appearance: TabAppearance,
        cx: &RenderCx<'_>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let bar_surface = theme.tab;
        let active_surface = theme.tab_active;
        let accent = crate::app_state::themes(cx)
            .get(self.active_theme_id())
            .and_then(|s| s.accent)
            .unwrap_or(theme.ring);
        let active_text = theme.tab_active_foreground;
        let inactive_text = theme.tab_foreground;
        let hover_surface = theme.secondary_hover;
        let doc_id = doc.id();
        let title = doc.display_name();
        let tab_key = (pane_id.raw() << 32) ^ doc_id.raw();
        let drag_payload = DraggedEditorTab {
            source_pane: pane_id,
            doc_id,
            label: title.clone(),
        };
        let content = self.render_tab_label(doc, &title, appearance.preview, cx);
        let bg = match appearance.highlight {
            TabHighlight::Active => active_surface,
            TabHighlight::Selected => theme.selection,
            TabHighlight::Normal => bar_surface,
        };
        let border = match appearance.highlight {
            TabHighlight::Active => accent,
            TabHighlight::Selected => accent.opacity(0.55),
            TabHighlight::Normal => bar_surface,
        };
        let emphasized = match appearance.highlight {
            TabHighlight::Active => appearance.pane_focused,
            TabHighlight::Selected => true,
            TabHighlight::Normal => false,
        };
        let is_active = appearance.highlight == TabHighlight::Active;

        let mut tab = div()
            .id(("editor-tab", tab_key))
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .h_full()
            .px_2p5()
            .cursor_pointer()
            .bg(bg)
            .text_color(if emphasized {
                active_text
            } else {
                inactive_text
            })
            .border_t_2()
            .border_color(border)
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
                    this.request_close_selected_or_tab(pane_id, doc_id, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let path = this
                        .tabs
                        .document(doc_id)
                        .and_then(Document::path)
                        .map(std::path::Path::to_path_buf);
                    this.open_tab_context_menu(path.as_deref(), event.position, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.handle_tab_click(pane_id, doc_id, event, window, cx);
            }))
            .child(content);

        if self.config.show_tab_close_button {
            tab = tab.child(Self::render_tab_close_button(
                tab_key,
                pane_id,
                doc_id,
                inactive_text,
                active_text,
                hover_surface,
                cx,
            ));
        }
        tab
    }

    fn render_tab_label(
        &self,
        doc: &Document,
        title: &str,
        is_preview: bool,
        cx: &RenderCx<'_>,
    ) -> impl IntoElement {
        let dirty_color = cx.theme().warning;
        let mut content = div().flex().flex_row().items_center().gap_1p5();
        if self.config.show_tab_icons {
            content = content.child(self.document_icon(doc, 14., cx));
        }
        let mut title_el = div().text_xs().line_height(rems(1.0)).whitespace_nowrap();
        if is_preview {
            // Italic marks the tab as ephemeral — the next browsed file replaces it.
            title_el = title_el.italic();
        }
        content = content.child(title_el.child(title.to_string()));
        if self.show_dirty_indicator(doc) {
            content = content.child(div().text_xs().text_color(dirty_color).child("●"));
        }
        content
    }

    fn render_tab_close_button(
        tab_key: u64,
        pane_id: PaneId,
        doc_id: DocumentId,
        inactive_text: creso_kit::Hsla,
        active_text: creso_kit::Hsla,
        hover_surface: creso_kit::Hsla,
        cx: &RenderCx<'_>,
    ) -> impl IntoElement {
        div()
            .id(("tab-close", tab_key))
            .px_1()
            .rounded_sm()
            .text_xs()
            .text_color(inactive_text)
            .hover(move |s| s.bg(hover_surface).text_color(active_text))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.request_close_selected_or_tab(pane_id, doc_id, window, cx);
            }))
            .child("×")
    }

    fn render_drop_zone_overlay(zone: DropZone, cx: &RenderCx<'_>) -> Div {
        let theme = cx.theme();
        let accent = theme.primary;
        let fill = accent.opacity(0.18);
        let label = match zone {
            DropZone::Center => tr!("app.pane.open_here"),
            DropZone::Left => tr!("app.pane.split_left"),
            DropZone::Right => tr!("app.pane.split_right"),
            DropZone::Top => tr!("app.pane.split_above"),
            DropZone::Bottom => tr!("app.pane.split_below"),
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

#[cfg(test)]
mod tests {
    use super::step_horizontal_scroll;

    #[test]
    fn step_horizontal_scroll_clamps_to_valid_range() {
        // No overflow -> always 0.
        assert!((step_horizontal_scroll(0.0, 0.0, -180.0) - 0.0).abs() < f32::EPSILON);
        // Scroll right from 0 by 180px with 300px overflow -> -180.
        assert!((step_horizontal_scroll(0.0, 300.0, -180.0) - (-180.0)).abs() < f32::EPSILON);
        // Scroll right past max -> clamped to -300.
        assert!((step_horizontal_scroll(-180.0, 300.0, -180.0) - (-300.0)).abs() < f32::EPSILON);
        // Scroll back left past 0 -> clamped to 0.
        assert!((step_horizontal_scroll(-100.0, 300.0, 180.0) - 0.0).abs() < f32::EPSILON);
    }
}
