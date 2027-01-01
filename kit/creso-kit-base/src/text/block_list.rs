//! A document in a viewport of its own. Unlike a text view embedded in a row,
//! it can anchor scrolling to a block and rewrap just the rows in view on resize.

use gpui::{
    AnyElement, Bounds, Context, IntoElement, ListAlignment, ListState, ParentElement as _, Pixels,
    Rems, Styled as _, Window, div, list, px,
};

use super::{
    TextViewState,
    node::{BlockNode, NodeContext},
    offscreen_blocks::render_block,
    range_highlight::PendingReveal,
};

#[cfg(test)]
mod tests;

pub(super) struct BlockList {
    rows: ListState,
    max_width: Rems,
    padding: Rems,
    /// Where [`TextViewState::scroll_to_source`] goes once the text is parsed.
    target: Option<usize>,
}

/// The block that shows the source from `offset` on, and how far down in it that source starts,
/// from 0 to 1. Estimated from the lines, as the block has no layout yet.
fn position_of_source(source: &str, blocks: &[BlockNode], offset: usize) -> Option<(usize, f32)> {
    let (ix, span) = blocks
        .iter()
        .enumerate()
        .filter_map(|(ix, block)| Some((ix, block.span()?)))
        .find(|(_, span)| offset < span.end)?;
    let rows = |text: &str| -> usize {
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| 1 + line.len() / 90)
            .sum()
    };
    let above = source.get(span.start..offset.max(span.start))?;
    let all = source.get(span.start..span.end)?;
    Some((ix, rows(above) as f32 / rows(all).max(1) as f32))
}

impl BlockList {
    /// Keep the current row on a live edit, including when the document grows.
    fn sync(&self, count: usize) {
        let old = self.rows.item_count();
        if old == 0 {
            // A splice would keep the end of the empty list in view, which is the end of the text.
            self.rows.reset(count);
            return;
        }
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
            target: None,
        }));
        self
    }

    /// Scrolls a [`Self::scrollable`] view to what is rendered from byte `offset` of its source,
    /// as soon as a pending parse is done. Does nothing behind the end of the text.
    pub fn scroll_to_source(&mut self, offset: usize, cx: &mut Context<Self>) {
        let parsing = self.is_parsing();
        let Some(list) = &mut self.block_list else {
            return;
        };
        list.target = Some(offset);
        if !parsing {
            self.scroll_to_target(cx);
            cx.notify();
        }
    }

    /// Where the source of the block at the top of a [`Self::scrollable`] view starts.
    #[cfg(any(test, feature = "test-support"))]
    pub fn source_at_top(&self) -> Option<usize> {
        let top = self.block_list.as_ref()?.rows.logical_scroll_top();
        let block = self.parsed_content.document.blocks.get(top.item_ix)?;
        Some(block.span()?.start)
    }

    /// Carries out a waiting [`Self::scroll_to_source`].
    pub(super) fn scroll_to_target(&mut self, cx: &Context<Self>) {
        let Some(list) = &mut self.block_list else {
            return;
        };
        let Some(offset) = list.target.take() else {
            return;
        };
        let document = &self.parsed_content.document;
        let Some((ix, fraction)) = position_of_source(&document.source, &document.blocks, offset)
        else {
            return;
        };
        list.rows.scroll_to_fraction(ix, fraction);
        // The estimate can miss the line in a long block, so make sure that it is in view.
        let block_span = document.blocks.get(ix).and_then(BlockNode::span);
        self.pending_reveal = block_span.filter(|_| fraction > 0.).and_then(|span| {
            let text = self.rendered_text();
            let start = text.range_for_source(offset..span.end)?.start;
            PendingReveal::new(&text, &(start..start), cx.background_executor().now())
        });
    }

    /// Takes over the number of blocks of a new document.
    pub(super) fn sync_block_list(&self, count: usize) {
        if let Some(list) = &self.block_list {
            list.sync(count);
        }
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
