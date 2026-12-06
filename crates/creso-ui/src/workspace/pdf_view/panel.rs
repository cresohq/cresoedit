//! The Pages panel: thumbnails (rendered only while visible, through the same session and
//! cache), multi-page selection, and drag-and-drop reordering.

use std::ops::Range;

use creso_core::DocumentId;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ObjectFit, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, div, img, prelude::FluentBuilder as _, px, rgb, uniform_list,
};

use super::PdfView;
use super::cache::BitmapKey;
use crate::split_view::DragBadgeView;

/// Width of the panel and the thumbnail box inside each row.
pub(super) const PANEL_WIDTH: f32 = 148.0;
const THUMB_WIDTH: f32 = 108.0;
const THUMB_HEIGHT: f32 = 128.0;
const ROW_HEIGHT: f32 = 156.0;

/// Pages being dragged in the panel of one tab.
#[derive(Debug, Clone)]
pub(super) struct DraggedPages {
    doc_id: DocumentId,
    indices: Vec<usize>,
}

impl PdfView {
    /// Zoom of a thumbnail for display page `index` (fits the thumbnail box).
    pub(super) fn thumbnail_zoom(&self, index: usize) -> f32 {
        self.display_sizes().get(index).map_or(0.1, |size| {
            (THUMB_WIDTH / size.width).min(THUMB_HEIGHT / size.height)
        })
    }

    /// Thumbnail cache key for display page `index`.
    pub(super) fn thumbnail_key(&self, index: usize) -> Option<BitmapKey> {
        let entry = self.edits.pages().get(index)?;
        let scale = self.thumbnail_zoom(index) * self.view.scale_factor.max(1.0);
        Some(BitmapKey {
            session: self.session,
            source: entry.source,
            rotation: entry.rotation,
            scale_milli: format!("{:.0}", scale * 1000.0).parse().unwrap_or(100),
            tile: None,
        })
    }

    pub(super) fn render_panel(&self, cx: &Context<'_, Self>) -> AnyElement {
        let theme = cx.theme();
        div()
            .id(("pdf-panel", self.doc_id.raw()))
            .w(px(PANEL_WIDTH))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .child(
                uniform_list(
                    ("pdf-thumbnails", self.doc_id.raw()),
                    self.edits.pages().len(),
                    cx.processor(|view, range: Range<usize>, _, cx| {
                        if view.chrome.panel_range != range {
                            view.chrome.panel_range = range.clone();
                            view.request_visible(cx);
                        }
                        range
                            .map(|index| view.render_thumbnail(index, cx))
                            .collect()
                    }),
                )
                .size_full(),
            )
            .into_any_element()
    }

    fn render_thumbnail(&self, index: usize, cx: &Context<'_, Self>) -> AnyElement {
        let theme = cx.theme();
        let selected = self.selected_pages.contains(&index);
        let zoom = self.thumbnail_zoom(index);
        let (width, height) = self
            .display_sizes()
            .get(index)
            .map_or((THUMB_WIDTH, THUMB_HEIGHT), |size| {
                (size.width * zoom, size.height * zoom)
            });
        let image = self
            .thumbnail_key(index)
            .and_then(|key| self.cache.get(&key));
        let dragged = DraggedPages {
            doc_id: self.doc_id,
            indices: if selected {
                self.selected_pages.iter().copied().collect()
            } else {
                vec![index]
            },
        };
        let label = if dragged.indices.len() > 1 {
            format!("{} pages", dragged.indices.len())
        } else {
            format!("Page {}", index + 1)
        };
        let doc_id = self.doc_id;
        let drop_color = theme.primary;
        div()
            .id(("pdf-thumbnail", index))
            .h(px(ROW_HEIGHT))
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .when(selected, |row| row.bg(theme.selection.opacity(0.5)))
            .child(
                div()
                    .relative()
                    .w(px(width))
                    .h(px(height))
                    .bg(rgb(0x00FF_FFFF))
                    .border_1()
                    .border_color(if selected {
                        theme.primary
                    } else {
                        theme.border
                    })
                    .children(image.map(|image| {
                        img(image)
                            .absolute()
                            .left_0()
                            .top_0()
                            .size_full()
                            .object_fit(ObjectFit::Fill)
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("{}", index + 1)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.focus(window, cx);
                    this.click_thumbnail(index, event, cx);
                }),
            )
            .on_drag(dragged, move |_, _, _, cx| {
                let label = label.clone();
                cx.new(|_| DragBadgeView::new(label))
            })
            .drag_over::<DraggedPages>(move |style, _, _, _| {
                style.border_t_2().border_color(drop_color)
            })
            .on_drop(cx.listener(move |this, drag: &DraggedPages, _, cx| {
                if drag.doc_id == doc_id {
                    this.drop_pages(&drag.indices, index, cx);
                }
            }))
            .into_any_element()
    }

    fn click_thumbnail(
        &mut self,
        index: usize,
        event: &MouseDownEvent,
        cx: &mut Context<'_, Self>,
    ) {
        if event.click_count >= 2 {
            self.go_to_page(index, cx);
            return;
        }
        if event.modifiers.secondary(cx) {
            if !self.selected_pages.remove(&index) {
                self.selected_pages.insert(index);
            }
        } else if event.modifiers.shift
            && let Some(anchor) = self.selected_pages.iter().next().copied()
        {
            let (from, to) = (anchor.min(index), anchor.max(index));
            self.selected_pages = (from..=to).collect();
        } else {
            self.selected_pages = std::iter::once(index).collect();
            self.go_to_page(index, cx);
        }
        cx.notify();
    }

    /// Moves dragged pages before `target`, or after it when dragging downward.
    fn drop_pages(&mut self, indices: &[usize], target: usize, cx: &mut Context<'_, Self>) {
        if !self.editable() || indices.contains(&target) {
            return;
        }
        let insert_at = if indices.iter().all(|index| *index < target) {
            target + 1
        } else {
            target
        };
        if self.edits.move_pages(indices, insert_at).is_ok() {
            let moved = indices.len();
            let start = insert_at - indices.iter().filter(|index| **index < insert_at).count();
            self.selected_pages = (start..start + moved).collect();
            let selected = std::mem::take(&mut self.selected_pages);
            self.after_edit(cx);
            self.selected_pages = selected;
        }
    }
}
