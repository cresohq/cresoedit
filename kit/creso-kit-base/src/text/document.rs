// Modified for creso-kit; see kit/ORIGIN.md.
use gpui::{App, IntoElement, ParentElement as _, SharedString, Window, div};

use std::{collections::HashMap, ops::Range, sync::Arc};

use crate::text::node::{BlockNode, NodeContext, Span};

/// The parsed document AST.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ParsedDocument {
    pub(crate) source: SharedString,
    pub(crate) blocks: Arc<Vec<BlockNode>>,
    /// Where the target of each footnote link was written in the source, by
    /// the fragment the link names (`fn-1`, `fnref-1`, `fnref-1-2`).
    ///
    /// `None` when the source defines no footnote. A Markdown source that
    /// defines one is numbered and paired as a whole, so text appended to it
    /// is parsed together with the rest rather than from the last block.
    pub(crate) footnotes: Option<Arc<HashMap<SharedString, Span>>>,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct NodeRenderOptions {
    pub(crate) ix: usize,
    pub(crate) in_list: bool,
    pub(crate) todo: bool,
    pub(crate) ordered: bool,
    pub(crate) list_start: Option<u32>,
    pub(crate) depth: usize,
    pub(crate) is_last: bool,
    /// Whether this block opens its flow -- the document or a blockquote --
    /// and so takes no gap above it. An HTML block container passes it on to
    /// its own first child.
    pub(crate) is_first: bool,
    /// The previous sibling block, whose own bottom gap counts toward the
    /// gap above a heading or a rule.
    pub(crate) prev: PrevBlock,
}

/// The kind of block before the one being rendered, as far as the gaps of
/// headings and rules care.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PrevBlock {
    #[default]
    Other,
    /// A heading of the given level.
    Heading(u8),
    Rule,
}

/// Where the block at `ix` stands in its flow: whether it is the first block
/// that shows anything, and the visible block before it. Link definitions
/// and other blocks that render nothing are skipped, so a document opening
/// with `[ref]: url` still starts flush.
pub(crate) fn flow_position<B: std::borrow::Borrow<BlockNode>>(
    blocks: &[B],
    ix: usize,
) -> (bool, PrevBlock) {
    let prev = blocks[..ix].iter().rev().map(B::borrow).find(|block| {
        !matches!(
            block,
            BlockNode::Definition { .. } | BlockNode::Break { .. } | BlockNode::Unknown
        )
    });
    match prev {
        None => (true, PrevBlock::Other),
        Some(BlockNode::Heading { level, .. }) => (false, PrevBlock::Heading(*level)),
        Some(BlockNode::HorizontalRule { .. }) => (false, PrevBlock::Rule),
        Some(_) => (false, PrevBlock::Other),
    }
}

impl NodeRenderOptions {
    pub(crate) fn is_last(mut self, is_last: bool) -> Self {
        self.is_last = is_last;
        self
    }
}

impl ParsedDocument {
    /// Whether text appended to this document has to be parsed together
    /// with all of it rather than from its last block: its footnotes are
    /// paired with their references and numbered across the whole source.
    pub(crate) fn parses_whole(&self) -> bool {
        self.footnotes.is_some()
    }

    /// The source a footnote link's target was drawn from, for a link to
    /// `#fragment`.
    pub(crate) fn footnote_target(&self, url: &str) -> Option<Range<usize>> {
        let span = self.footnotes.as_ref()?.get(url.strip_prefix('#')?)?;
        Some(span.start..span.end)
    }

    pub(super) fn text(&self) -> String {
        let mut text = String::new();
        for block in self.blocks.iter() {
            text.push_str(&block.text());
        }
        text
    }

    /// The selected text across all blocks.
    ///
    /// Paint and synchronous Copy project the current gesture onto retained
    /// native layouts. The selection is continuous, so blocks between the
    /// selected ones that report nothing are emitted whole rather than
    /// dropped. `whole` says that the selection covers every block, also one
    /// that was never laid out.
    pub(super) fn selected_text(&self, whole: bool) -> String {
        let painted = self
            .blocks
            .iter()
            .map(|block| block.has_selection())
            .collect::<Vec<_>>();
        let (Some(painted_first), Some(painted_last)) = (
            painted.iter().position(|painted| *painted),
            painted.iter().rposition(|painted| *painted),
        ) else {
            return String::new();
        };

        let last_ix = self.blocks.len().saturating_sub(1);
        let (first, last) = if whole {
            (0, last_ix)
        } else {
            (painted_first, painted_last)
        };

        let mut text = String::new();
        for (ix, block) in self.blocks.iter().enumerate().take(last + 1).skip(first) {
            let selected = block.selected_text();
            if whole && ix != 0 && ix != last_ix {
                text.push_str(&block.text());
            } else if !selected.is_empty() {
                text.push_str(&selected);
            } else if !painted[ix] {
                // Never painted, so it cannot report a selection of its own
                // even though the span covers it. A painted block that came
                // up empty really has nothing selected, and stays empty.
                text.push_str(&block.text());
            }
        }
        text
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn selected_source_range(&self) -> Option<Range<usize>> {
        let mut selected = crate::text::node::SourceRangeSelection::Unselected;
        for block in self.blocks.iter() {
            selected.merge(block.selected_source_range());
        }
        selected.into_range()
    }

    /// Synchronously clear the selection stored in every inline state.
    ///
    /// This mirrors the [`selected_text`](Self::selected_text) traversal so the
    /// stored selection can be cleared without relying on a repaint. Offscreen
    /// views do not repaint, so their `InlineState.selection`
    /// would otherwise retain stale values from the last painted frame.
    pub(super) fn clear_selection(&self) {
        for block in self.blocks.iter() {
            block.clear_selection();
        }
    }

    /// Converts the node to markdown format.
    ///
    /// This is used to generate markdown for test.
    #[cfg(test)]
    pub(crate) fn to_markdown(&self) -> String {
        self.blocks
            .iter()
            .map(|child| child.to_markdown())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub(super) fn render_root(
        &self,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let blocks_len = self.blocks.len();
        div().children(self.blocks.iter().enumerate().map(move |(ix, node)| {
            let is_last = ix + 1 == blocks_len;
            let (is_first, prev) = flow_position(&self.blocks, ix);
            node.render_block(
                NodeRenderOptions {
                    ix,
                    is_last,
                    is_first,
                    prev,
                    ..Default::default()
                },
                node_cx,
                window,
                cx,
            )
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::{PrevBlock, flow_position};
    use crate::text::{format::markdown, node::NodeContext};

    fn positions(source: &str) -> Vec<(bool, PrevBlock)> {
        let document = markdown::parse(source, &mut NodeContext::default()).unwrap();
        (0..document.blocks.len())
            .map(|ix| flow_position(&document.blocks, ix))
            .collect()
    }

    #[test]
    fn flow_position_skips_blocks_that_render_nothing() {
        // The definition renders nothing, so the heading still opens the flow.
        let flow = positions("[ref]: https://example.com\n\n# Title\n\ntext");
        assert_eq!(flow[1], (true, PrevBlock::Other));
        assert_eq!(flow[2], (false, PrevBlock::Heading(1)));
    }

    #[test]
    fn flow_position_reports_the_previous_heading_or_rule() {
        let flow = positions("text\n\n## A\n\n---\n\n### B");
        assert_eq!(
            flow,
            [
                (true, PrevBlock::Other),
                (false, PrevBlock::Other),
                (false, PrevBlock::Heading(2)),
                (false, PrevBlock::Rule),
            ]
        );
    }
}
