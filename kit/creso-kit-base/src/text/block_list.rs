//! A document in a viewport of its own. Unlike a text view embedded in a row,
//! it can anchor scrolling to a block and rewrap just the rows in view on resize.

use gpui::{
    AnyElement, Bounds, Context, IntoElement, ListAlignment, ListState, ParentElement as _, Pixels,
    Rems, Styled as _, Window, div, list, px,
};

use super::{TextViewState, node::NodeContext, offscreen_blocks::render_block};

#[cfg(test)]
mod tests;

pub(super) struct BlockList {
    rows: ListState,
    max_width: Rems,
    padding: Rems,
}

impl BlockList {
    /// Keep the current row on a live edit, including when the document grows.
    pub(super) fn sync(&self, count: usize) {
        let old = self.rows.item_count();
        if old != count {
            self.rows
                .splice(old.min(count)..old, count.saturating_sub(old));
        }
        if old.min(count) > 0 {
            self.rows.remeasure_items(0..old.min(count));
        }
    }

    /// Selection uses document coordinates, including when a drag crosses the
    /// viewport edge and scrolls the list.
    pub(super) fn content_bounds(&self, mut viewport: Bounds<Pixels>) -> Bounds<Pixels> {
        viewport.origin += self.rows.scroll_px_offset_for_scrollbar();
        viewport.size.height += self.rows.max_offset_for_scrollbar().y;
        viewport
    }
}

impl TextViewState {
    /// Give a full-size text view its own vertical scroll area. The centered
    /// column includes the padding. Each top-level block is a variable-height row.
    pub fn scrollable(mut self, max_width: Rems, padding: Rems) -> Self {
        let count = self.parsed_content.document.blocks.len();
        let rows =
            ListState::new(count, ListAlignment::Top, px(100.)).with_uniform_item_height(px(40.));
        self.block_list = Some(Box::new(BlockList {
            rows,
            max_width,
            padding,
        }));
        self
    }

    pub(super) fn render_blocks(
        &self,
        node_cx: NodeContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let document = &self.parsed_content.document;
        let Some(viewport) = &self.block_list else {
            if let Some(heights) = self.prepare_block_heights(window, cx) {
                return document.render_root_in_view(heights, &node_cx, window, cx);
            }
            return document
                .render_root(&node_cx, window, cx)
                .into_any_element();
        };
        let blocks = document.blocks.clone();
        // Bring an offscreen footnote into layout so its inline can reveal the exact line.
        if let Some(reveal) = &node_cx.reveal {
            let start = reveal.key.block_start();
            if let Some(ix) = blocks.iter().position(|block| {
                block
                    .span()
                    .is_some_and(|span| span.start <= start && start < span.end)
            }) && !viewport.rows.items_near_viewport(px(0.)).contains(&ix)
            {
                viewport.rows.scroll_to_reveal_item(ix);
            }
        }
        let (width, padding) = (viewport.max_width, viewport.padding);
        list(viewport.rows.clone(), move |ix, window, cx| {
            div()
                .w_full()
                .child(
                    div()
                        .w_full()
                        .max_w(width)
                        .mx_auto()
                        .px(padding)
                        .child(render_block(&blocks, ix, &node_cx, window, cx)),
                )
                .into_any_element()
        })
        .size_full()
        .py(padding)
        .into_any_element()
    }
}
