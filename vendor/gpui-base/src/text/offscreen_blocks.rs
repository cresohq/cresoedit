//! CresoEdit patch: laying out only the blocks in view of a document that is a row of a `list`.
//!
//! A view that fits its content draws every block on every frame it changes. For a streamed
//! answer that means laying out and painting all of it again for each piece of text, though only
//! its end is in view: the longer the answer, the slower each update.
//!
//! With [`super::TextView::skip_offscreen_blocks`], each block's height is remembered once it was
//! laid out ([`BlockHeights`]). From then on, consecutive blocks with a known height are one
//! element ([`BlockRun`]) that takes up their space and, once it knows where it is, lays out and
//! paints those the content mask shows.
//!
//! Such a row must not be kept by its list's scroll layer, which would go on showing only the
//! blocks that were in view when it was painted. Listening to the prepainted children, which is
//! how the heights are measured, keeps a list off its layer (`note_uncarried` in `gpui-fast`).
//! Laying out the few blocks in view costs less than the layer, which replays all of the row.

use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ParentElement as _, Pixels, Style, TextStyle,
    Window, div, point, px, relative, size,
};

use super::{
    TextViewState, TextViewStyle,
    document::{NodeRenderOptions, ParsedDocument, flow_position},
    node::{BlockNode, NodeContext, Paragraph},
};
use crate::{TypographyTokens, theme::ActiveTheme as _};

/// How far a block may come out from its remembered height by rounding to device pixels.
const HEIGHT_TOLERANCE: Pixels = px(1.);

/// The heights of a document's first blocks, shared with the elements that measure them.
pub(super) type SharedBlockHeights = Rc<RefCell<BlockHeights>>;

/// What the blocks' heights depend on besides their text.
#[derive(Clone)]
pub(super) struct LayoutContext {
    row_width: Pixels,
    text_style: TextStyle,
    rem_size: Pixels,
    scale_factor: f32,
    style: Arc<TextViewStyle>,
    /// The fonts of the theme, which code is drawn in.
    typography: TypographyTokens,
    code_block_actions: bool,
}

impl LayoutContext {
    /// The context of this frame, or `None` when the view is not in a list row of known width.
    pub(super) fn new(
        style: &Arc<TextViewStyle>,
        code_block_actions: bool,
        window: &Window,
        cx: &App,
    ) -> Option<Self> {
        Some(Self {
            row_width: list_row_width(window)?,
            text_style: window.text_style(),
            rem_size: window.rem_size(),
            scale_factor: window.scale_factor(),
            style: style.clone(),
            typography: cx.theme().tokens.typography,
            code_block_actions,
        })
    }

    /// The style is compared by value when the pointers differ, which happens once when heights
    /// moved to another state ([`TextViewState::set_measured_blocks`]).
    fn lays_out_like(&self, other: &Self) -> bool {
        self.row_width == other.row_width
            && self.rem_size == other.rem_size
            && self.scale_factor == other.scale_factor
            && self.code_block_actions == other.code_block_actions
            && (Arc::ptr_eq(&self.style, &other.style) || self.style == other.style)
            && self.text_style == other.text_style
            && self.typography == other.typography
    }
}

/// The heights of the first blocks of a document, as laid out in one [`LayoutContext`].
#[derive(Clone, Default)]
pub(super) struct BlockHeights {
    context: Option<LayoutContext>,
    /// `None` for a block that is always laid out (see [`keeps_height`]).
    heights: Vec<Option<Pixels>>,
}

impl BlockHeights {
    pub(super) fn clear(&mut self) {
        self.heights.clear();
    }

    /// Forgets the heights of the blocks from `count` on.
    pub(super) fn truncate(&mut self, count: usize) {
        self.heights.truncate(count);
    }

    /// Forgets the heights when they were not measured in `context`.
    pub(super) fn prepare(&mut self, context: LayoutContext) {
        if !(self.context.as_ref()).is_some_and(|previous| previous.lays_out_like(&context)) {
            self.heights.clear();
        }
        self.context = Some(context);
    }

    /// Remembers the height of the block at `ix`, unless it is known or a block before it is not.
    fn note(&mut self, ix: usize, height: impl FnOnce() -> Option<Pixels>) {
        if ix == self.heights.len() {
            self.heights.push(height());
        }
    }
}

/// The block heights a view remembered, kept by a host that drops the view's state and makes
/// another one for the same text later. It holds none of the text.
#[derive(Clone)]
pub struct MeasuredBlocks(BlockHeights);

impl std::fmt::Debug for MeasuredBlocks {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (formatter.debug_struct("MeasuredBlocks"))
            .field("heights", &self.0.heights)
            .finish_non_exhaustive()
    }
}

impl TextViewState {
    /// The block heights remembered with [`super::TextView::skip_offscreen_blocks`].
    pub fn measured_blocks(&self) -> MeasuredBlocks {
        MeasuredBlocks(self.block_heights.borrow().clone())
    }

    /// Takes over the heights another state measured for the same text, so the next layout only
    /// lays out the blocks in view. Call it once the text is parsed: a parse forgets all heights.
    /// They are not used when the width, the fonts or the style changed since.
    pub fn set_measured_blocks(&mut self, blocks: MeasuredBlocks) {
        let MeasuredBlocks(mut heights) = blocks;
        // The last block is never remembered, and a run must not reach past the document.
        heights.truncate(self.parsed_content.document.blocks.len().saturating_sub(1));
        *self.block_heights.borrow_mut() = heights;
    }

    /// Whether text of this view is selected or being selected, alone or as part of a selection
    /// over several views. A host that drops states out of view must keep such a state.
    pub fn is_in_selection(&self, cx: &App) -> bool {
        self.is_selecting
            || self.has_view_selection()
            || self.selection_adapter.has_selected_range(cx)
    }
}

/// Whether a block is as tall when it is laid out again as it was before: it holds text only, and
/// nothing that loads or that the application draws.
fn keeps_height(block: &BlockNode) -> bool {
    let text_only = |paragraph: &Paragraph| {
        (paragraph.children().iter())
            .all(|inline| inline.as_image().is_none() && inline.as_custom().is_none())
    };
    match block {
        BlockNode::Root { children, .. }
        | BlockNode::Blockquote { children, .. }
        | BlockNode::List { children, .. }
        | BlockNode::ListItem { children, .. } => children.iter().all(keeps_height),
        BlockNode::Paragraph(paragraph)
        | BlockNode::Heading {
            children: paragraph,
            ..
        } => text_only(paragraph),
        BlockNode::Table(table) => (table.children.iter())
            .flat_map(|row| &row.children)
            .all(|cell| text_only(&cell.children)),
        BlockNode::CodeBlock(_)
        | BlockNode::Break { .. }
        | BlockNode::HorizontalRule { .. }
        | BlockNode::Definition { .. }
        | BlockNode::Unknown => true,
        BlockNode::Surface { .. } | BlockNode::Custom { .. } => false,
    }
}

impl ParsedDocument {
    /// Like [`Self::render_root`] without a list, but blocks whose height is known are only laid
    /// out where they are in view.
    pub(super) fn render_root_in_view(
        &self,
        heights: SharedBlockHeights,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let mut children = Vec::new();
        // The blocks each child holds.
        let mut spans: Vec<Range<usize>> = Vec::new();
        let mut ix = 0;
        while ix < self.blocks.len() {
            let known: Vec<Pixels> = (heights.borrow().heights.iter().skip(ix))
                .map_while(|height| *height)
                .collect();
            let end = ix + known.len().max(1);
            if known.is_empty() {
                children.push(render_block(&self.blocks, ix, node_cx, window, cx));
            } else {
                children.push(
                    BlockRun {
                        blocks: self.blocks.clone(),
                        first: ix,
                        heights: known,
                        node_cx: node_cx.clone(),
                        shared: heights.clone(),
                    }
                    .into_any_element(),
                );
            }
            spans.push(ix..end);
            ix = end;
        }

        let blocks = self.blocks.clone();
        // The listener also keeps the list off its scroll layer; see the module's documentation.
        div()
            .on_children_prepainted(move |bounds, _, _| {
                let mut heights = heights.borrow_mut();
                // From one block's top to the next one's, so the rounded positions of the blocks
                // add up. The last block has none, and changes with the next text.
                for (span, pair) in spans.iter().zip(bounds.windows(2)) {
                    let [block, next] = pair else { continue };
                    if span.len() == 1 {
                        heights.note(span.start, || {
                            (blocks.get(span.start).is_some_and(keeps_height))
                                .then(|| next.top() - block.top())
                        });
                    }
                }
            })
            .children(children)
            .into_any_element()
    }
}

fn render_block(
    blocks: &[BlockNode],
    ix: usize,
    node_cx: &NodeContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (is_first, prev) = flow_position(blocks, ix);
    blocks[ix].render_block(
        NodeRenderOptions {
            ix,
            is_last: ix + 1 == blocks.len(),
            is_first,
            prev,
            ..Default::default()
        },
        node_cx,
        window,
        cx,
    )
}

/// Consecutive blocks of known height, of which only those in view are laid out and painted.
struct BlockRun {
    blocks: Arc<Vec<BlockNode>>,
    first: usize,
    heights: Vec<Pixels>,
    node_cx: NodeContext,
    shared: SharedBlockHeights,
}

impl Element for BlockRun {
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let height = (self.heights.iter()).fold(px(0.), |sum, height| sum + *height);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = height.into();
        style.flex_shrink = 0.;
        (request_unretained_layout(style, window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let view = window.content_mask().bounds;
        let available = size(
            AvailableSpace::Definite(bounds.size.width),
            AvailableSpace::MinContent,
        );
        let mut elements = Vec::new();
        let mut bottom = bounds.top();
        for (offset, height) in self.heights.iter().enumerate() {
            let top = bottom;
            bottom = top + *height;
            if bottom <= view.top() || top >= view.bottom() {
                continue;
            }
            let ix = self.first + offset;
            let mut element = render_block(&self.blocks, ix, &self.node_cx, window, cx);
            let laid_out = layout_as_keyed_root(&mut element, ix, available, window, cx);
            if (laid_out.height - *height).abs() > HEIGHT_TOLERANCE {
                // Something the height depends on changed unnoticed: measure from here again.
                self.shared.borrow_mut().truncate(ix);
                window.request_animation_frame();
            }
            element.prepaint_at(point(bounds.left(), top), window, cx);
            elements.push(element);
        }
        elements
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        elements: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for element in elements {
            element.paint(window, cx);
        }
    }
}

#[cfg(feature = "gpui-fast")]
fn list_row_width(window: &Window) -> Option<Pixels> {
    window.list_row_width()
}

#[cfg(feature = "gpui-fast")]
fn request_unretained_layout(style: Style, window: &mut Window, cx: &mut App) -> LayoutId {
    window.request_unretained_layout(style, cx)
}

#[cfg(feature = "gpui-fast")]
fn layout_as_keyed_root(
    element: &mut AnyElement,
    index: usize,
    available: gpui::Size<AvailableSpace>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Size<Pixels> {
    window.layout_as_keyed_root(element, index, available, cx)
}

// GPUI without the retained renderer does not tell a row its width, so every block is drawn.
#[cfg(not(feature = "gpui-fast"))]
fn list_row_width(_: &Window) -> Option<Pixels> {
    None
}

#[cfg(not(feature = "gpui-fast"))]
fn request_unretained_layout(style: Style, window: &mut Window, cx: &mut App) -> LayoutId {
    window.request_layout(style, [], cx)
}

#[cfg(not(feature = "gpui-fast"))]
fn layout_as_keyed_root(
    element: &mut AnyElement,
    _: usize,
    available: gpui::Size<AvailableSpace>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Size<Pixels> {
    element.layout_as_root(available, window, cx)
}
