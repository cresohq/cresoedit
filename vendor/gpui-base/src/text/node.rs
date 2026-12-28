use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex, OnceLock},
};

use gpui::{
    AnyElement, App, Axis, Bounds, DefiniteLength, Div, Element, ElementId, FontStyle, FontWeight,
    GlobalElementId, HighlightStyle, Hsla, Image, ImageFormat, ImageSource, InspectorElementId,
    InteractiveElement as _, IntoElement, IsZero as _, LayoutId, Overflow, ParentElement, Pixels,
    Refineable as _, Rems, ScrollHandle, SharedString, SharedUri, StatefulInteractiveElement,
    StyleRefinement, Styled, TextAlign, TextStyleRefinement, WhiteSpace, Window, div, img,
    prelude::FluentBuilder as _, px, relative, rems,
};
use markdown::mdast;

use crate::{
    GlobalState, ScrollableMask, Scrollbar, StyledExt, h_flex,
    scrollable_mask::horizontal_scroll_area,
    text::{
        CodeBlockActionsFn, CodeBlockHighlighterFn, LinkClickHandlerFn,
        document::{NodeRenderOptions, PrevBlock, flow_position},
        inline::{
            Inline, InlineHighlight, InlineState, code_insets, combine_highlights, text_runs,
            text_size_ranges,
        },
        inline_flow::{InlineFlow, InlineFlowItem, slice_ranges},
        range_highlight::{RevealAt, RevealRequest},
        text_leaf::TextLeafKey,
    },
    theme::ActiveTheme as _,
};

use super::{
    TextViewStyle,
    utils::{data_url_image, list_item_prefix},
};

const CHECK_SVG_LIGHT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none"><path d="m3.25 8.25 3 3 6.5-7" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;
const CHECK_SVG_DARK: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none"><path d="m3.25 8.25 3 3 6.5-7" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#;

/// The block-level nodes.
///
/// This is the document tree TextView renders. Together with
/// [`editor_host`](super::editor_host) it is also the hand-over type for
/// external editors: they build the tree, render it with
/// [`BlockNode::render`] and read geometry back per leaf.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum BlockNode {
    /// Something like a Div container in HTML.
    Root {
        children: Vec<BlockNode>,
        /// The `align` of an HTML block (`<p align="center">`), which lines
        /// up the text inside it. `None` keeps the surrounding alignment.
        align: Option<TextAlign>,
        /// Whether its children are indented, as an HTML `<dd>` is.
        indent: bool,
        span: Option<Span>,
    },
    Paragraph(Paragraph),
    Heading {
        level: u8,
        children: Paragraph,
        span: Option<Span>,
    },
    Blockquote {
        children: Vec<BlockNode>,
        span: Option<Span>,
    },
    List {
        /// Only contains ListItem, others will be ignored
        children: Vec<BlockNode>,
        ordered: bool,
        /// The first ordinal for an ordered list. HTML lists leave this unset.
        start: Option<u32>,
        span: Option<Span>,
    },
    ListItem {
        children: Vec<BlockNode>,
        spread: bool,
        /// Whether the list item is checked, if None, it's not a checkbox
        checked: Option<bool>,
        /// The source of a Markdown task item's `[ ]` / `[x]` marker.
        span: Option<Span>,
    },
    CodeBlock(CodeBlock),
    Table(Table),
    Break {
        html: bool,
        span: Option<Span>,
    },
    HorizontalRule {
        span: Option<Span>,
    },
    /// Use for to_markdown get raw definition
    Definition {
        identifier: SharedString,
        url: SharedString,
        title: Option<SharedString>,
        span: Option<Span>,
    },
    Unknown,
}

/// A table cell, laid out as its content. Text painted inside it knows its
/// cell, so a drag that starts in the cell selects only in that cell.
struct TableCellElement(AnyElement);

impl Element for TableCellElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
    ) -> (LayoutId, ()) {
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // Prepaint runs for the whole window before any text paints, so the
        // cell that holds the anchor is known to all text, in every view.
        if let Some(view) = GlobalState::global(cx).text_view_state() {
            view.read(cx)
                .selection_adapter
                .record_table_cell(bounds, cx);
        }
        GlobalState::global(cx).push_table_cell(bounds);
        self.0.prepaint(window, cx);
        GlobalState::global(cx).pop_table_cell();
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        GlobalState::global(cx).push_table_cell(bounds);
        self.0.paint(window, cx);
        GlobalState::global(cx).pop_table_cell();
    }
}

#[derive(Clone, Copy)]
enum BlockTextKind {
    All,
    Selected,
}

impl BlockNode {
    pub(super) fn is_list_item(&self) -> bool {
        matches!(self, Self::ListItem { .. })
    }

    /// Combine all children, omitting the empt parent nodes.
    pub(super) fn compact(self) -> BlockNode {
        match self {
            Self::Root {
                mut children,
                align: None,
                indent: false,
                ..
            } if children.len() == 1 => children.remove(0).compact(),
            _ => self,
        }
    }

    /// Get the span of the node.
    pub fn span(&self) -> Option<Span> {
        match self {
            BlockNode::Root { span, .. } => *span,
            BlockNode::Paragraph(paragraph) => paragraph.span,
            BlockNode::Heading { span, .. } => *span,
            BlockNode::Blockquote { span, .. } => *span,
            BlockNode::List { span, .. } => *span,
            BlockNode::ListItem { span, .. } => *span,
            BlockNode::CodeBlock(code_block) => code_block.span,
            BlockNode::Table(table) => table.span,
            BlockNode::Break { span, .. } => *span,
            BlockNode::HorizontalRule { span, .. } => *span,
            BlockNode::Definition { span, .. } => *span,
            BlockNode::Unknown { .. } => None,
        }
    }

    pub(super) fn text(&self) -> String {
        self.text_by_kind(BlockTextKind::All)
    }

    /// The selected text within this block.
    pub(super) fn selected_text(&self) -> String {
        self.text_by_kind(BlockTextKind::Selected)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn selected_source_range(&self) -> SourceRangeSelection {
        let mut selected = SourceRangeSelection::Unselected;
        match self {
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => {
                for child in children {
                    selected.merge(child.selected_source_range());
                }
            }
            BlockNode::Paragraph(paragraph) => selected = paragraph.selected_source_range(),
            BlockNode::Heading { children, .. } => selected = children.selected_source_range(),
            BlockNode::Table(table) => {
                for row in &table.children {
                    for cell in &row.children {
                        selected.merge(cell.children.selected_source_range());
                    }
                }
            }
            BlockNode::CodeBlock(code_block) => selected = code_block.selected_source_range(),
            BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown => {}
        }
        selected
    }

    fn text_by_kind(&self, kind: BlockTextKind) -> String {
        let mut text = String::new();
        match self {
            BlockNode::Root { children, .. } => {
                let block_text = Self::children_text(children, kind);
                if !block_text.is_empty() {
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::Paragraph(paragraph) => {
                let block_text = match kind {
                    BlockTextKind::All => paragraph.text(),
                    BlockTextKind::Selected => paragraph.selected_text(),
                };
                if !block_text.is_empty() {
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::Heading { children, .. } => {
                let block_text = match kind {
                    BlockTextKind::All => children.text(),
                    BlockTextKind::Selected => children.selected_text(),
                };
                if !block_text.is_empty() {
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::List { children, .. } | BlockNode::ListItem { children, .. } => {
                text.push_str(&Self::children_text(children, kind));
            }
            BlockNode::Blockquote { children, .. } => {
                let block_text = Self::children_text(children, kind);

                if !block_text.is_empty() {
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::Table(table) => {
                let mut block_text = String::new();
                for row in table.children.iter() {
                    let mut row_texts = vec![];
                    for cell in row.children.iter() {
                        match kind {
                            BlockTextKind::All => row_texts.push(cell.children.text()),
                            // A cell with nothing selected adds nothing,
                            // so a selection in one cell copies only its text.
                            BlockTextKind::Selected => {
                                let selected = cell.children.selected_text();
                                if !selected.is_empty() {
                                    row_texts.push(selected);
                                }
                            }
                        }
                    }
                    if !row_texts.is_empty() {
                        block_text.push_str(&row_texts.join(" "));
                        block_text.push('\n');
                    }
                }

                if !block_text.is_empty() {
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::CodeBlock(code_block) => {
                let block_text = match kind {
                    BlockTextKind::All => code_block.text(),
                    BlockTextKind::Selected => code_block.selected_text(),
                };
                if !block_text.is_empty() {
                    text.push_str(&block_text);
                    text.push('\n');
                }
            }
            BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown { .. } => {}
        }

        text
    }

    fn children_text(children: &[BlockNode], kind: BlockTextKind) -> String {
        let mut text = String::new();
        for child in children.iter() {
            text.push_str(&child.text_by_kind(kind));
        }

        text
    }

    /// Synchronously clear the selection stored in every inline state.
    ///
    /// Mirrors the [`selected_text`](Self::selected_text) traversal so the
    /// selection can be cleared without relying on a repaint.
    /// Whether this block carries a selection, even an empty one.
    ///
    /// A block only learns its selection when it is painted, so this doubles as
    /// "this block was on screen while the selection was made". An empty
    /// selection is the caret left by the press that started the drag, which is
    /// why it counts (see [`ParsedDocument::selected_text`]).
    pub(super) fn has_selection(&self) -> bool {
        match self {
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => {
                children.iter().any(|child| child.has_selection())
            }
            BlockNode::Paragraph(paragraph) => paragraph.has_selection(),
            BlockNode::Heading { children, .. } => children.has_selection(),
            BlockNode::Table(table) => table.children.iter().any(|row| {
                row.children
                    .iter()
                    .any(|cell| cell.children.has_selection())
            }),
            BlockNode::CodeBlock(code_block) => code_block.has_selection(),
            BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown { .. } => false,
        }
    }

    pub(super) fn clear_selection(&self) {
        match self {
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => {
                for child in children.iter() {
                    child.clear_selection();
                }
            }
            BlockNode::Paragraph(paragraph) => paragraph.clear_selection(),
            BlockNode::Heading { children, .. } => children.clear_selection(),
            BlockNode::Table(table) => {
                for row in table.children.iter() {
                    for cell in row.children.iter() {
                        cell.children.clear_selection();
                    }
                }
            }
            BlockNode::CodeBlock(code_block) => code_block.clear_selection(),
            BlockNode::Definition { .. }
            | BlockNode::Break { .. }
            | BlockNode::HorizontalRule { .. }
            | BlockNode::Unknown { .. } => {}
        }
    }
}

#[allow(unused)]
#[derive(Debug, Default, Clone, PartialEq)]
pub struct LinkMark {
    pub url: SharedString,
    /// Optional identifier for footnotes.
    pub identifier: Option<SharedString>,
    pub title: Option<SharedString>,
}

/// Baseline adjustment for spans marked `<sup>` or `<sub>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextScript {
    Super,
    Sub,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct TextMark {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub underline: bool,
    pub code: bool,
    /// Highlight (`<mark>`) the text with this background color.
    ///
    /// `None` means the text is not highlighted.
    pub highlight: Option<Hsla>,
    pub link: Option<LinkMark>,
    pub script: Option<TextScript>,
}

impl TextMark {
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    pub fn strikethrough(mut self) -> Self {
        self.strikethrough = true;
        self
    }

    pub fn underline(mut self) -> Self {
        self.underline = true;
        self
    }

    pub fn code(mut self) -> Self {
        self.code = true;
        self
    }

    /// Mark the text as highlighted (`<mark>`) with the given background color.
    pub fn highlight(mut self, color: Hsla) -> Self {
        self.highlight = Some(color);
        self
    }

    pub fn link(mut self, link: impl Into<LinkMark>) -> Self {
        self.link = Some(link.into());
        self
    }

    pub fn superscript(mut self) -> Self {
        self.script = Some(TextScript::Super);
        self
    }

    pub fn subscript(mut self) -> Self {
        self.script = Some(TextScript::Sub);
        self
    }

    pub fn merge(&mut self, other: TextMark) {
        self.bold |= other.bold;
        self.italic |= other.italic;
        self.strikethrough |= other.strikethrough;
        self.underline |= other.underline;
        self.code |= other.code;
        if other.highlight.is_some() {
            self.highlight = other.highlight;
        }
        if let Some(link) = other.link {
            self.link = Some(link);
        }
        if self.script.is_none() {
            self.script = other.script;
        }
    }
}

/// The bytes
#[derive(Debug, Default, Copy, Clone, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// The vertical position of an inline image in its line, named after the CSS
/// `vertical-align` keywords.
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub enum VerticalAlign {
    /// The image bottom sits on the text baseline, as in browsers.
    #[default]
    Baseline,
    /// The image is centered on the text line.
    Middle,
    /// The image top lines up with the top of the text.
    TextTop,
    /// The image top lines up with the top of the line.
    Top,
    /// The image bottom lines up with the bottom of the line.
    Bottom,
}

impl VerticalAlign {
    /// Parses the legacy HTML `<img align>` attribute, mapped as the HTML
    /// standard's rendering section does. Horizontal values return `None`.
    pub fn from_html_align(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "baseline" | "bottom" => Some(Self::Baseline),
            "middle" | "absmiddle" | "center" | "abscenter" => Some(Self::Middle),
            "texttop" => Some(Self::TextTop),
            "top" => Some(Self::Top),
            "absbottom" => Some(Self::Bottom),
            _ => None,
        }
    }
}

#[allow(unused)]
#[derive(Default, Clone)]
pub struct ImageNode {
    pub url: SharedUri,
    pub link: Option<LinkMark>,
    pub title: Option<SharedString>,
    pub alt: Option<SharedString>,
    pub width: Option<DefiniteLength>,
    pub height: Option<DefiniteLength>,
    /// How the image sits against the text line, like CSS `vertical-align`.
    pub vertical_align: VerticalAlign,
    pub(crate) span: Option<Span>,
    /// The image a `data:` URL carries, decoded on first render and kept for
    /// the node's lifetime so it is not decoded again every frame.
    pub(super) embedded: OnceLock<Option<Arc<Image>>>,
}

impl ImageNode {
    pub fn title(&self) -> String {
        self.title
            .clone()
            .unwrap_or_else(|| self.alt.clone().unwrap_or_default())
            .to_string()
    }

    /// The [`ImageSource`] to render, without granting implicit filesystem
    /// access.
    ///
    /// A `data:` URL carries its image inline, so it is decoded here rather
    /// than handed to GPUI's resource loader, which only fetches over HTTP.
    /// Every other document-provided value remains URI-backed, including
    /// `file://` and scheme-less strings.
    pub(super) fn source(&self) -> ImageSource {
        #[cfg(test)]
        if let Some(source) = crate::test_support::image_override() {
            return source;
        }
        match self.embedded.get_or_init(|| data_url_image(&self.url)) {
            Some(image) => ImageSource::Image(image.clone()),
            None => self.url.clone().into(),
        }
    }
}

impl std::fmt::Debug for ImageNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageNode")
            .field("url", &self.url)
            .field("link", &self.link)
            .field("title", &self.title)
            .field("alt", &self.alt)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("vertical_align", &self.vertical_align)
            .field("span", &self.span)
            .finish()
    }
}

impl PartialEq for ImageNode {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url
            && self.link == other.link
            && self.title == other.title
            && self.alt == other.alt
            && self.width == other.width
            && self.height == other.height
            && self.vertical_align == other.vertical_align
            && self.span == other.span
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SourceSegment {
    pub(crate) rendered: Range<usize>,
    pub(crate) source: Range<usize>,
    /// Whether each rendered character came from a source character of the
    /// same length, so that part of the segment maps to part of its source.
    /// A decoded entity or an escape maps only as a whole, even an entity
    /// whose characters take as many bytes as its source, like `&acE;`.
    pub(crate) linear: bool,
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) enum SourceRangeSelection {
    Unselected,
    Mapped(Range<usize>),
    Unmapped,
}

#[cfg(any(test, feature = "test-support"))]
impl SourceRangeSelection {
    pub(crate) fn merge(&mut self, other: Self) {
        match (&mut *self, other) {
            (_, Self::Unselected) => {}
            (_, Self::Unmapped) => *self = Self::Unmapped,
            (Self::Unselected, mapped @ Self::Mapped(_)) => *self = mapped,
            (Self::Mapped(selected), Self::Mapped(range)) => {
                selected.start = selected.start.min(range.start);
                selected.end = selected.end.max(range.end);
            }
            (Self::Unmapped, Self::Mapped(_)) => {}
        }
    }

    pub(crate) fn into_range(self) -> Option<Range<usize>> {
        match self {
            Self::Mapped(range) => Some(range),
            Self::Unselected | Self::Unmapped => None,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
fn source_range_for_segments(
    segments: &[SourceSegment],
    selection: Range<usize>,
) -> Option<Range<usize>> {
    fn mapped_source_start(segment: &SourceSegment, rendered_start: usize) -> usize {
        if segment.linear {
            segment.source.start + rendered_start.saturating_sub(segment.rendered.start)
        } else {
            segment.source.start
        }
    }

    fn mapped_source_end(segment: &SourceSegment, rendered_end: usize) -> usize {
        if segment.linear {
            segment.source.start
                + rendered_end
                    .min(segment.rendered.end)
                    .saturating_sub(segment.rendered.start)
        } else {
            segment.source.end
        }
    }

    if selection.start >= selection.end {
        return None;
    }

    let mut overlapping = segments.iter().filter(|segment| {
        segment.rendered.start < selection.end && segment.rendered.end > selection.start
    });
    let first = overlapping.next()?;
    if first.rendered.start > selection.start {
        return None;
    }
    let mut rendered_end = first.rendered.end;
    let source_start = mapped_source_start(first, selection.start);
    let mut source_end = mapped_source_end(first, selection.end);
    for segment in overlapping {
        if segment.rendered.start > rendered_end {
            return None;
        }
        rendered_end = rendered_end.max(segment.rendered.end);
        source_end = mapped_source_end(segment, selection.end);
    }
    (rendered_end >= selection.end).then_some(source_start..source_end)
}

/// One run of inline content in a [`Paragraph`]: marked text or an image.
#[derive(Default, Clone, Debug)]
pub struct InlineNode {
    /// The text content.
    pub(crate) text: SharedString,
    pub(crate) image: Option<ImageNode>,
    /// The text styles, each tuple contains the range of the text and the style.
    pub(crate) marks: Vec<(Range<usize>, TextMark)>,
    /// Rendered UTF-8 byte spans paired with their exact Markdown source spans.
    pub(crate) source_segments: Vec<SourceSegment>,
    pub(crate) soft_break_ranges: Vec<Range<usize>>,

    pub(super) state: Arc<Mutex<InlineState>>,
}

impl PartialEq for InlineNode {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.image == other.image
            && self.marks == other.marks
            && self.source_segments == other.source_segments
            && self.soft_break_ranges == other.soft_break_ranges
    }
}

#[cfg(any(test, feature = "test-support"))]
/// How a selection covers one rendered run, so the caller can tell whether it
/// continues into an adjacent inline image.
#[derive(Default)]
struct RunSelection {
    emitted: bool,
    at_start: bool,
    at_end: bool,
}

impl InlineNode {
    /// The Markdown soft breaks as UTF-8 byte ranges in [Self::text].
    ///
    /// Each range covers the space displayed for the break, or is empty at
    /// the join when the break displays no space. Hard breaks are excluded.
    #[cfg(test)]
    pub(crate) fn soft_break_ranges(&self) -> &[Range<usize>] {
        &self.soft_break_ranges
    }

    /// A run of text with no marks.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            image: None,
            marks: vec![],
            source_segments: vec![],
            soft_break_ranges: vec![],
            state: Arc::new(Mutex::new(InlineState::default())),
        }
    }

    /// An inline image, an atomic object in the flow.
    pub fn image(image: ImageNode) -> Self {
        let mut this = Self::new("");
        this.image = Some(image);
        this
    }

    /// Sets the marks, each a byte range of the text and its style.
    pub fn marks(mut self, marks: Vec<(Range<usize>, TextMark)>) -> Self {
        self.marks = marks;
        self
    }

    /// The image, when this run is an image.
    pub fn as_image(&self) -> Option<&ImageNode> {
        self.image.as_ref()
    }

    pub(crate) fn source_segments(mut self, source_segments: Vec<SourceSegment>) -> Self {
        self.source_segments = source_segments;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    fn selected_source_range(&self, selection: Range<usize>) -> Option<Range<usize>> {
        source_range_for_segments(&self.source_segments, selection)
    }
}

/// The paragraph element, contains multiple text nodes.
///
/// Unlike other Element, this is cloneable, because it is used in the Node AST.
/// We are keep the selection state inside this AST Nodes.
#[derive(Debug, Clone, Default)]
pub struct Paragraph {
    pub(super) span: Option<Span>,
    pub(super) children: Vec<InlineNode>,
    /// The link references in this paragraph, used for reference links.
    ///
    /// The key is the identifier, the value is the url.
    pub(super) link_refs: HashMap<SharedString, SharedString>,

    pub(crate) state: Arc<Mutex<InlineState>>,
    /// What the render paths derive from `children`, kept between frames;
    /// see [`ParagraphRender`] and [`FlowRender`].
    pub(super) render_cache: ParagraphRenderCache,
}

/// Derived state, invisible to `Debug` and equality.
///
/// A clone carries what was cached so far: the cached value is a pure
/// function of the children and the style it is keyed on, a clone has the
/// same children, and every mutation of the children replaces the cache
/// (`invalidate_render_cache`). Streaming reparses deep-clone the document on
/// every append, and an empty clone made every paragraph rebuild.
#[derive(Default)]
pub(super) struct ParagraphRenderCache {
    /// The plain (text-only) path's render.
    plain: Mutex<Option<Arc<ParagraphRender>>>,
    /// The inline-flow path's render.
    flow: Mutex<Option<Arc<FlowRender>>>,
}

impl Clone for ParagraphRenderCache {
    fn clone(&self) -> Self {
        Self {
            plain: Mutex::new(self.plain.lock().ok().and_then(|cache| cache.clone())),
            flow: Mutex::new(self.flow.lock().ok().and_then(|cache| cache.clone())),
        }
    }
}

impl std::fmt::Debug for ParagraphRenderCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ParagraphRenderCache")
    }
}

/// The text, highlights and links a text-only paragraph renders with.
///
/// They are a pure function of the paragraph's children and the style they
/// are rendered under, yet every frame rebuilt them: the paragraph's text was
/// re-concatenated and copied into a fresh `SharedString`, and its marks
/// merged into highlights through `combine_highlights` once per child. On a
/// scroll that was ~8% of the frame for nothing. Reference links are resolved
/// afterwards, since a definition can arrive later in the document.
struct ParagraphRender {
    style: RenderStyle,
    text: SharedString,
    highlights: Vec<(Range<usize>, InlineHighlight)>,
    /// Links as written, before reference resolution.
    links: Vec<(Range<usize>, LinkMark)>,
}

impl ParagraphRender {
    /// The links as drawn, with references resolved.
    fn drawn_links(&self, node_cx: &NodeContext) -> Vec<(Range<usize>, LinkMark)> {
        self.links
            .iter()
            .map(|(range, link)| (range.clone(), node_cx.link(link)))
            .collect()
    }
}

/// The runs of text a paragraph with inline code, objects or images renders
/// with, the inline-flow counterpart of [`ParagraphRender`].
///
/// Every frame rebuilt them as well, and on a long paragraph that rebuild
/// was ~15% of a frame that changed nothing. Only the text is kept: objects
/// and images are built every frame, since a paragraph has few of them and
/// cheap. Fades, range backgrounds and the reveal
/// are layered on every frame, as on the plain path.
struct FlowRender {
    style: RenderStyle,
    /// The paragraph's text, split at each object and image, in order.
    texts: Vec<FlowText>,
    /// Each text link as written, with the link it resolved to.
    links: Vec<(LinkMark, LinkMark)>,
}

impl FlowRender {
    fn is_current(&self, node_cx: &NodeContext, cx: &App) -> bool {
        self.style.is_current(node_cx, cx)
            && self
                .links
                .iter()
                .all(|(link, resolved)| node_cx.link(link) == *resolved)
    }
}

/// The text before an object or image, or after the last one.
///
/// Its highlights and links are shared with the flow items of every frame
/// that draws them as they are, and through those with the flow's layout
/// key, which then finds them unchanged by pointer.
#[derive(Default)]
struct FlowText {
    /// The child this text ends at, an object or image; `None` for the text
    /// after the last one. The ending child's state holds the text; the
    /// paragraph's state holds the last.
    end: Option<usize>,
    text: SharedString,
    highlights: Arc<[(Range<usize>, InlineHighlight)]>,
    /// The links drawn as links, resolved and replaced.
    links: Arc<[(Range<usize>, LinkMark)]>,
}

/// What a paragraph's render depends on besides its children and links: the
/// view's style, and the theme's monospace font and background, which a code
/// span's font and a mark's text color come from.
struct RenderStyle {
    style: Arc<TextViewStyle>,
    mono_font: SharedString,
    background: Hsla,
}

impl RenderStyle {
    fn new(node_cx: &NodeContext, cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            style: node_cx.style.clone(),
            mono_font: theme.tokens.typography.mono,
            background: theme.tokens.colors.background,
        }
    }

    /// Whether what was rendered under this style can be drawn under
    /// `node_cx` as it is.
    fn is_current(&self, node_cx: &NodeContext, cx: &App) -> bool {
        let theme = cx.theme();
        (Arc::ptr_eq(&self.style, &node_cx.style) || *self.style == *node_cx.style)
            && self.mono_font == theme.tokens.typography.mono
            && self.background == theme.tokens.colors.background
    }
}

impl PartialEq for Paragraph {
    fn eq(&self, other: &Self) -> bool {
        self.span == other.span
            && self.children == other.children
            && self.link_refs == other.link_refs
    }
}

impl Paragraph {
    pub(crate) fn new(text: String) -> Self {
        Self {
            span: None,
            children: vec![InlineNode::new(&text)],
            link_refs: HashMap::new(),
            state: Arc::new(Mutex::new(InlineState::default())),
            render_cache: ParagraphRenderCache::default(),
        }
    }

    /// The text, highlights and (unresolved) links of a text-only paragraph,
    /// from the cache when the style has not changed since they were built.
    fn plain_render(
        &self,
        node_cx: &NodeContext,
        cx: &App,
    ) -> (
        SharedString,
        Vec<(Range<usize>, InlineHighlight)>,
        Vec<(Range<usize>, LinkMark)>,
    ) {
        if let Ok(cache) = self.render_cache.plain.lock()
            && let Some(cached) = cache.as_ref()
            && cached.style.is_current(node_cx, cx)
        {
            return (
                cached.text.clone(),
                cached.highlights.clone(),
                cached.drawn_links(node_cx),
            );
        }

        let mut text = String::new();
        let mut highlights: Vec<(Range<usize>, InlineHighlight)> = vec![];
        let mut links: Vec<(Range<usize>, LinkMark)> = vec![];
        let mut offset = 0;
        for inline_node in &self.children {
            let text_len = inline_node.text.len();
            text.push_str(&inline_node.text);
            let mut node_highlights = vec![];
            for (range, style) in &inline_node.marks {
                let inner_range = (offset + range.start)..(offset + range.end);
                let mut highlight = mark_highlight(style, node_cx, cx);
                if let Some(link_mark) = style.link.clone() {
                    highlight.style.color = Some(node_cx.style.link());
                    highlight.style.underline = Some(link_underline(&node_cx.style));
                    links.push((inner_range.clone(), link_mark));
                }
                node_highlights.push((inner_range, highlight));
            }
            append_node_highlights(&mut highlights, node_highlights);
            offset += text_len;
        }
        let text = SharedString::from(text);
        let render = Arc::new(ParagraphRender {
            style: RenderStyle::new(node_cx, cx),
            text: text.clone(),
            highlights: highlights.clone(),
            links,
        });
        let links = render.drawn_links(node_cx);
        if let Ok(mut cache) = self.render_cache.plain.lock() {
            *cache = Some(render);
        }
        (text, highlights, links)
    }

    pub(super) fn selected_text(&self) -> String {
        let mut text = String::new();

        for c in self.children.iter() {
            let Ok(state) = c.state.lock() else {
                continue;
            };
            if let Some(selection) = &state.selection {
                text.push_str(&state.text[selection.start..selection.end]);
            }
        }

        if let Ok(state) = self.state.lock()
            && let Some(selection) = &state.selection
        {
            text.push_str(&state.text[selection.start..selection.end]);
        }

        text
    }

    /// Map the current rendered selection to its exact Markdown source range.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn selected_source_range(&self) -> SourceRangeSelection {
        let mut selected = SourceRangeSelection::Unselected;
        let mut run: Vec<(usize, &InlineNode)> = Vec::new();
        let mut offset = 0;
        let mut pending_images: Vec<Option<Span>> = Vec::new();
        let mut enters_image = true;

        let include_run = |state: &Arc<Mutex<InlineState>>,
                           run: &[(usize, &InlineNode)]|
         -> (SourceRangeSelection, RunSelection) {
            let Ok(state) = state.lock() else {
                return (SourceRangeSelection::Unmapped, RunSelection::default());
            };
            let Some(selection) = state.selection else {
                return (SourceRangeSelection::Unselected, RunSelection::default());
            };
            if selection.start >= selection.end {
                return (SourceRangeSelection::Unselected, RunSelection::default());
            }

            let mut run_selection = RunSelection {
                at_start: selection.start == 0,
                at_end: selection.end >= state.text.len(),
                ..Default::default()
            };
            let mut mapped = SourceRangeSelection::Unselected;
            let mut rendered_end = selection.start;
            for (start, child) in run {
                let end = start + child.text.len();
                let lo = selection.start.max(*start);
                let hi = selection.end.min(end);
                if lo >= hi {
                    continue;
                }
                run_selection.emitted = true;
                if lo > rendered_end {
                    return (SourceRangeSelection::Unmapped, run_selection);
                }
                let Some(range) = child.selected_source_range((lo - start)..(hi - start)) else {
                    return (SourceRangeSelection::Unmapped, run_selection);
                };
                mapped.merge(SourceRangeSelection::Mapped(range));
                rendered_end = rendered_end.max(hi);
            }
            if rendered_end < selection.end {
                (SourceRangeSelection::Unmapped, run_selection)
            } else {
                (mapped, run_selection)
            }
        };

        let merge_images = |selected: &mut SourceRangeSelection, images: &mut Vec<Option<Span>>| {
            for span in images.drain(..) {
                selected.merge(
                    span.map(|span| SourceRangeSelection::Mapped(span.start..span.end))
                        .unwrap_or(SourceRangeSelection::Unmapped),
                );
            }
        };

        for child in &self.children {
            if let Some(image) = &child.image {
                let run_before = !run.is_empty();
                let (run_range, run_selection) = include_run(&child.state, &run);
                if run_selection.emitted && run_selection.at_start {
                    merge_images(&mut selected, &mut pending_images);
                }
                selected.merge(run_range);
                if run_before {
                    enters_image = run_selection.emitted && run_selection.at_end;
                }
                if enters_image {
                    pending_images.push(image.span);
                } else {
                    pending_images.clear();
                }
                run.clear();
                offset = 0;
                continue;
            }
            run.push((offset, child));
            offset += child.text.len();
        }

        let (trailing_range, trailing) = include_run(&self.state, &run);
        if trailing.emitted && trailing.at_start {
            merge_images(&mut selected, &mut pending_images);
        }
        selected.merge(trailing_range);
        if !trailing.emitted
            && enters_image
            && !matches!(selected, SourceRangeSelection::Unselected)
        {
            merge_images(&mut selected, &mut pending_images);
        }
        selected
    }

    pub(super) fn text(&self) -> String {
        let mut text = String::new();
        for node in self.children.iter() {
            text.push_str(&node.text);
        }
        text
    }

    /// Synchronously clear the selection stored in every inline state.
    ///
    /// Mirrors the [`selected_text`](Self::selected_text) traversal.
    pub(super) fn has_selection(&self) -> bool {
        self.children
            .iter()
            .any(|c| c.state.lock().is_ok_and(|state| state.selection.is_some()))
            || self
                .state
                .lock()
                .is_ok_and(|state| state.selection.is_some())
    }

    pub(super) fn clear_selection(&self) {
        for c in self.children.iter() {
            if let Ok(mut state) = c.state.lock() {
                state.selection = None;
            }
        }

        if let Ok(mut state) = self.state.lock() {
            state.selection = None;
        }
    }
}

/// A table: rows of cell paragraphs and per-column alignment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub(crate) children: Vec<TableRow>,
    pub(crate) column_aligns: Vec<ColumnumnAlign>,
    pub(crate) span: Option<Span>,
    pub(crate) column_widths_cache: TableColumnWidthsCache,
}

/// Derived state, invisible to `Debug` and equality. The widths survive
/// clones of an unchanged parsed table; a newly parsed table starts with an empty cache.
#[derive(Default)]
pub(crate) struct TableColumnWidthsCache(Mutex<Option<Arc<TableColumnWidths>>>);

impl Clone for TableColumnWidthsCache {
    fn clone(&self) -> Self {
        let cached = self.0.lock().ok().and_then(|cache| cache.clone());
        Self(Mutex::new(cached))
    }
}

impl PartialEq for TableColumnWidthsCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for TableColumnWidthsCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TableColumnWidthsCache")
    }
}

fn text_system_id(window: &Window) -> usize {
    std::rc::Rc::as_ptr(window.text_system()) as usize
}

struct TableColumnWidths {
    /// Identity of the window text system the widths were measured with.
    /// `WindowTextSystem` is `Rc`-shared and the cache must stay `Send`, so
    /// only its address is kept.
    text_system: usize,
    /// The styles the header row and the body rows render with.
    text_styles: TableTextStyles,
    rem_size: Pixels,
    mono_family: SharedString,
    inline_code: HighlightStyle,
    /// Maxima from ordinary text only. Cells with images may shrink after an update.
    widths: Vec<f32>,
    image_cells: Vec<(usize, usize)>,
}

/// The text styles table rows render with: the window's, refined by
/// `style.table` on the frame, `style.table_head` on the header row and
/// `style.table_cell` on every cell, in the order the elements apply them.
#[derive(Clone, PartialEq)]
struct TableTextStyles {
    head: gpui::TextStyle,
    body: gpui::TextStyle,
    head_refinement: TextStyleRefinement,
    body_refinement: TextStyleRefinement,
}

impl TableTextStyles {
    fn new(style: &TextViewStyle, window: &Window) -> Self {
        let mut body_refinement = style.table().text.clone();
        let mut head_refinement = body_refinement.clone();
        head_refinement.refine(&style.table_head().text);
        head_refinement.refine(&style.table_cell().text);
        body_refinement.refine(&style.table_cell().text);
        let mut head = window.text_style();
        let mut body = head.clone();
        head.refine(&head_refinement);
        body.refine(&body_refinement);
        Self {
            head,
            body,
            head_refinement,
            body_refinement,
        }
    }

    fn row(&self, row_ix: usize) -> &gpui::TextStyle {
        if row_ix == 0 { &self.head } else { &self.body }
    }

    fn row_refinement(&self, row_ix: usize) -> &TextStyleRefinement {
        if row_ix == 0 {
            &self.head_refinement
        } else {
            &self.body_refinement
        }
    }
}

impl Table {
    pub(crate) fn column_align(&self, index: usize) -> ColumnumnAlign {
        self.column_aligns.get(index).copied().unwrap_or_default()
    }

    /// Serialize the table back to GFM pipe-table Markdown (`| a | b |`),
    /// preserving column alignments. Cell newlines collapse to spaces and
    /// `|` is escaped so rows stay intact.
    #[cfg(test)]
    pub(crate) fn to_markdown(&self) -> String {
        let mut lines: Vec<String> = Vec::with_capacity(self.children.len() + 1);

        for (row_ix, row) in self.children.iter().enumerate() {
            let cells: Vec<String> = row
                .children
                .iter()
                .map(|cell| {
                    cell.children
                        .to_markdown()
                        .trim()
                        .replace('\n', " ")
                        .replace('|', "\\|")
                })
                .collect();
            lines.push(format!("| {} |", cells.join(" | ")));

            // The Markdown delimiter row carries the column alignments and must
            // follow the header row.
            if row_ix == 0 {
                let aligns: Vec<String> = (0..row.children.len())
                    .map(|ix| {
                        match self.column_align(ix) {
                            ColumnumnAlign::None | ColumnumnAlign::Left => ":--",
                            ColumnumnAlign::Center => ":-:",
                            ColumnumnAlign::Right => "--:",
                        }
                        .to_string()
                    })
                    .collect();
                lines.push(format!("| {} |", aligns.join(" | ")));
            }
        }

        lines.join("\n")
    }
}

/// The alignment of a table column.
#[derive(Debug, Default, Copy, Clone, PartialEq)]
pub enum ColumnumnAlign {
    /// No alignment in the delimiter row (`---`); renders like `Left`.
    #[default]
    None,
    Left,
    Center,
    Right,
}

impl From<mdast::AlignKind> for ColumnumnAlign {
    fn from(value: mdast::AlignKind) -> Self {
        match value {
            mdast::AlignKind::None => ColumnumnAlign::None,
            mdast::AlignKind::Left => ColumnumnAlign::Left,
            mdast::AlignKind::Center => ColumnumnAlign::Center,
            mdast::AlignKind::Right => ColumnumnAlign::Right,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TableRow {
    pub children: Vec<TableCell>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TableCell {
    pub children: Paragraph,
    pub width: Option<DefiniteLength>,
}

impl Paragraph {
    pub(crate) fn take(&mut self) -> Paragraph {
        std::mem::replace(
            self,
            Paragraph {
                span: None,
                children: vec![],
                link_refs: Default::default(),
                state: Arc::new(Mutex::new(InlineState::default())),
                render_cache: ParagraphRenderCache::default(),
            },
        )
    }

    pub(crate) fn is_image(&self) -> bool {
        false
    }

    pub(crate) fn set_span(&mut self, span: Span) {
        self.span = Some(span);
    }

    pub(crate) fn push_str(&mut self, text: &str) {
        self.children.push(
            InlineNode::new(text.to_string()).marks(vec![(0..text.len(), TextMark::default())]),
        );
        self.invalidate_render_cache();
    }

    /// Appends an inline run.
    pub fn push(&mut self, text: InlineNode) {
        self.children.push(text);
        self.invalidate_render_cache();
    }

    /// The inline runs.
    pub fn children(&self) -> &[InlineNode] {
        &self.children
    }

    pub(crate) fn push_image(&mut self, image: ImageNode) {
        self.children.push(InlineNode::image(image));
        self.invalidate_render_cache();
    }

    /// The children changed, so what was derived from them is stale.
    fn invalidate_render_cache(&mut self) {
        self.render_cache = ParagraphRenderCache::default();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.children.is_empty()
            || self
                .children
                .iter()
                .all(|node| node.text.is_empty() && node.image.is_none())
    }

    /// Return length of children text.
    pub(crate) fn text_len(&self) -> usize {
        self.children
            .iter()
            .map(|node| node.text.len())
            .sum::<usize>()
    }

    pub(crate) fn merge(&mut self, other: Self) {
        self.children.extend(other.children);
        self.invalidate_render_cache();
    }
}

#[derive(Debug, Clone)]
pub struct CodeBlock {
    lang: Option<SharedString>,
    meta: Option<SharedString>,
    state: Arc<Mutex<InlineState>>,
    highlight_cache: Arc<Mutex<Option<CachedCodeBlockHighlights>>>,
    /// Rendered UTF-8 byte spans of the code paired with their exact Markdown
    /// source spans.
    pub(crate) source_segments: Vec<SourceSegment>,
    pub span: Option<Span>,
}

struct CachedCodeBlockHighlights {
    highlighter: Arc<CodeBlockHighlighterFn>,
    styles: Vec<(Range<usize>, HighlightStyle)>,
}

impl std::fmt::Debug for CachedCodeBlockHighlights {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedCodeBlockHighlights")
            .field("styles", &self.styles)
            .finish_non_exhaustive()
    }
}

impl PartialEq for CodeBlock {
    fn eq(&self, other: &Self) -> bool {
        self.lang == other.lang
            && self.meta == other.meta
            && self.code() == other.code()
            && self.span == other.span
    }
}

impl CodeBlock {
    /// Get the language of the code block.
    pub fn lang(&self) -> Option<SharedString> {
        self.lang.clone()
    }

    /// Sets the fence's info string after the language. It is kept for
    /// round trips and is not rendered.
    pub fn with_meta(mut self, meta: Option<SharedString>) -> Self {
        self.meta = meta;
        self
    }

    /// Get the code content of the code block.
    pub fn code(&self) -> SharedString {
        self.state
            .lock()
            .map(|state| state.text.clone())
            .unwrap_or_default()
    }

    /// Builds a code block that is not tied to a parsed document.
    ///
    /// [`crate::TextView::code_block_highlighter`] hands a `&CodeBlock` to the
    /// highlighter it is given, so anyone writing one needs a way to build a
    /// block to exercise it against.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_code(code: impl Into<SharedString>, lang: Option<impl Into<SharedString>>) -> Self {
        Self::new(code.into(), lang.map(Into::into), None::<Span>)
    }

    /// A code block of `code` in `lang`.
    pub fn new(
        code: SharedString,
        lang: Option<SharedString>,
        span: Option<impl Into<Span>>,
    ) -> Self {
        let state = Arc::new(Mutex::new(InlineState::default()));
        if let Ok(mut state) = state.lock() {
            state.set_text(code);
        }

        Self {
            lang,
            meta: None,
            state,
            highlight_cache: Arc::new(Mutex::new(None)),
            source_segments: vec![],
            span: span.map(|s| s.into()),
        }
    }

    pub(crate) fn source_segments(mut self, source_segments: Vec<SourceSegment>) -> Self {
        self.source_segments = source_segments;
        self
    }

    #[cfg(test)]
    pub(crate) fn set_selection(&self, selection: Range<usize>) {
        if let Ok(mut state) = self.state.lock() {
            state.selection = Some(selection.into());
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn selected_source_range(&self) -> SourceRangeSelection {
        let Ok(state) = self.state.lock() else {
            return SourceRangeSelection::Unmapped;
        };
        let Some(selection) = state.selection else {
            return SourceRangeSelection::Unselected;
        };
        if selection.start >= selection.end {
            return SourceRangeSelection::Unselected;
        }
        source_range_for_segments(&self.source_segments, selection.start..selection.end)
            .map(SourceRangeSelection::Mapped)
            .unwrap_or(SourceRangeSelection::Unmapped)
    }

    fn highlighted_styles(
        &self,
        highlighter: &Arc<CodeBlockHighlighterFn>,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        if let Ok(cache) = self.highlight_cache.lock()
            && let Some(cache) = cache.as_ref()
            && Arc::ptr_eq(&cache.highlighter, highlighter)
        {
            return cache.styles.clone();
        }

        let code_len = self.code().len();
        let styles = highlighter(self)
            .into_iter()
            .filter(|(range, _)| range.start <= range.end && range.end <= code_len)
            .collect::<Vec<_>>();
        if let Ok(mut cache) = self.highlight_cache.lock() {
            *cache = Some(CachedCodeBlockHighlights {
                highlighter: highlighter.clone(),
                styles: styles.clone(),
            });
        }
        styles
    }

    pub(super) fn selected_text(&self) -> String {
        let mut text = String::new();
        if let Ok(state) = self.state.lock()
            && let Some(selection) = &state.selection
        {
            text.push_str(&state.text[selection.start..selection.end]);
        }
        text
    }

    pub(super) fn text(&self) -> String {
        self.state
            .lock()
            .map(|state| state.text.to_string())
            .unwrap_or_default()
    }

    /// Synchronously clear the selection stored in the inline state.
    ///
    /// Mirrors the [`selected_text`](Self::selected_text) traversal.
    pub(super) fn has_selection(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| state.selection.is_some())
    }

    pub(super) fn clear_selection(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.selection = None;
        }
    }

    fn render(
        &self,
        options: &NodeRenderOptions,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let style = &node_cx.style;
        let leaf_key = self.span.map(|span| TextLeafKey::block(span.start));
        // The language sits quietly in the top-right corner, where custom
        // actions go instead when the caller provides them; the top padding
        // keeps the first line clear of either (`code_block_top_padding`,
        // CresoEdit patch #504). Like the actions, it stays out of the
        // scrolled content so it holds its corner.
        let lang_label = self
            .lang()
            .filter(|lang| !lang.is_empty() && node_cx.code_block_actions.is_none())
            .map(|lang| {
                div()
                    .absolute()
                    .top(px(7.))
                    .right_3()
                    .font_family(cx.theme().tokens.typography.sans)
                    .text_size(cx.theme().tokens.typography.xs.size)
                    .line_height(px(16.))
                    .text_color(style.muted_foreground())
                    .child(lang)
            });

        let scroll_x = matches!(style.code_block().overflow.x, Some(Overflow::Scroll));
        let scroll_y = matches!(style.code_block().overflow.y, Some(Overflow::Scroll));
        let code = Inline::new(
            self.state.clone(),
            vec![],
            node_cx
                .code_block_highlighter
                .as_ref()
                .map(|highlighter| self.highlighted_styles(highlighter))
                .unwrap_or_default()
                .into_iter()
                .map(|(range, style)| (range, InlineHighlight::from(style)))
                .collect::<Vec<_>>(),
            node_cx.link_click_handler.clone(),
        )
        .reveal(node_cx.reveal_at(leaf_key, 0, self.code().len()));
        // In a block the code is only ever as wide as the block, so lines
        // that don't wrap would paint past its edge with nothing to scroll.
        // As the only item of a flex row, the code is at least as wide as its
        // longest line and still fills the block.
        let unwrapped = scroll_x && style.code_block().text.white_space == Some(WhiteSpace::Nowrap);
        let block = div()
            .w_full()
            .min_w_0()
            .px_4()
            .pt(code_block_top_padding(
                lang_label.is_some(),
                node_cx.code_block_actions.is_some(),
            ))
            .pb(px(14.))
            .bg(style.code_background())
            .border_1()
            .border_color(style.border())
            .font_family(cx.theme().tokens.typography.mono)
            .text_size(cx.theme().tokens.typography.mono_md.size)
            .line_height(relative(1.6))
            .relative()
            .refine_style(&style.code_block())
            .when(unwrapped, |this| this.flex())
            .child(if unwrapped {
                div().flex_grow_1().child(code).into_any_element()
            } else {
                code.into_any_element()
            });
        let actions = node_cx.code_block_actions.clone().map(|actions| {
            div()
                .id("actions")
                .absolute()
                .top_2()
                .right_2()
                .bg(style.code_background())
                .rounded(cx.theme().tokens.radius.md)
                .child(actions(&self, window, cx))
        });
        // The id scopes the caller's action ids per code block, so plain ids
        // like `"copy"` don't collide across blocks.
        let id = block_element_id("codeblock", self.span, options.ix);
        let block = if scroll_x || scroll_y {
            let scroll_handle = window
                .use_keyed_state(
                    block_element_id("codeblock-scroll", self.span, options.ix),
                    cx,
                    |_, _| ScrollHandle::default(),
                )
                .read(cx)
                .clone();
            // Scroll mode is opted in by setting `style.code_block`'s
            // `overflow.x` or `overflow.y` to `Overflow::Scroll`.
            // The masks consume the wheel in the capture phase, so an ancestor
            // `gpui::list` doesn't scroll on the same event. Masks, scrollbar
            // and actions are siblings of the scrolled block, so they stay
            // pinned to the viewport instead of moving with the code, and
            // stay out of the content size: absolute children count toward
            // it, and actions inset less than the padding would make every
            // block scroll sideways by the difference.
            //
            // Sideways the block clips instead of scrolling: gpui turns a
            // plain wheel's vertical lines into horizontal scrolling of an
            // `overflow_x_scroll` element, taking the wheel from the view
            // around it. The horizontal mask scrolls it on horizontal deltas
            // only (shift and a wheel give those), as it does a table.
            let block = block.id("scroll").track_scroll(&scroll_handle);
            div()
                .id(id.clone())
                .w_full()
                .min_w_0()
                .relative()
                .child(if scroll_x {
                    block.overflow_x_hidden()
                } else {
                    block
                })
                .when(scroll_x, |this| {
                    this.child(ScrollableMask::new(Axis::Horizontal, &scroll_handle).id(
                        block_element_id("codeblock-scroll-x", self.span, options.ix),
                    ))
                })
                .when(scroll_y, |this| {
                    this.child(ScrollableMask::new(Axis::Vertical, &scroll_handle).id(id))
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .child(Scrollbar::vertical(&scroll_handle)),
                        )
                })
                .children(actions)
                .children(lang_label)
                .into_any_element()
        } else {
            // Without actions nothing under the block needs element state.
            match actions {
                Some(actions) => block.id(id).child(actions).into_any_element(),
                None => block.children(lang_label).into_any_element(),
            }
        };

        gapped(
            block,
            if options.is_last {
                rems(0.)
            } else {
                style.paragraph_gap()
            },
        )
    }
}

/// A context for rendering nodes, contains link references.
#[derive(Default, Clone)]
pub(crate) struct NodeContext {
    /// The byte offset of the node in the original markdown text.
    /// Used for incremental updates.
    pub(crate) offset: usize,
    pub(crate) link_refs: HashMap<SharedString, LinkMark>,
    /// The footnotes of the Markdown document being parsed; empty otherwise.
    pub(crate) footnotes: super::format::markdown::Footnotes,
    pub(crate) style: Arc<TextViewStyle>,
    pub(crate) code_block_actions: Option<Arc<CodeBlockActionsFn>>,
    pub(crate) code_block_highlighter: Option<Arc<CodeBlockHighlighterFn>>,
    pub(crate) link_click_handler: Option<Arc<LinkClickHandlerFn>>,
    /// The line being scrolled into view, when there is one.
    pub(crate) reveal: Option<RevealRequest>,
    /// The font size the text view inherits this frame, or zero when not
    /// resolved; read it through `body_font_size`.
    pub(crate) body_font_size: Pixels,
}

impl NodeContext {
    /// The link drawn for `link` as written: the definition a reference link
    /// names, or `link` itself.
    pub(crate) fn link(&self, link: &LinkMark) -> LinkMark {
        link.identifier
            .as_ref()
            .and_then(|identifier| self.link_refs.get(identifier))
            .unwrap_or(link)
            .clone()
    }

    pub(super) fn add_ref(&mut self, identifier: SharedString, link: LinkMark) {
        self.link_refs.insert(identifier, link);
    }

    /// The pending reveal, when it starts in the text leaf `key` between
    /// `start` and `end`, rebased to `start`.
    fn reveal_at(&self, key: Option<TextLeafKey>, start: usize, end: usize) -> Option<RevealAt> {
        self.reveal.as_ref()?.at(key, start, end)
    }
}

impl PartialEq for NodeContext {
    fn eq(&self, other: &Self) -> bool {
        self.link_refs == other.link_refs && self.style == other.style
        // Note: code_block_actions are intentionally not compared (closures can't be compared)
    }
}

/// The text color with more contrast against a highlight composited over the
/// theme background (WCAG relative luminance).
fn mark_text_color(highlight: Hsla, background: Hsla) -> Hsla {
    fn channel(value: f32) -> f32 {
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    let rgb = background.to_rgb().blend(highlight.to_rgb());
    let luminance = 0.2126 * channel(rgb.r) + 0.7152 * channel(rgb.g) + 0.0722 * channel(rgb.b);
    // Contrast with black is (L + 0.05) / 0.05 and with white 1.05 / (L + 0.05);
    // they are equal where (L + 0.05)^2 = 0.0525.
    if (luminance + 0.05) * (luminance + 0.05) > 0.0525 {
        gpui::black()
    } else {
        gpui::white()
    }
}

/// The highlight a text mark renders with. The link decoration is applied by
/// the caller, which also has to record the link range.
pub(crate) fn mark_highlight(mark: &TextMark, node_cx: &NodeContext, cx: &App) -> InlineHighlight {
    let mut highlight = HighlightStyle::default();
    if mark.bold {
        highlight.font_weight = Some(FontWeight::BOLD);
    }
    if mark.italic {
        highlight.font_style = Some(FontStyle::Italic);
    }
    if mark.strikethrough {
        highlight.strikethrough = Some(gpui::StrikethroughStyle {
            thickness: gpui::px(1.),
            ..Default::default()
        });
    }
    if mark.underline {
        highlight.underline = Some(gpui::UnderlineStyle {
            thickness: gpui::px(1.),
            ..Default::default()
        });
    }
    let mut font_family = None;
    if mark.code {
        highlight = highlight.highlight(node_cx.style.inline_code_highlight());
        font_family = Some(cx.theme().tokens.typography.mono.clone());
    }
    if let Some(color) = mark.highlight {
        highlight.background_color = Some(color);
        // Set the text color with the background, as the HTML standard's
        // `mark { background: yellow; color: black }` does, so a light
        // highlight stays readable in a dark theme.
        // A transparent mark leaves the underlying surface unchanged. Keep
        // its inherited foreground, including on custom-colored surfaces.
        if color.a > 0.0 {
            highlight.color = Some(mark_text_color(color, cx.theme().tokens.colors.background));
        }
    }
    let font_size_scale = match (mark.code, mark.script) {
        (true, Some(_)) => Some(0.875 * 0.75),
        (true, None) => Some(0.875),
        (false, Some(_)) => Some(0.75),
        (false, None) => None,
    };
    let baseline_shift_em = match mark.script {
        Some(TextScript::Super) => Some(0.5),
        Some(TextScript::Sub) => Some(-0.25),
        None => None,
    };
    InlineHighlight {
        style: highlight,
        font_family,
        font_size_scale,
        code: mark.code,
        baseline_shift_em,
    }
}

fn append_node_highlights(
    highlights: &mut Vec<(Range<usize>, InlineHighlight)>,
    node_highlights: Vec<(Range<usize>, InlineHighlight)>,
) {
    // Nodes occupy disjoint byte ranges, so normally only their own marks
    // overlap. Preserve merging for caller-provided marks extending past a node.
    if highlights.last().is_some_and(|(last, _)| {
        node_highlights
            .iter()
            .any(|(range, _)| !range.is_empty() && range.start < last.end)
    }) {
        *highlights = combine_highlights(std::mem::take(highlights), node_highlights);
    } else {
        highlights.extend(combine_highlights([], node_highlights));
    }
}

impl Paragraph {
    /// The highlights over [`Self::text`], for measuring the paragraph with
    /// the runs it renders with. Link colors are left out: they do not move
    /// glyphs.
    fn inline_highlights(
        &self,
        node_cx: &NodeContext,
        cx: &App,
    ) -> Vec<(Range<usize>, InlineHighlight)> {
        let mut highlights = vec![];
        let mut offset = 0;
        for inline_node in &self.children {
            let node_highlights = inline_node
                .marks
                .iter()
                .map(|(range, mark)| {
                    (
                        (offset + range.start)..(offset + range.end),
                        mark_highlight(mark, node_cx, cx),
                    )
                })
                .collect::<Vec<_>>();
            append_node_highlights(&mut highlights, node_highlights);
            offset += inline_node.text.len();
        }
        highlights
    }

    /// `leaf_key` names this paragraph's text for range highlights; the owning block supplies it because a heading
    /// or table cell paragraph carries no span of its own.
    fn render(
        &self,
        leaf_key: Option<TextLeafKey>,
        node_cx: &NodeContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if self.should_render_inline_flow() {
            return InlineFlow::new(
                self.element_id(leaf_key),
                self.inline_flow_items(leaf_key, node_cx, cx),
                node_cx.link_click_handler.clone(),
            )
            .into_any_element();
        }

        // Text alone is one `Inline`, which needs no box of its own, and its
        // text, highlights and links are cached across frames. A paragraph
        // with an image always takes the flow above.
        let (text, highlights, links) = self.plain_render(node_cx, cx);
        if text.is_empty() {
            return div().into_any_element();
        }
        let reveal = node_cx.reveal_at(leaf_key, 0, text.len());
        if let Ok(mut state) = self.state.lock() {
            state.set_text(text);
        }
        Inline::new(
            self.state.clone(),
            links,
            highlights,
            node_cx.link_click_handler.clone(),
        )
        .reveal(reveal)
        .into_any_element()
    }

    /// The element id of this paragraph when it needs one: an inline flow,
    /// whose objects are accessibility nodes, or an image, whose element
    /// state is its animation. The leaf key is unique per paragraph in a
    /// parsed Markdown document. The HTML parser records no spans, so its
    /// paragraphs fall back to an id derived from their own render state:
    /// sharing one name mounted every span-less flow under the same id, and
    /// the flows read each other's cached layout.
    fn element_id(&self, leaf_key: Option<TextLeafKey>) -> ElementId {
        match leaf_key {
            Some(key) => ElementId::from(key),
            None => ElementId::NamedInteger(
                "p".into(),
                Arc::as_ptr(&self.state) as *const () as usize as u64,
            ),
        }
    }

    fn should_render_inline_flow(&self) -> bool {
        let has_image = self.children.iter().any(|child| child.image.is_some());
        // Images are inline content: they stand on the baseline of a line,
        // as a browser draws `<img>`, so even a lone image has the line's
        // room below the baseline under it (#4787), and several share a
        // line, as words do. The plain path draws a bare image box.
        // A script mark needs the flow too: a plain `Inline` is one
        // `StyledText`, and its runs cannot change font size or baseline.
        has_image
            || self.children.iter().any(|child| {
                child
                    .marks
                    .iter()
                    .any(|(_, mark)| mark.code || mark.script.is_some())
            })
    }

    /// The items an inline flow lays out for this paragraph. The text comes
    /// from [`FlowRender`]; objects, images and what changes every frame are
    /// added to it here. A text with nothing layered on it takes the cached
    /// highlights and links themselves, not copies.
    fn inline_flow_items(
        &self,
        leaf_key: Option<TextLeafKey>,
        node_cx: &NodeContext,
        cx: &mut App,
    ) -> Vec<InlineFlowItem> {
        let render = self.flow_render(node_cx, cx);
        let mut items = Vec::new();
        // Where the next text starts in the paragraph's whole rendered text,
        // which is the byte space the background ranges use.
        let mut consumed = 0;

        for flow_text in &render.texts {
            let ending = flow_text.end.map(|ix| &self.children[ix]);
            let state = ending.map_or(&self.state, |child| &child.state);
            if !flow_text.text.is_empty()
                && let Ok(mut state) = state.lock()
            {
                state.set_text(flow_text.text.clone());
            }
            if !flow_text.text.is_empty() {
                let text_end = consumed + flow_text.text.len();
                items.push(InlineFlowItem::Text {
                    state: state.clone(),
                    text: flow_text.text.clone(),
                    links: flow_text.links.clone(),
                    highlights: flow_text.highlights.clone(),
                    reveal: node_cx.reveal_at(leaf_key, consumed, text_end),
                });
                consumed = text_end;
            }

            let Some(child) = ending else {
                continue;
            };
            if let Some(image) = &child.image {
                items.push(InlineFlowItem::Image {
                    source: image.source(),
                    link: image.link.as_ref().map(|link| node_cx.link(link)),
                    title: image.title(),
                    alt: image.alt.clone().unwrap_or_default(),
                    width: image.width,
                    height: image.height,
                    vertical_align: image.vertical_align,
                });
            }
        }

        items
    }

    /// The text of this paragraph's inline flow, from the cache while what it
    /// was built under still holds.
    fn flow_render(&self, node_cx: &NodeContext, cx: &App) -> Arc<FlowRender> {
        let cached = self
            .render_cache
            .flow
            .lock()
            .ok()
            .and_then(|cache| cache.clone());
        if let Some(cached) = cached
            && cached.is_current(node_cx, cx)
        {
            return cached;
        }

        let mut texts = Vec::new();
        let mut written = Vec::new();
        let mut text = String::new();
        let mut highlights: Vec<(Range<usize>, InlineHighlight)> = vec![];
        let mut links: Vec<(Range<usize>, LinkMark)> = vec![];
        let mut offset = 0;
        for (ix, inline_node) in self.children.iter().enumerate() {
            text.push_str(&inline_node.text);
            if inline_node.image.is_some() {
                texts.push(FlowText {
                    end: Some(ix),
                    text: std::mem::take(&mut text).into(),
                    highlights: std::mem::take(&mut highlights).into(),
                    links: std::mem::take(&mut links).into(),
                });
                offset = 0;
                continue;
            }

            let mut node_highlights = vec![];
            for (range, style) in &inline_node.marks {
                let inner_range = (offset + range.start)..(offset + range.end);
                let mut highlight = mark_highlight(style, node_cx, cx);
                if let Some(link_mark) = &style.link {
                    let link = node_cx.link(link_mark);
                    highlight.style.color = Some(node_cx.style.link());
                    highlight.style.underline = Some(link_underline(&node_cx.style));
                    links.push((inner_range.clone(), link.clone()));
                    written.push((link_mark.clone(), link));
                }
                node_highlights.push((inner_range, highlight));
            }
            append_node_highlights(&mut highlights, node_highlights);
            offset += inline_node.text.len();
        }
        texts.push(FlowText {
            end: None,
            text: text.into(),
            highlights: highlights.into(),
            links: links.into(),
        });

        let render = Arc::new(FlowRender {
            style: RenderStyle::new(node_cx, cx),
            texts,
            links: written,
        });
        if let Ok(mut cache) = self.render_cache.flow.lock() {
            *cache = Some(render.clone());
        }
        render
    }
}

/// The element id of a block that needs one, from `kind` and the block's
/// source start, which is unique across a parsed Markdown document. The HTML
/// parser records no spans, so its blocks fall back to their index among
/// their siblings: unique among them, though not across nesting levels.
fn block_element_id(kind: &'static str, span: Option<Span>, ix: usize) -> ElementId {
    (kind, span.map_or(ix, |span| span.start)).into()
}

/// A link's underline: a hairline in a translucent link color, so a run of
/// links reads as text first and as links second.
fn link_underline(style: &TextViewStyle) -> gpui::UnderlineStyle {
    gpui::UnderlineStyle {
        thickness: px(1.),
        color: Some(style.link().opacity(0.4)),
        ..Default::default()
    }
}

/// The font size the blocks inherit, which heading sizes and the spacing of
/// lists, tables and rules are proportional to (like CSS `em`), so a compact
/// 14px view and a 16px document keep the same rhythm.
///
/// Resolved once per frame into the context; a context built without it
/// (as in tests) resolves it from the window.
fn body_font_size(node_cx: &NodeContext, window: &Window) -> Pixels {
    if node_cx.body_font_size > Pixels::ZERO {
        node_cx.body_font_size
    } else {
        window.text_style().font_size.to_pixels(window.rem_size())
    }
}

/// A heading's `(size scale, line height, section gap)`, the size relative to
/// the body text and the gap above it relative to the heading itself.
/// Hierarchy comes from weight rather than size: every level is semibold and
/// the sizes step down gently from the body.
fn heading_metrics(level: u8) -> (f32, f32, f32) {
    match level {
        1 => (1.8, 1.25, 1.1),
        2 => (4. / 3., 1.35, 1.6),
        3 => (17. / 15., 1.35, 1.4),
        4 => (1., 1.35, 1.4),
        5 => (14. / 15., 1.35, 1.4),
        _ => (13. / 15., 1.35, 1.4),
    }
}

/// The gap below a heading, relative to the heading's size.
const HEADING_BOTTOM_GAP: f32 = 0.35;

/// The size a heading renders at, including one a caller's heading
/// refinement pins, which its gaps follow.
fn heading_size(level: u8, node_cx: &NodeContext, window: &Window) -> Pixels {
    node_cx.style.heading(level).text.font_size.map_or_else(
        || body_font_size(node_cx, window) * heading_metrics(level).0,
        |size| size.to_pixels(window.rem_size()),
    )
}

/// The room above and below a horizontal rule.
fn rule_space(body_font_size: Pixels) -> Pixels {
    body_font_size * 1.6
}

/// The gap below a block: a paragraph gap, unless nothing follows it.
fn block_gap(options: &NodeRenderOptions, style: &TextViewStyle) -> Rems {
    if options.in_list || options.is_last {
        rems(0.)
    } else {
        style.paragraph_gap()
    }
}

/// `block` with `gap` below it. The box only exists to hold the padding,
/// so a block with no gap below it is returned as is.
fn gapped(block: AnyElement, gap: Rems) -> AnyElement {
    if gap.is_zero() {
        block
    } else {
        div().pb(gap).child(block).into_any_element()
    }
}

/// A table column's cell widths for layout, excluding the divider after it.
struct TableColumn {
    /// The width that fits the content on its widest line.
    max: f32,
    /// The width below which the column stops shrinking.
    min: f32,
    divider: f32,
}

// CresoEdit patch: the cell padding follows `rem_size` and device-pixel
// rounding, and the column width keeps a device pixel of slack (#502).

/// Horizontal padding of a table cell: `px_3` (`rems(0.75)` per side) unless
/// `style.table_cell` sets it. Layout rounds authored padding to device
/// pixels, so each side is rounded up to one here: the measured column then
/// never leaves its text less room than the cell draws around it.
fn table_cell_padding_x(style: &TextViewStyle, rem_size: Pixels, scale_factor: f32) -> f32 {
    let padding = &style.table_cell().padding;
    let side = |length: Option<DefiniteLength>| {
        let length = match length {
            Some(DefiniteLength::Absolute(length)) => length,
            _ => rems(CELL_PAD_REMS).into(),
        };
        device_ceil(f32::from(length.to_pixels(rem_size)), scale_factor)
    };
    side(padding.left) + side(padding.right)
}

/// `width` rounded up to a whole device pixel.
fn device_ceil(width: f32, scale_factor: f32) -> f32 {
    if scale_factor > 0. {
        (width * scale_factor).ceil() / scale_factor
    } else {
        width.ceil()
    }
}

/// The border-box width (divider excluded) that keeps a cell's widest
/// line on one line. `measured` is a width from [`measure_table_columns`]:
/// the content width plus [`CELL_PAD_PX`] and the divider. The content is
/// rounded up to a device pixel and given one more, so the subpixel residue
/// of flex layout and edge snapping cannot push it below its own width.
fn table_column_max_width(measured: f32, divider: f32, padding_x: f32, scale_factor: f32) -> f32 {
    let content = (measured - CELL_PAD_PX - divider).max(0.);
    let slack = if scale_factor > 0. {
        1. / scale_factor
    } else {
        1.
    };
    device_ceil(content, scale_factor) + slack + padding_x
}

/// `px_3`, the cell padding on each side.
const CELL_PAD_REMS: f32 = 0.75;
/// The padding column measurements are stored with (`px_3` at a 16 px rem);
/// [`table_column_max_width`] swaps it for the padding the cell draws.
const CELL_PAD_PX: f32 = 24.0;
const CELL_MIN_PX: f32 = 48.0;
const CELL_BORDER_PX: f32 = 1.0; // border_r_1 drawn by every column but the last

/// The max-content width of every table column: the widest cell line,
/// shaped with the runs the cell renders with, plus the cell's padding and
/// border. Never capped: a cap would clip overflowing text *and* leave it
/// outside the scrollable width, making it unreachable.
fn measure_table_columns(
    table: &Table,
    col_count: usize,
    node_cx: &NodeContext,
    window: &mut Window,
    cx: &mut App,
) -> Vec<f32> {
    let text_styles = TableTextStyles::new(&node_cx.style, window);
    let rem_size = window.rem_size();
    let mono_family = cx.theme().tokens.typography.mono;
    let inline_code = node_cx.style.inline_code_highlight();
    let cached = table.column_widths_cache.0.lock().ok().and_then(|cache| {
        cache
            .as_ref()
            .filter(|cached| {
                cached.widths.len() == col_count
                    && cached.text_styles == text_styles
                    && cached.rem_size == rem_size
                    && cached.mono_family == mono_family
                    && cached.inline_code == inline_code
                    && cached.text_system == text_system_id(window)
            })
            .cloned()
    });
    let measured = cached.unwrap_or_else(|| {
        let (widths, image_cells) =
            measure_table_text_columns(table, col_count, &text_styles, node_cx, window, cx);
        let measured = Arc::new(TableColumnWidths {
            text_system: text_system_id(window),
            text_styles: text_styles.clone(),
            rem_size,
            mono_family,
            inline_code,
            widths,
            image_cells,
        });
        if let Ok(mut cache) = table.column_widths_cache.0.lock() {
            *cache = Some(measured.clone());
        }
        measured
    });

    // Resource-backed cells must be measured again, even when their text is
    // unchanged. Keep callbacks outside the cache lock and do not retain their
    // widths: a loaded image can get narrower as well as wider.
    let mut col_w = measured.widths.clone();
    for &(row_ix, ix) in &measured.image_cells {
        let cell = &table.children[row_ix].children[ix];
        let items = cell.children.inline_flow_items(None, node_cx, cx);
        let style = text_styles.row_refinement(row_ix).clone();
        let width = window.with_text_style(Some(style), |window| {
            super::inline_flow::intrinsic_width(&items, window, cx)
        });
        let border = if ix + 1 < col_count {
            CELL_BORDER_PX
        } else {
            0.
        };
        col_w[ix] = col_w[ix].max(f32::from(width) + CELL_PAD_PX + border);
    }
    col_w
}

// The first measurement still visits all ordinary cells. This cache avoids
// repeating that work; it is not a budget for the initial table layout.
fn measure_table_text_columns(
    table: &Table,
    col_count: usize,
    text_styles: &TableTextStyles,
    node_cx: &NodeContext,
    window: &mut Window,
    cx: &mut App,
) -> (Vec<f32>, Vec<(usize, usize)>) {
    let mut col_w = vec![CELL_MIN_PX; col_count];
    let mut image_cells = Vec::new();
    for (row_ix, row) in table.children.iter().enumerate() {
        let text_style = text_styles.row(row_ix);
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        for (ix, cell) in row.children.iter().enumerate() {
            let Some(slot) = col_w.get_mut(ix) else {
                continue;
            };
            if cell
                .children
                .children
                .iter()
                .any(|node| node.image.is_some())
            {
                image_cells.push((row_ix, ix));
                continue;
            }
            let text = cell.children.text();
            let highlights = cell.children.inline_highlights(node_cx, cx);
            let mut w = 0.0_f32;
            let mut line_start = 0;
            for line in text.split('\n') {
                let start = line_start + (line.len() - line.trim_start().len());
                let line_end = line_start + line.len();
                line_start = line_end + 1;
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let end = start + line.len();
                let line_highlights = highlights
                    .iter()
                    .filter_map(|(range, highlight)| {
                        let clipped = range.start.max(start)..range.end.min(end);
                        (clipped.start < clipped.end).then(|| {
                            (
                                clipped.start - start..clipped.end - start,
                                highlight.clone(),
                            )
                        })
                    })
                    .collect::<Vec<_>>();
                let mut line_w = gpui::Pixels::ZERO;
                for (range, scale) in text_size_ranges(line.len(), &line_highlights, font_size) {
                    let highlights = slice_ranges(
                        &line_highlights,
                        range.start,
                        range.end,
                        |range, highlight| (range, highlight.clone()),
                    );
                    let insets = code_insets(&highlights);
                    line_w += insets.left + insets.right;
                    let runs = text_runs(range.len(), text_style, &highlights);
                    line_w += window
                        .text_system()
                        .layout_line(&line[range], font_size * scale, &runs, None)
                        .width;
                }
                w = w.max(f32::from(line_w));
            }
            // Border-box widths, so the padding and border the cell draws
            // must leave the measured text its full width.
            let border = if ix + 1 < col_count {
                CELL_BORDER_PX
            } else {
                0.
            };
            *slot = slot.max(w + CELL_PAD_PX + border);
        }
    }
    (col_w, image_cells)
}

/// Wrap `text` with the Markdown syntax implied by `mark`.
#[cfg(test)]
fn wrap_with_mark(text: &str, mark: &TextMark) -> String {
    if text.is_empty() {
        return String::new();
    }

    let mut out = text.to_string();
    if mark.code {
        out = format!("`{}`", out);
    }
    if mark.italic {
        out = format!("*{}*", out);
    }
    if mark.bold {
        out = format!("**{}**", out);
    }
    if mark.strikethrough {
        out = format!("~~{}~~", out);
    }
    if mark.underline {
        // Markdown has no underline syntax, and `__` reads as bold to most
        // parsers, so fall back to the inline HTML `<u>` parses from.
        out = format!("<u>{}</u>", out);
    }
    if let Some(script) = mark.script {
        out = match script {
            TextScript::Super => format!("<sup>{}</sup>", out),
            TextScript::Sub => format!("<sub>{}</sub>", out),
        };
    }
    if mark.highlight.is_some() {
        out = format!("=={}==", out);
    }
    if let Some(link) = &mark.link {
        out = match &link.title {
            Some(title) => format!("[{}]({} \"{}\")", out, link.url, title),
            None => format!("[{}]({})", out, link.url),
        };
    }
    out
}

#[cfg(test)]
impl Paragraph {
    fn to_markdown(&self) -> String {
        let mut text = self
            .children
            .iter()
            .map(|text_node| {
                let mut text = text_node.text.to_string();
                for (range, style) in &text_node.marks {
                    if style.bold {
                        text = format!("**{}**", &text_node.text[range.clone()]);
                    }
                    if style.italic {
                        text = format!("*{}*", &text_node.text[range.clone()]);
                    }
                    if style.strikethrough {
                        text = format!("~~{}~~", &text_node.text[range.clone()]);
                    }
                    if style.code {
                        text = format!("`{}`", &text_node.text[range.clone()]);
                    }
                    if style.highlight.is_some() {
                        text = format!("=={}==", &text_node.text[range.clone()]);
                    }
                    if style.script.is_some() {
                        text = wrap_with_mark(&text_node.text[range.clone()], style);
                        continue;
                    }
                    if let Some(link) = &style.link {
                        text = format!("[{}]({})", &text_node.text[range.clone()], link.url);
                    }
                }

                if let Some(image) = &text_node.image {
                    let alt = image.alt.clone().unwrap_or_default();
                    let title = image
                        .title
                        .clone()
                        .map_or(String::new(), |t| format!(" \"{}\"", t));
                    text.push_str(&format!("![{}]({}{})", alt, image.url, title))
                }

                text
            })
            .collect::<Vec<_>>()
            .join("");

        text.push_str("\n\n");
        text
    }
}

impl BlockNode {
    /// Converts the node to markdown format.
    ///
    /// This is used to generate markdown for test.
    #[cfg(test)]
    pub(crate) fn to_markdown(&self) -> String {
        match self {
            BlockNode::Root { children, .. } => children
                .iter()
                .map(|child| child.to_markdown())
                .collect::<Vec<_>>()
                .join("\n\n"),
            BlockNode::Paragraph(paragraph) => paragraph.to_markdown(),
            BlockNode::Heading {
                level, children, ..
            } => {
                let hashes = "#".repeat(*level as usize);
                format!("{} {}", hashes, children.to_markdown())
            }
            BlockNode::Blockquote { children, .. } => {
                let content = children
                    .iter()
                    .map(|child| child.to_markdown())
                    .collect::<Vec<_>>()
                    .join("\n\n");

                content
                    .lines()
                    .map(|line| format!("> {}", line))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            BlockNode::List {
                children,
                ordered,
                start,
                ..
            } => children
                .iter()
                .enumerate()
                .map(|(i, child)| {
                    let prefix = if *ordered {
                        format!("{}. ", start.unwrap_or(1) as usize + i)
                    } else {
                        "- ".to_string()
                    };
                    format!("{}{}", prefix, child.to_markdown())
                })
                .collect::<Vec<_>>()
                .join("\n"),
            BlockNode::ListItem {
                children, checked, ..
            } => {
                let checkbox = if let Some(checked) = checked {
                    if *checked { "[x] " } else { "[ ] " }
                } else {
                    ""
                };
                format!(
                    "{}{}",
                    checkbox,
                    children
                        .iter()
                        .map(|child| child.to_markdown())
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            }
            BlockNode::CodeBlock(code_block) => {
                format!(
                    "```{}\n{}\n```",
                    code_block.lang.clone().unwrap_or_default(),
                    code_block.code()
                )
            }
            BlockNode::Table(table) => table.to_markdown(),
            BlockNode::Break { html, .. } => {
                if *html {
                    "<br>".to_string()
                } else {
                    "\n".to_string()
                }
            }
            BlockNode::HorizontalRule { .. } => "---".to_string(),
            BlockNode::Definition {
                identifier,
                url,
                title,
                ..
            } => {
                if let Some(title) = title {
                    format!("[{}]: {} \"{}\"", identifier, url, title)
                } else {
                    format!("[{}]: {}", identifier, url)
                }
            }
            BlockNode::Unknown { .. } => "".to_string(),
        }
        .trim()
        .to_string()
    }
}

impl BlockNode {
    #[allow(clippy::too_many_arguments)]
    fn render_list_item_row(
        content: AnyElement,
        ix: usize,
        options: NodeRenderOptions,
        checked: Option<bool>,
        style: &TextViewStyle,
        line_height: Pixels,
        indent: Pixels,
    ) -> Div {
        h_flex()
            .w_full()
            .min_w_0()
            .relative()
            .items_start()
            .content_start()
            .when(!options.todo && checked.is_none(), |this| {
                // The marker hangs in an indent column, right-aligned against
                // the text like an outside list marker, and steps back in
                // color so the item text leads.
                this.child(
                    div()
                        .flex_none()
                        .min_w(indent)
                        .pr(indent * 0.3)
                        .text_right()
                        .text_color(style.muted_foreground())
                        .child(
                            list_item_prefix(
                                ix,
                                options.list_start,
                                options.ordered,
                                options.depth,
                            )
                            .trim_end()
                            .to_string(),
                        ),
                )
            })
            .when_some(checked, |this, checked| {
                // Todo list checkbox
                let check_svg = if style.is_dark() {
                    CHECK_SVG_DARK
                } else {
                    CHECK_SVG_LIGHT
                };
                this.child(
                    div()
                        .flex()
                        .mr_2()
                        .h(line_height)
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .size(rems(0.9375))
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .border(px(1.5))
                                .border_color(style.muted_foreground())
                                .when(checked, |this| {
                                    this.bg(style.link()).border_color(style.link()).child(
                                        img(Arc::new(Image::from_bytes(
                                            ImageFormat::Svg,
                                            check_svg.to_vec(),
                                        )))
                                        .size(rems(0.75)),
                                    )
                                }),
                        ),
                )
            })
            .child(
                div()
                    // Include the body in intrinsic width measurement, while
                    // still letting it shrink and wrap in a constrained row.
                    .flex_auto()
                    .min_w_0()
                    .overflow_hidden()
                    // A done task steps back so the open ones stand out.
                    .when(checked == Some(true), |this| {
                        this.text_color(style.muted_foreground())
                    })
                    .child(content),
            )
    }

    fn render_list_item(
        item: &BlockNode,
        ix: usize,
        options: NodeRenderOptions,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        match item {
            BlockNode::ListItem {
                children,
                spread,
                checked,
                ..
            } => {
                let body = body_font_size(node_cx, window);
                let indent = body * 1.4;
                div()
                    .w_full()
                    .min_w_0()
                    // Items breathe a little apart, less than paragraphs do.
                    .when(ix > 0, |this| this.pt(body * 0.25))
                    .when(*spread, |this| this.child(div()))
                    .children({
                        let mut items: Vec<Div> = Vec::with_capacity(children.len());

                        for (child_ix, child) in children.iter().enumerate() {
                            match child {
                                BlockNode::Paragraph { .. } => {
                                    let continuation = child_ix > 0;
                                    let last_not_list = continuation
                                        && !matches!(
                                            children[child_ix - 1],
                                            BlockNode::List { .. }
                                        );

                                    let text = child.render_block(
                                        NodeRenderOptions {
                                            depth: options.depth + 1,
                                            todo: checked.is_some(),
                                            is_last: true,
                                            ..options
                                        },
                                        node_cx,
                                        window,
                                        cx,
                                    );

                                    // Continuation paragraph — stack vertically below
                                    // the previous row, indented to align with the text
                                    // column (past bullet/number prefix).
                                    if last_not_list {
                                        if let Some(preceding_row) = items.pop() {
                                            items.push(
                                                div().child(preceding_row).child(
                                                    div()
                                                        .w_full()
                                                        .pl(indent)
                                                        .overflow_hidden()
                                                        .child(text),
                                                ),
                                            );
                                            continue;
                                        }
                                    }

                                    // A paragraph after a nested sub-list still
                                    // belongs to this item: it takes no marker of
                                    // its own, but lines up with the item's text.
                                    if continuation {
                                        items.push(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .pl(indent)
                                                .overflow_hidden()
                                                .child(text),
                                        );
                                        continue;
                                    }

                                    items.push(Self::render_list_item_row(
                                        text,
                                        ix,
                                        options,
                                        *checked,
                                        &node_cx.style,
                                        window.line_height(),
                                        indent,
                                    ));
                                }
                                BlockNode::List { .. } => {
                                    items.push(div().ml(indent).child(child.render_block(
                                        NodeRenderOptions {
                                            depth: options.depth + 1,
                                            todo: checked.is_some(),
                                            is_last: true,
                                            ..options
                                        },
                                        node_cx,
                                        window,
                                        cx,
                                    )));
                                }
                                BlockNode::Root { .. }
                                | BlockNode::Heading { .. }
                                | BlockNode::Blockquote { .. }
                                | BlockNode::CodeBlock(_)
                                | BlockNode::Table(_)
                                | BlockNode::HorizontalRule { .. } => {
                                    let block = child.render_block(
                                        NodeRenderOptions {
                                            depth: options.depth + 1,
                                            todo: checked.is_some(),
                                            is_last: true,
                                            ..options
                                        },
                                        node_cx,
                                        window,
                                        cx,
                                    );

                                    if child_ix == 0 {
                                        items.push(Self::render_list_item_row(
                                            block,
                                            ix,
                                            options,
                                            *checked,
                                            &node_cx.style,
                                            window.line_height(),
                                            indent,
                                        ));
                                    } else {
                                        // Indent continuation blocks to align with a
                                        // nested sub-list (`ml(indent)`) and with
                                        // continuation paragraphs.
                                        items.push(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .pl(indent)
                                                .overflow_hidden()
                                                .child(block),
                                        );
                                    }
                                }
                                BlockNode::ListItem { .. }
                                | BlockNode::Break { .. }
                                | BlockNode::Definition { .. }
                                | BlockNode::Unknown => {}
                            }
                        }
                        items
                    })
                    .into_any_element()
            }
            _ => div().into_any_element(),
        }
    }

    /// Render a Markdown table.
    ///
    /// Columns are sized from the measured max-content width of their cells,
    /// so they line up and fit their content on proportional fonts and mixed
    /// scripts alike. The layout adapts to the frame:
    ///
    /// - Wider than the content: every column fits its content and the spare
    ///   width is shared in proportion to it.
    /// - Narrower: the narrow columns keep their full content width and only
    ///   the widest ones shrink and wrap, all down to one common width (see
    ///   [`Self::render_table_rows`]). Shrinking every column by the same
    ///   ratio would wrap the last word or character of a column that nearly
    ///   fits onto a line of its own.
    /// - Narrower than the column floors: the default layout clips, while
    ///   `style.table` overflow-x: scroll keeps the floors and scrolls
    ///   horizontally, so no content ever becomes unreachable.
    ///
    /// `white_space: nowrap` on `style.table_cell` composes like in CSS: the
    /// refinement keeps cell text on a single line, and the scroll layout
    /// raises the floors to the full content widths so the single-line
    /// columns never shrink.
    fn render_table(
        item: &BlockNode,
        options: &NodeRenderOptions,
        node_cx: &NodeContext,
        text_size: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        // A scrolling column stops shrinking (and the table starts to scroll)
        // at a floor scaled to its content: roughly the width at which the
        // text wraps to `CELL_WRAP_MAX_LINES` lines, clamped between the two
        // bounds so moderate columns can still wrap meaningfully while one
        // huge column cannot push the scroll threshold arbitrarily high.
        const CELL_WRAP_MAX_LINES: f32 = 2.0;
        const CELL_WRAP_MIN_PX: f32 = 160.0;
        const CELL_WRAP_MAX_PX: f32 = 480.0;
        const TABLE_BORDER_PX: f32 = 2.0; // the frame's border_1, left + right

        let table = match item {
            BlockNode::Table(table) => table,
            _ => return div().into_any_element(),
        };

        let style = &node_cx.style;
        let col_count = table
            .children
            .iter()
            .map(|row| row.children.len())
            .max()
            .unwrap_or(0);
        let col_w = measure_table_columns(table, col_count, node_cx, window, cx);
        let scroll = matches!(style.table().overflow.x, Some(Overflow::Scroll));
        let nowrap = style.table_cell().text.white_space == Some(WhiteSpace::Nowrap);
        let rem_size = window.rem_size();
        let wrap_min_px = f32::from(rems(4.).to_pixels(rem_size));
        // Lengths are rounded to device pixels for layout. Round the content
        // widths up, or a column can lose the fraction of a pixel that keeps
        // its text on one line.
        let scale_factor = window.scale_factor();
        let padding_x = table_cell_padding_x(style, rem_size, scale_factor);
        let device_ceil = |width: f32| device_ceil(width, scale_factor);
        let columns: Vec<TableColumn> = col_w
            .iter()
            .enumerate()
            .map(|(ix, &w)| {
                let divider = if ix + 1 < col_count {
                    CELL_BORDER_PX
                } else {
                    0.
                };
                // Widths were measured with the default cell padding.
                let w = table_column_max_width(w, divider, padding_x, scale_factor) + divider;
                let floor = if scroll && nowrap {
                    w
                } else if scroll {
                    (w / CELL_WRAP_MAX_LINES)
                        .clamp(CELL_WRAP_MIN_PX, CELL_WRAP_MAX_PX)
                        .min(w)
                } else {
                    w.min(wrap_min_px)
                };
                let max = device_ceil(w - divider);
                TableColumn {
                    min: device_ceil(floor - divider).min(max),
                    max,
                    divider,
                }
            })
            .collect();

        let rows = Self::render_table_rows(table, &columns, node_cx, window, cx);
        let frame = StyleRefinement::default()
            .text_size(text_size)
            .bg(style
                .table_background()
                .unwrap_or(cx.theme().tokens.colors.surface))
            .border_1()
            .border_color(style.border())
            .refine_style(style.table());
        let body = if scroll {
            let scroll_handle = window
                .use_keyed_state(
                    block_element_id("table-scroll", table.span, options.ix),
                    cx,
                    |_, _| ScrollHandle::default(),
                )
                .read(cx)
                .clone();
            let min_total_w = columns
                .iter()
                .map(|column| column.min + column.divider)
                .sum::<f32>()
                + TABLE_BORDER_PX;
            // Scroll viewport owns the visible frame, including any
            // caller-provided radius. Keeping the border here makes the
            // rounded frame stable while the wider row track moves below it.
            //
            // `horizontal_scroll_area` clips with `overflow_hidden` and
            // delegates the wheel to a sibling `ScrollableMask`, so the
            // gesture is locked to its starting axis and a horizontal swipe
            // is consumed before an ancestor scroller can take its vertical component.
            horizontal_scroll_area(
                block_element_id("table", table.span, options.ix),
                &scroll_handle,
                &frame,
                // Row track sized to `max(viewport, column floors)`:
                // `min_w_full` fills the frame while the columns can still
                // shrink-to-fit (their text wrapping), the definite
                // `w(min_total_w)` keeps the floors once they are reached,
                // letting the track exceed the viewport and scroll.
                div().min_w_full().w(px(min_total_w)).children(rows),
            )
            .into_any_element()
        } else {
            div()
                // Scopes the row ids to this table, as the scroll area's id
                // does, so rows of two tables never share hover state.
                .id(block_element_id("table", table.span, options.ix))
                .w_full()
                .overflow_hidden()
                .refine_style(&frame)
                .children(rows)
                .into_any_element()
        };

        div()
            .pb(block_gap(options, style))
            .w_full()
            .child(body)
            .into_any_element()
    }

    /// Corner radii for the first and last table rows, derived from the
    /// frame radius in `style.table()`.
    ///
    /// GPUI clips children with a rectangular content mask, so a square row
    /// background (e.g. the header fill) pokes out of a rounded table frame
    /// at the corners. Rounding the first row's top and the last row's
    /// bottom corners to the frame radius — inset by the frame's 1px border
    /// sitting between frame and rows — keeps the row fills inside the
    /// frame. (A horizontally scrolled track can still meet the viewport
    /// corner with a square edge mid-scroll; only a rounded content mask
    /// could clip that, and gpui masks are rectangular.)
    fn table_row_corner_radii(style: &TextViewStyle, window: &Window) -> [Option<Pixels>; 4] {
        let rem_size = window.rem_size();
        let inset = |radius: Option<gpui::AbsoluteLength>| {
            radius.map(|radius| (radius.to_pixels(rem_size) - px(1.)).max(px(0.)))
        };
        let radii = &style.table().corner_radii;
        [
            inset(radii.top_left),
            inset(radii.top_right),
            inset(radii.bottom_left),
            inset(radii.bottom_right),
        ]
    }

    /// The table rows, each a flex row laid out on the same column grid.
    ///
    /// Every column is a cell plus slack beside it. A cell grows from zero up
    /// to its content width `max` and never below its floor `min`:
    /// flex layout grows all cells equally and freezes each one that reaches
    /// its content width, so the narrow columns fit their content and the
    /// widest ones share what is left. The slack grows only after every cell
    /// is frozen, so a frame wider than the content spreads the extra width
    /// in proportion to the columns, placed after, around or before the cell
    /// to follow the column alignment.
    ///
    /// A row with fewer cells than the table keeps empty cells in their
    /// place, so its columns line up with the other rows.
    fn render_table_rows(
        table: &Table,
        columns: &[TableColumn],
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        // The slack's share of the frame while any cell is still growing is
        // `SLACK_GROW / (cells * CELL_GROW)`, a negligible fraction of a
        // pixel. The slack factors still add up to `SLACK_GROW`: flex layout
        // hands out only that fraction of the free space when the factors
        // sum to less than one, and the slack must take all of it.
        const CELL_GROW: f32 = 1e6;
        const SLACK_GROW: f32 = 1.0;

        let style = &node_cx.style;
        let col_count = columns.len();
        let total_w = columns.iter().map(|column| column.max).sum::<f32>().max(1.);
        // The slack is part of the column, so it carries the cell's fill and
        // the column divider in the cell's border color.
        let mut slack_style = StyleRefinement::default();
        slack_style.background = style.table_cell().background.clone();
        slack_style.border_color = style.table_cell().border_color;
        let slack = |grow: f32| {
            div()
                .flex_basis(px(0.))
                .flex_grow(grow)
                .flex_shrink(0.)
                .border_color(style.border())
                .refine_style(&slack_style)
        };

        let row_count = table.children.len();
        let [top_left, top_right, bottom_left, bottom_right] =
            Self::table_row_corner_radii(style, window);
        let mut rows = Vec::with_capacity(row_count);
        let mut cell_ordinal = 0;
        for (row_ix, row) in table.children.iter().enumerate() {
            let mut cells = Vec::with_capacity(col_count * 2);
            for (ix, column) in columns.iter().enumerate() {
                let is_last_col = ix + 1 == col_count;
                let align = table.column_align(ix);
                let content = row.children.get(ix).map(|cell| {
                    let leaf_key = table
                        .span
                        .map(|span| TextLeafKey::table_cell(span.start, cell_ordinal));
                    cell_ordinal += 1;
                    cell.children.render(leaf_key, node_cx, window, cx)
                });

                let grow = SLACK_GROW * column.max / total_w;
                let (lead, trail) = match align {
                    ColumnumnAlign::None | ColumnumnAlign::Left => (0., grow),
                    ColumnumnAlign::Center => (grow / 2., grow / 2.),
                    ColumnumnAlign::Right => (grow, 0.),
                };
                if lead > 0. {
                    cells.push(slack(lead).into_any_element());
                }
                cells.push(
                    TableCellElement(
                        div()
                            .flex_basis(px(0.))
                            .flex_grow(CELL_GROW)
                            .min_w(px(column.min))
                            .max_w(px(column.max))
                            .overflow_hidden()
                            // A cell grows to its row's height; its content
                            // is in the middle, as browsers draw `td`.
                            .flex()
                            .flex_col()
                            .justify_center()
                            // Align the content box, not its text: GPUI
                            // paints `text_align` with an offset that
                            // `TextLayout` hit-testing leaves out, so
                            // aligned text could not be selected where it
                            // shows.
                            .when(align == ColumnumnAlign::Center, |this| this.items_center())
                            .when(align == ColumnumnAlign::Right, |this| this.items_end())
                            .px_3()
                            .py(px(7.))
                            .refine_style(&style.table_cell())
                            .children(content)
                            .into_any_element(),
                    )
                    .into_any_element(),
                );
                if trail > 0. || !is_last_col {
                    cells.push(
                        slack(trail)
                            .when(!is_last_col, |this| this.border_r_1())
                            .into_any_element(),
                    );
                }
            }
            rows.push(
                div()
                    // GPUI keys hover state by element id, so each row needs
                    // its own for its hover highlight to follow the pointer.
                    .id(("row", row_ix))
                    .w_full()
                    .when(row_ix < row_count - 1, |this| this.border_b_1())
                    .border_color(style.border())
                    .flex()
                    .flex_row()
                    // The first row is the header, as everywhere else that
                    // reads a table (`to_markdown`). The
                    // refinement comes last so it can override the defaults.
                    .when(row_ix == 0, |this| {
                        this.bg(style.code_background())
                            .text_color(style.foreground())
                            .when_some(top_left, |this, radius| this.rounded_tl(radius))
                            .when_some(top_right, |this, radius| this.rounded_tr(radius))
                            .refine_style(&style.table_head())
                    })
                    .when(row_ix + 1 == row_count, |this| {
                        this.when_some(bottom_left, |this, radius| this.rounded_bl(radius))
                            .when_some(bottom_right, |this, radius| this.rounded_br(radius))
                    })
                    // Body rows only: the header keeps its own fill.
                    .when_some(
                        style.table_row_hover().filter(|_| row_ix > 0),
                        |this, color| this.hover(|this| this.bg(color)),
                    )
                    .children(cells)
                    .into_any_element(),
            );
        }
        rows
    }

    pub(crate) fn render_block(
        &self,
        options: NodeRenderOptions,
        node_cx: &NodeContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let mb = block_gap(&options, &node_cx.style);

        match self {
            BlockNode::Root {
                children,
                align,
                indent,
                ..
            } => div()
                .when_some(*align, |this, align| this.text_align(align))
                .when(*indent, |this| {
                    this.pl(body_font_size(node_cx, window) * 1.4)
                })
                .children(children.into_iter().enumerate().map(move |(ix, node)| {
                    // A nested root (an HTML block container) continues the
                    // flow around it: until it shows a block of its own, it
                    // stands where the container stands.
                    let (is_first, prev) = match flow_position(children, ix) {
                        (true, _) => (options.is_first, options.prev),
                        (false, prev) => (false, prev),
                    };
                    node.render_block(
                        NodeRenderOptions {
                            ix,
                            is_first,
                            prev,
                            is_last: options.is_last && ix + 1 == children.len(),
                            ..options
                        },
                        node_cx,
                        window,
                        cx,
                    )
                }))
                .into_any_element(),
            BlockNode::Paragraph(paragraph) => gapped(
                paragraph.render(
                    paragraph.span.map(|span| TextLeafKey::block(span.start)),
                    node_cx,
                    window,
                    cx,
                ),
                mb,
            ),
            BlockNode::Heading {
                level,
                children,
                span,
            } => {
                let (_, line_height, section_gap) = heading_metrics(*level);
                let refinement = node_cx.style.heading(*level);
                let text_size = heading_size(*level, node_cx, window);
                // The previous block already leaves a gap below itself, so
                // only the rest of the section gap is added here -- the two
                // collapse like CSS margins. A heading right after another one
                // belongs to the same section and stays close. Nested in a
                // list item, a heading sits flush with the item.
                let top = if options.is_first || options.depth > 0 {
                    px(0.)
                } else {
                    match options.prev {
                        PrevBlock::Heading(_) => text_size * 0.25,
                        PrevBlock::Rule => (text_size * section_gap
                            - rule_space(body_font_size(node_cx, window)))
                        .max(px(0.)),
                        PrevBlock::Other => (text_size * section_gap
                            - node_cx.style.paragraph_gap().to_pixels(window.rem_size()))
                        .max(px(0.)),
                    }
                };
                let bottom = if options.is_last {
                    px(0.)
                } else {
                    text_size * HEADING_BOTTOM_GAP
                };

                div()
                    .pt(top)
                    .pb(bottom)
                    .whitespace_normal()
                    .text_size(text_size)
                    .line_height(relative(line_height))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(*level >= 6, |this| {
                        this.text_color(node_cx.style.muted_foreground())
                    })
                    .refine_style(&refinement)
                    .child(children.render(
                        span.map(|span| TextLeafKey::block(span.start)),
                        node_cx,
                        window,
                        cx,
                    ))
                    .into_any_element()
            }
            BlockNode::Blockquote { children, .. } => gapped(
                div()
                    .w_full()
                    .text_color(node_cx.style.muted_foreground())
                    .border_l_2()
                    .border_color(node_cx.style.border())
                    .pl(body_font_size(node_cx, window) * 0.9)
                    .children({
                        let children_len = children.len();
                        children.into_iter().enumerate().map(move |(index, c)| {
                            let is_last = index == children_len - 1;
                            let (is_first, prev) = flow_position(children, index);
                            c.render_block(
                                NodeRenderOptions {
                                    is_first,
                                    prev,
                                    ..options.is_last(is_last)
                                },
                                node_cx,
                                window,
                                cx,
                            )
                        })
                    })
                    .into_any_element(),
                mb,
            ),
            BlockNode::List {
                children,
                ordered,
                start,
                ..
            } => div()
                .w_full()
                .min_w_0()
                .pb(mb)
                .children({
                    let mut items = Vec::with_capacity(children.len());
                    let mut item_index = 0;
                    for (ix, item) in children.into_iter().enumerate() {
                        let is_item = item.is_list_item();

                        items.push(Self::render_list_item(
                            item,
                            item_index,
                            NodeRenderOptions {
                                ix,
                                ordered: *ordered,
                                list_start: *start,
                                ..options
                            },
                            node_cx,
                            window,
                            cx,
                        ));

                        if is_item {
                            item_index += 1;
                        }
                    }
                    items
                })
                .into_any_element(),
            BlockNode::CodeBlock(code_block) => code_block.render(&options, node_cx, window, cx),
            BlockNode::Table { .. } => {
                // Tables are data and read a step denser than the body. The
                // columns are measured while rendering, so they are measured
                // at the same size the cells are laid out with; the actions
                // row below keeps the body size.
                let text_size = body_font_size(node_cx, window) * (14. / 15.);
                window.with_text_style(
                    Some(TextStyleRefinement {
                        font_size: Some(text_size.into()),
                        ..Default::default()
                    }),
                    |window| {
                        Self::render_table(self, &options, node_cx, text_size, window, cx)
                            .into_any_element()
                    },
                )
            }
            BlockNode::HorizontalRule { .. } => {
                // A section break: a hairline with more room around it than
                // a paragraph gap. The previous block's own gap counts toward
                // the space above, as with headings.
                let space = rule_space(body_font_size(node_cx, window));
                let top = if options.is_first || options.depth > 0 {
                    px(0.)
                } else {
                    let above = match options.prev {
                        PrevBlock::Rule => space,
                        PrevBlock::Heading(level) => {
                            heading_size(level, node_cx, window) * HEADING_BOTTOM_GAP
                        }
                        PrevBlock::Other => {
                            node_cx.style.paragraph_gap().to_pixels(window.rem_size())
                        }
                    };
                    (space - above).max(px(0.))
                };
                div()
                    .pt(top)
                    .when(!options.is_last, |this| this.pb(space))
                    .child(div().bg(node_cx.style.border()).h(px(1.)))
                    .into_any_element()
            }
            BlockNode::Break { .. } => div().into_any_element(),
            BlockNode::Unknown { .. } | BlockNode::Definition { .. } => div().into_any_element(),
            _ => {
                if cfg!(debug_assertions) {
                    tracing::warn!("unknown implementation: {:?}", self);
                }

                div().into_any_element()
            }
        }
    }
}

// CresoEdit patch (#502).
#[cfg(test)]
mod table_fit_tests;

/// CresoEdit patch (#504): the top padding of a code block, which keeps its
/// first line below the language label or the caller's actions in the
/// top-right corner.
///
/// The actions sit `top_2` (0.5rem) from the top and hold one `xsmall`
/// control row (1.25rem), so they need 1.75rem plus a 0.25rem gap. Both are
/// in rems, so the clearance follows the window's `rem_size` (interface
/// zoom) instead of a fixed pixel height.
pub(crate) fn code_block_top_padding(lang_label: bool, actions: bool) -> DefiniteLength {
    if actions {
        rems(2.).into()
    } else if lang_label {
        px(28.).into()
    } else {
        px(14.).into()
    }
}

// CresoEdit patch (#504).
#[cfg(test)]
mod code_block_actions_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraph_highlights_preserve_overlaps_and_utf8_boundaries() {
        let mut app = gpui::TestApp::new();
        let mut window = app.open_window(|_, _| gpui::Empty);
        window.update(|_, _, cx| {
            cx.set_global(crate::Theme::default());
            let context = NodeContext::default();
            let link = LinkMark {
                url: "https://example.com".into(),
                ..Default::default()
            };
            let paragraph = Paragraph {
                children: vec![
                    InlineNode::new("a中😀").marks(vec![
                        (0..8, TextMark::default().bold()),
                        (1..8, TextMark::default().italic()),
                        (4..8, TextMark::default().code()),
                    ]),
                    InlineNode::new("文b").marks(vec![
                        (0..4, TextMark::default().link(link.clone())),
                        (0..3, TextMark::default().bold()),
                    ]),
                ],
                ..Default::default()
            };
            let measured = paragraph.inline_highlights(&context, cx);
            let (text, highlights, links) = paragraph.plain_render(&context, cx);
            assert_eq!(text.as_ref(), "a中😀文b");
            assert_eq!(links, vec![(8..12, link)]);
            for spans in [&measured, &highlights] {
                assert_eq!(
                    spans
                        .iter()
                        .map(|(range, _)| range.clone())
                        .collect::<Vec<_>>(),
                    vec![0..1, 1..4, 4..8, 8..11, 11..12]
                );
                for ix in [1, 2] {
                    assert_eq!(spans[ix].1.style.font_weight, Some(FontWeight::BOLD));
                    assert_eq!(spans[ix].1.style.font_style, Some(FontStyle::Italic));
                }
                assert!(spans[2].1.code);
                assert_eq!(spans[2].1.font_size_scale, Some(0.875));
                assert_eq!(spans[3].1.style.font_weight, Some(FontWeight::BOLD));
                assert_eq!(spans[3].1.style.font_style, None);
                assert!(!spans[3].1.code);
                assert_eq!(spans[4].1.style.font_weight, None);
            }
            assert!(highlights[3..].iter().all(|(_, highlight)| {
                highlight.style.color == Some(context.style.link())
                    && highlight.style.underline.is_some()
            }));
            let items = paragraph.inline_flow_items(None, &context, cx);
            let [
                InlineFlowItem::Text {
                    text: flow_text,
                    highlights: flow_highlights,
                    links: flow_links,
                    ..
                },
            ] = items.as_slice()
            else {
                panic!("one text item");
            };
            assert_eq!(flow_text, &text);
            assert_eq!(**flow_highlights, *highlights);
            assert_eq!(**flow_links, *links);

            // Public callers can supply marks extending into the next node.
            let paragraph = Paragraph {
                children: vec![
                    InlineNode::new("a").marks(vec![(0..2, TextMark::default().bold())]),
                    InlineNode::new("bc").marks(vec![(0..2, TextMark::default().italic())]),
                ],
                ..Default::default()
            };
            let highlights = paragraph.inline_highlights(&context, cx);
            assert_eq!(
                highlights
                    .iter()
                    .map(|(range, _)| range.clone())
                    .collect::<Vec<_>>(),
                vec![0..1, 1..2, 2..3]
            );
            assert_eq!(highlights[1].1.style.font_weight, Some(FontWeight::BOLD));
            assert_eq!(highlights[1].1.style.font_style, Some(FontStyle::Italic));
            assert_eq!(highlights[2].1.style.font_weight, None);
        });
    }

    #[test]
    fn paragraph_highlight_builders_merge_each_mark_once() {
        use super::super::inline::COMBINED_HIGHLIGHT_INPUTS;

        let mut app = gpui::TestApp::new();
        let mut window = app.open_window(|_, _| gpui::Empty);
        window.update(|_, _, cx| {
            cx.set_global(crate::Theme::default());
            let context = NodeContext::default();
            let inputs = || COMBINED_HIGHLIGHT_INPUTS.with(|inputs| inputs.get());
            for node_count in [64, 128] {
                let paragraph = Paragraph {
                    children: (0..node_count)
                        .map(|_| {
                            InlineNode::new("a中😀").marks(vec![
                                (0..8, TextMark::default().bold()),
                                (1..8, TextMark::default().italic()),
                                (4..8, TextMark::default().code()),
                            ])
                        })
                        .collect(),
                    ..Default::default()
                };
                let before = inputs();
                paragraph.inline_highlights(&context, cx);
                assert_eq!(inputs() - before, 3 * node_count);
                let before = inputs();
                paragraph.plain_render(&context, cx);
                assert_eq!(inputs() - before, 3 * node_count);
                let before = inputs();
                paragraph.inline_flow_items(None, &context, cx);
                assert_eq!(inputs() - before, 3 * node_count);
            }
        });
    }

    #[test]
    fn mark_sets_a_readable_text_color_with_its_background() {
        use gpui::{Empty, TestApp};
        let mut app = TestApp::new();
        let mut window = app.open_window(|_, _| Empty);
        window.update(|_, _, cx| {
            cx.set_global(crate::Theme::default());
            let node_cx = NodeContext::default();

            // The default `<mark>` yellow needs dark text, whatever the theme's
            // text color is (light in a dark theme).
            let yellow: Hsla = gpui::rgb(0xfef08a).into();
            let style = mark_highlight(&TextMark::default().highlight(yellow), &node_cx, cx).style;
            assert_eq!(style.background_color, Some(yellow));
            assert_eq!(style.color, Some(gpui::black()));

            // A dark custom highlight gets light text instead.
            let navy: Hsla = gpui::rgb(0x1e3a8a).into();
            let style = mark_highlight(&TextMark::default().highlight(navy), &node_cx, cx).style;
            assert_eq!(style.color, Some(gpui::white()));

            // A translucent mark is composited with the theme surface before
            // choosing the text color. Fully transparent marks keep inherited ink.
            let translucent_black: Hsla = gpui::rgba(0x00000080).into();
            let translucent_white: Hsla = gpui::rgba(0xffffff4d).into();
            assert_eq!(
                mark_text_color(translucent_black, gpui::white()),
                gpui::black()
            );
            assert_eq!(
                mark_text_color(translucent_white, gpui::black()),
                gpui::white()
            );
            let transparent: Hsla = gpui::rgba(0x00000000).into();
            let style =
                mark_highlight(&TextMark::default().highlight(transparent), &node_cx, cx).style;
            assert_eq!(style.color, None);

            // Text that is not marked keeps the inherited color.
            let style = mark_highlight(&TextMark::default().bold(), &node_cx, cx).style;
            assert_eq!(style.color, None);
        });
    }

    #[test]
    fn translucent_mark_cache_tracks_theme_background() {
        use gpui::{Empty, TestApp};
        let mut app = TestApp::new();
        let mut window = app.open_window(|_, _| Empty);
        window.update(|_, _, cx| {
            cx.set_global(crate::Theme::default());
            let paragraph = Paragraph {
                children: vec![InlineNode::new("mark").marks(vec![(
                    0..4,
                    TextMark::default().highlight(gpui::rgba(0x00000033).into()),
                )])],
                ..Default::default()
            };
            let context = NodeContext::default();
            crate::Theme::global_mut(cx).tokens.colors.background = gpui::white();
            let (_, light, _) = paragraph.plain_render(&context, cx);
            assert_eq!(light[0].1.style.color, Some(gpui::black()));
            crate::Theme::global_mut(cx).tokens.colors.background = gpui::black();
            let (_, dark, _) = paragraph.plain_render(&context, cx);
            assert_eq!(dark[0].1.style.color, Some(gpui::white()));
        });
    }

    /// The text, highlights and links of each text item of an inline flow.
    fn flow_texts(
        items: &[InlineFlowItem],
    ) -> Vec<(
        SharedString,
        Arc<[(Range<usize>, InlineHighlight)]>,
        Arc<[(Range<usize>, LinkMark)]>,
    )> {
        items
            .iter()
            .filter_map(|item| match item {
                InlineFlowItem::Text {
                    text,
                    highlights,
                    links,
                    ..
                } => Some((text.clone(), highlights.clone(), links.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn inline_flow_text_is_kept_between_frames_and_layered_per_frame() {
        use super::super::inline::COMBINED_HIGHLIGHT_INPUTS;

        let mut app = gpui::TestApp::new();
        let mut window = app.open_window(|_, _| gpui::Empty);
        window.update(|_, _, cx| {
            cx.set_global(crate::Theme::default());
            let context = NodeContext::default();
            let inputs = || COMBINED_HIGHLIGHT_INPUTS.with(|inputs| inputs.get());
            let cached =
                |paragraph: &Paragraph| paragraph.render_cache.flow.lock().unwrap().clone();
            let mut paragraph = Paragraph::default();
            paragraph
                .push(InlineNode::new("call ").marks(vec![(0..5, TextMark::default().bold())]));
            paragraph
                .push(InlineNode::new("run()").marks(vec![(0..5, TextMark::default().code())]));
            paragraph.push(InlineNode::image(ImageNode::default()));
            paragraph.push(InlineNode::new("after"));

            let first = paragraph.inline_flow_items(None, &context, cx);
            assert_eq!(first.len(), 3);
            let built = cached(&paragraph).expect("the first frame fills the cache");

            // A frame that changes nothing merges no marks and keeps the cache.
            let before = inputs();
            let again = paragraph.inline_flow_items(None, &context, cx);
            assert_eq!(inputs(), before);
            assert!(Arc::ptr_eq(&built, &cached(&paragraph).unwrap()));
            assert_eq!(flow_texts(&again), flow_texts(&first));
            assert!(matches!(again[1], InlineFlowItem::Image { .. }));

            // A clone carries the cache; a change to its children drops it.
            let mut clone = paragraph.clone();
            assert!(Arc::ptr_eq(&built, &cached(&clone).unwrap()));
            clone.push(InlineNode::new(" more"));
            assert!(cached(&clone).is_none());
            let items = clone.inline_flow_items(None, &context, cx);
            assert_eq!(flow_texts(&items)[1].0.as_ref(), "after more");
            assert!(Arc::ptr_eq(&built, &cached(&paragraph).unwrap()));
        });
    }

    /// A frame that layers nothing on a text hands the flow the highlights
    /// and links its paragraph cached, not copies, so the flow's layout key
    /// finds them unchanged by pointer.
    #[test]
    fn inline_flow_items_share_the_cached_highlights_and_links() {
        let mut app = gpui::TestApp::new();
        let mut window = app.open_window(|_, _| gpui::Empty);
        window.update(|_, _, cx| {
            cx.set_global(crate::Theme::default());
            let link = TextMark::default().link(LinkMark {
                url: "https://example.com".into(),
                ..Default::default()
            });
            let mut paragraph = Paragraph::default();
            paragraph.push(InlineNode::new("see ").marks(vec![(0..3, link)]));
            paragraph
                .push(InlineNode::new("run()").marks(vec![(0..5, TextMark::default().code())]));
            let shares_cache = |context: &NodeContext, cx: &mut gpui::App| {
                let items = paragraph.inline_flow_items(None, context, cx);
                let [
                    InlineFlowItem::Text {
                        highlights, links, ..
                    },
                ] = &items[..]
                else {
                    panic!("one text item");
                };
                let flow = paragraph.render_cache.flow.lock().unwrap().clone().unwrap();
                Arc::ptr_eq(highlights, &flow.texts[0].highlights)
                    && Arc::ptr_eq(links, &flow.texts[0].links)
            };

            // Frame after frame.
            assert!(shares_cache(&NodeContext::default(), cx));
            assert!(shares_cache(&NodeContext::default(), cx));
        });
    }

    #[test]
    fn inline_flow_cache_follows_style_theme_and_links() {
        use gpui::{Empty, TestApp};
        let mut app = TestApp::new();
        let mut window = app.open_window(|_, _| Empty);
        window.update(|_, _, cx| {
            cx.set_global(crate::Theme::default());
            let link = |url: &str| {
                TextMark::default().link(LinkMark {
                    url: url.to_string().into(),
                    ..Default::default()
                })
            };
            let mut by_reference = TextMark::default();
            by_reference.link = Some(LinkMark {
                identifier: Some("ref".into()),
                ..Default::default()
            });
            // "code live dead cited mark", with inline code to make it a flow.
            let mut paragraph = Paragraph::default();
            paragraph.push(InlineNode::new("code").marks(vec![(0..4, TextMark::default().code())]));
            paragraph.push(InlineNode::new(" live dead cited mark").marks(vec![
                (1..5, link("https://live.example")),
                (6..10, link("app://dead")),
                (11..16, by_reference),
                (
                    17..21,
                    TextMark::default().highlight(gpui::rgba(0x00000033).into()),
                ),
            ]));
            let render = |node_cx: &NodeContext, cx: &mut App| {
                let items = paragraph.inline_flow_items(None, node_cx, cx);
                let [(_, highlights, links)] = flow_texts(&items).try_into().unwrap();
                let urls: Vec<_> = links
                    .iter()
                    .map(|(range, link)| (range.clone(), link.url.to_string()))
                    .collect();
                (highlights, urls)
            };
            let at = |highlights: &[(Range<usize>, InlineHighlight)], ix: usize| {
                highlights
                    .iter()
                    .find(|(range, _)| range.contains(&ix))
                    .map(|(_, highlight)| highlight.style)
                    .unwrap_or_default()
            };

            crate::Theme::global_mut(cx).tokens.colors.background = gpui::white();
            let mut node_cx = NodeContext::default();
            let (highlights, urls) = render(&node_cx, cx);
            assert_eq!(urls[2], (15..20, String::new()), "no definition yet");
            assert_eq!(at(&highlights, 21).color, Some(gpui::black()));

            // A definition arriving later in the document resolves the link.
            node_cx.link_refs.insert(
                "ref".into(),
                LinkMark {
                    url: "https://cited.example".into(),
                    ..Default::default()
                },
            );
            let (_, urls) = render(&node_cx, cx);
            assert_eq!(urls[2], (15..20, "https://cited.example".to_string()));

            // A mark's text color follows the theme background.
            crate::Theme::global_mut(cx).tokens.colors.background = gpui::black();
            let (highlights, _) = render(&node_cx, cx);
            assert_eq!(at(&highlights, 21).color, Some(gpui::white()));

            // Link colors follow the style.
            node_cx.style = Arc::new(TextViewStyle::default().with_link(gpui::red()));
            let (highlights, _) = render(&node_cx, cx);
            assert_eq!(at(&highlights, 5).color, Some(gpui::red()));
        });
    }

    fn cached_column_widths(table: &Table) -> Arc<TableColumnWidths> {
        table.column_widths_cache.0.lock().unwrap().clone().unwrap()
    }

    #[test]
    fn a_table_in_a_blockquote_is_measured_at_its_own_size() {
        use crate::text::inline::test_draw::in_prepaint;
        use crate::text::inline::test_fonts::{BODY, WideMonoTextSystem};
        use gpui::TestApp;

        let quote = BlockNode::Blockquote {
            children: vec![BlockNode::Table(table_of(
                vec![vec![plain_cell("0123456789")]],
                vec![],
            ))],
            span: None,
        };
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        in_prepaint(&mut app, move |window, cx| {
            cx.set_global(crate::Theme::default());
            window.with_text_style(
                Some(
                    StyleRefinement::default()
                        .font_family(BODY)
                        .text_size(px(15.))
                        .text,
                ),
                |window| {
                    let node_cx = NodeContext {
                        body_font_size: px(15.),
                        ..Default::default()
                    };
                    quote.render_block(NodeRenderOptions::default(), &node_cx, window, cx);
                    let BlockNode::Blockquote { children, .. } = &quote else {
                        unreachable!()
                    };
                    let BlockNode::Table(table) = &children[0] else {
                        unreachable!()
                    };
                    // Ten glyphs at the table's 14px size, plus 24px cell padding.
                    assert_eq!(cached_column_widths(table).widths, vec![94.]);
                },
            );
        });
    }

    #[test]
    fn table_columns_cache_preserves_plain_widths_and_clones() {
        use crate::text::inline::test_draw::in_prepaint;
        use crate::text::inline::test_fonts::{BODY, WideMonoTextSystem, record_shaped_lines};
        use gpui::{Refineable as _, TestApp, TextStyle};

        let long = "é界".repeat(2048);
        let table = table_of(
            vec![
                vec![plain_cell(&format!(" \t{long} \nshort\n ")), plain_cell("")],
                vec![plain_cell("short")],
                vec![],
                vec![plain_cell(""), plain_cell("a\nabcdefghijklmnop")],
            ],
            vec![],
        );
        let uncached = table.clone();
        let node_cx = NodeContext::default();
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        let (table, node_cx, cached) = in_prepaint(&mut app, move |window, cx| {
            window.set_rem_size(px(20.));
            let style = TextStyle {
                font_family: BODY.into(),
                font_size: rems(1.).into(),
                ..Default::default()
            };
            let cached =
                window.with_text_style(Some(style.subtract(&Default::default())), |window| {
                    let (widths, shaped) = record_shaped_lines(|| {
                        measure_table_columns(&table, 2, &node_cx, window, cx)
                    });
                    assert_eq!(widths, vec![40960. + CELL_PAD_PX + CELL_BORDER_PX, 184.]);
                    assert!(shaped.iter().any(|line| line == &long));
                    assert_eq!(
                        table, uncached,
                        "derived widths do not change table equality"
                    );
                    assert!(uncached.column_widths_cache.0.lock().unwrap().is_none());

                    let cached = cached_column_widths(&table);
                    let cloned = table.clone();
                    for same in [&table, &cloned] {
                        let (again, shaped) = record_shaped_lines(|| {
                            measure_table_columns(same, 2, &node_cx, window, cx)
                        });
                        assert_eq!(again, widths);
                        assert!(shaped.is_empty());
                        assert!(Arc::ptr_eq(&cached, &cached_column_widths(same)));
                    }

                    // A different column count changes which cells draw borders.
                    assert_eq!(
                        measure_table_columns(&cloned, 3, &node_cx, window, cx),
                        vec![widths[0], widths[1] + CELL_BORDER_PX, CELL_MIN_PX]
                    );
                    assert!(!Arc::ptr_eq(&cached, &cached_column_widths(&cloned)));
                    assert!(Arc::ptr_eq(&cached, &cached_column_widths(&table)));
                    assert!(
                        measure_table_columns(&Table::default(), 0, &node_cx, window, cx)
                            .is_empty()
                    );
                    cached
                });
            (table, node_cx, cached)
        });
        // A parsed table can be rendered in another window. Do not reuse a
        // pixel-width cache from a different window's text system.
        in_prepaint(&mut app, move |window, cx| {
            window.set_rem_size(cached.rem_size);
            window.with_text_style(
                Some(cached.text_styles.body.subtract(&Default::default())),
                |window| {
                    measure_table_columns(&table, 2, &node_cx, window, cx);
                    assert!(!Arc::ptr_eq(&cached, &cached_column_widths(&table)));
                },
            );
        });
    }

    #[test]
    fn table_columns_cache_tracks_typography() {
        use crate::text::inline::test_draw::in_prepaint;
        use crate::text::inline::test_fonts::{BODY, MONO, WideMonoTextSystem};
        use gpui::{Refineable as _, TestApp, TextStyle};

        let code = "0123456789";
        let mut paragraph = Paragraph::default();
        paragraph
            .push(InlineNode::new(code).marks(vec![(0..code.len(), TextMark::default().code())]));
        let table = table_of(
            vec![vec![
                plain_cell(code),
                TableCell {
                    children: paragraph,
                    width: None,
                },
            ]],
            vec![],
        );
        let base = TextStyle {
            font_family: BODY.into(),
            font_size: rems(1.).into(),
            ..Default::default()
        };
        let mut larger = base.clone();
        larger.font_size = rems(2.).into();
        let mut bold = base.clone();
        bold.font_weight = FontWeight::BOLD;
        let mut mono = base.clone();
        mono.font_family = MONO.into();
        let normal_code = HighlightStyle::default();
        let bold_code = HighlightStyle {
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        };
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        in_prepaint(&mut app, move |window, cx| {
            let mut previous = None;
            for (style, rem_size, family, inline_code, expected) in [
                (base.clone(), 20., MONO, normal_code, [125., 207.]),
                (base.clone(), 30., MONO, normal_code, [175., 294.5]),
                (larger, 20., MONO, normal_code, [225., 382.]),
                (bold, 20., MONO, normal_code, [175., 250.75]),
                (mono, 20., MONO, normal_code, [225., 207.]),
                (base.clone(), 20., MONO, normal_code, [125., 207.]),
                (base.clone(), 20., BODY, normal_code, [125., 119.5]),
                (base.clone(), 20., MONO, normal_code, [125., 207.]),
                (base, 20., MONO, bold_code, [125., 250.75]),
            ] {
                let mut theme = crate::Theme::default();
                theme.tokens.typography.mono = family.into();
                cx.set_global(theme);
                window.set_rem_size(px(rem_size));
                let node_cx = NodeContext {
                    style: Arc::new(TextViewStyle::default().with_inline_code(inline_code)),
                    ..Default::default()
                };
                window.with_text_style(Some(style.subtract(&Default::default())), |window| {
                    let widths = measure_table_columns(&table, 2, &node_cx, window, cx);
                    for (width, expected) in widths.iter().zip(expected) {
                        assert!((width - expected).abs() < 0.01, "{width} != {expected}");
                    }
                    let cached = cached_column_widths(&table);
                    if let Some(previous) = previous.replace(cached.clone()) {
                        assert!(!Arc::ptr_eq(&previous, &cached));
                    }
                    assert_eq!(
                        measure_table_columns(&table, 2, &node_cx, window, cx),
                        widths
                    );
                    assert!(Arc::ptr_eq(&cached, &cached_column_widths(&table)));
                });
            }
        });
    }

    #[test]
    fn table_columns_cache_is_rebuilt_for_reparsed_tables() {
        use crate::text::format::markdown;
        use crate::text::inline::test_draw::in_prepaint;
        use crate::text::inline::test_fonts::{BODY, WideMonoTextSystem};
        use gpui::{Refineable as _, TestApp, TextStyle};

        let mut node_cx = NodeContext::default();
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        in_prepaint(&mut app, move |window, cx| {
            let style = TextStyle {
                font_family: BODY.into(),
                font_size: px(20.).into(),
                ..Default::default()
            };
            window.with_text_style(Some(style.subtract(&Default::default())), |window| {
                let mut previous = None;
                for (text, expected) in [("longer cell", 134.), ("x", CELL_MIN_PX)] {
                    let source = format!("| h |\n| - |\n| {text} |\n");
                    let document = markdown::parse(&source, &mut node_cx).unwrap();
                    let BlockNode::Table(table) = &document.blocks[0] else {
                        panic!("expected a parsed table");
                    };
                    assert!(table.column_widths_cache.0.lock().unwrap().is_none());
                    assert_eq!(
                        measure_table_columns(table, 1, &node_cx, window, cx),
                        vec![expected]
                    );
                    let cached = cached_column_widths(table);
                    if let Some(previous) = previous.replace(cached.clone()) {
                        assert!(!Arc::ptr_eq(&previous, &cached));
                    }
                    assert_eq!(document.source.as_ref(), source);
                }
            });
        });
    }

    /// Table columns are sized from shaped text, so a column of inline code
    /// has to be measured in the code family. Measured in the body font, the
    /// wide-mono test font makes `col_w` come out at half the rendered width.
    #[test]
    fn table_column_of_inline_code_cells_fits_the_mono_width() {
        use crate::text::inline::test_fonts::{MONO, WideMonoTextSystem};
        use gpui::{Empty, TestApp};

        let code = "method_name()";
        let mut paragraph = Paragraph::default();
        paragraph
            .push(InlineNode::new(code).marks(vec![(0..code.len(), TextMark::default().code())]));
        let table = Table {
            children: vec![TableRow {
                children: vec![TableCell {
                    children: paragraph,
                    width: None,
                }],
            }],
            column_aligns: vec![],
            span: None,
            column_widths_cache: TableColumnWidthsCache::default(),
        };
        let node_cx = NodeContext::default();

        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        let mut window = app.open_window(|_, _| Empty);
        let (col_w, font_size) = window.update(|_, window, cx| {
            let mut theme = crate::Theme::default();
            theme.tokens.typography.mono = MONO.into();
            cx.set_global(theme);
            let font_size = window.text_style().font_size.to_pixels(window.rem_size());
            (
                measure_table_columns(&table, 1, &node_cx, window, cx),
                font_size,
            )
        });

        let mono_w = f32::from(WideMonoTextSystem::width_of(code, MONO, font_size * 0.875));
        assert!(
            (col_w[0]
                - (mono_w + CELL_PAD_PX + crate::text::inline_flow::INLINE_CODE_PADDING * 2.))
                .abs()
                < 0.01,
            "col_w {} must fit the mono width {} plus padding {}",
            col_w[0],
            mono_w,
            CELL_PAD_PX
        );
    }

    /// A column must fit the images in its cells, as a browser's column fits
    /// its `<img>`: an image adds no text, so its cell is measured again
    /// outside the cache, where its explicit size counts. Measured at a
    /// fixed 100x50 so the test needs no image to load.
    #[test]
    fn table_column_of_an_image_cell_fits_the_image_width() {
        use crate::text::inline::test_draw::in_prepaint;
        use crate::text::inline::test_fonts::{BODY, WideMonoTextSystem};
        use gpui::{Refineable as _, TestApp, TextStyle};

        let mut paragraph = Paragraph::default();
        paragraph.push(InlineNode::image(ImageNode {
            url: "https://example.com/photo.png".into(),
            width: Some(px(100.).into()),
            height: Some(px(50.).into()),
            ..Default::default()
        }));
        let table = Table {
            children: vec![TableRow {
                children: vec![TableCell {
                    children: paragraph,
                    width: None,
                }],
            }],
            column_aligns: vec![],
            span: None,
            column_widths_cache: TableColumnWidthsCache::default(),
        };
        let node_cx = NodeContext::default();

        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        in_prepaint(&mut app, move |window, cx| {
            let style = TextStyle {
                font_family: BODY.into(),
                font_size: px(20.).into(),
                ..Default::default()
            };
            window.with_text_style(Some(style.subtract(&Default::default())), |window| {
                assert_eq!(
                    measure_table_columns(&table, 1, &node_cx, window, cx),
                    vec![100. + CELL_PAD_PX]
                );
            });
        });
    }

    #[test]
    fn code_block_highlights_are_cached_by_highlighter_identity() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let calls = Arc::new(AtomicUsize::new(0));
        let calls_for_highlighter = calls.clone();
        let highlighter: Arc<CodeBlockHighlighterFn> = Arc::new(move |_| {
            calls_for_highlighter.fetch_add(1, Ordering::Relaxed);
            Vec::new()
        });
        let block = CodeBlock::new("fn main() {}".into(), Some("rust".into()), None::<Span>);

        block.highlighted_styles(&highlighter);
        block.highlighted_styles(&highlighter);
        assert_eq!(calls.load(Ordering::Relaxed), 1);

        let replacement: Arc<CodeBlockHighlighterFn> = Arc::new(|_| Vec::new());
        block.highlighted_styles(&replacement);
        assert!(Arc::ptr_eq(
            &block
                .highlight_cache
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .highlighter,
            &replacement
        ));
    }

    #[test]
    fn a_new_highlighter_replaces_styles_instead_of_reusing_the_cache() {
        // Swapping the highlighter is how a theme change reaches a code block:
        // the parsed document is untouched, so the styles must come from the
        // new highlighter rather than from the styles cached for the old one.
        let light: Arc<CodeBlockHighlighterFn> = Arc::new(|_| {
            vec![(
                0..2,
                HighlightStyle {
                    color: Some(gpui::rgb(0x0000ff).into()),
                    ..Default::default()
                },
            )]
        });
        let dark: Arc<CodeBlockHighlighterFn> = Arc::new(|_| {
            vec![(
                0..2,
                HighlightStyle {
                    color: Some(gpui::rgb(0xffff00).into()),
                    ..Default::default()
                },
            )]
        });
        let block = CodeBlock::from_code("42", Some("json"));

        let light_styles = block.highlighted_styles(&light);
        let dark_styles = block.highlighted_styles(&dark);

        assert_eq!(light_styles[0].1.color, Some(gpui::rgb(0x0000ff).into()));
        assert_eq!(dark_styles[0].1.color, Some(gpui::rgb(0xffff00).into()));
        assert_eq!(block.code(), "42", "the document must survive the swap");
    }

    /// Build a paragraph whose combined `state.text` is the concatenation of
    /// its children (mirroring `Paragraph::render`), then set the paragraph
    /// selection so `selected_source` can be exercised without a real paint.
    fn paragraph_with_children(children: Vec<InlineNode>) -> Paragraph {
        let combined: String = children.iter().map(|c| c.text.to_string()).collect();
        let paragraph = Paragraph {
            span: None,
            children,
            link_refs: HashMap::new(),
            state: Arc::new(Mutex::new(InlineState::default())),
            render_cache: ParagraphRenderCache::default(),
        };
        if let Ok(mut state) = paragraph.state.lock() {
            state.set_text(combined.into());
        }
        paragraph
    }

    fn set_paragraph_selection(paragraph: &Paragraph, range: Range<usize>) {
        if let Ok(mut state) = paragraph.state.lock() {
            state.selection = Some(range.into());
        }
    }

    fn selected_paragraph(text: &str) -> Paragraph {
        let len = text.len();
        let paragraph = paragraph_with_children(vec![
            InlineNode::new(text).marks(vec![(0..len, TextMark::default())]),
        ]);
        set_paragraph_selection(&paragraph, 0..len);
        paragraph
    }

    /// A drag that starts in a table cell stays in it, so the copy is the
    /// cell's text alone: no pipes, no delimiter row, no other cells or rows.
    #[test]
    fn a_selection_in_one_table_cell_copies_only_that_cell() {
        let table = table_of(
            vec![
                vec![plain_cell("Name"), plain_cell("Age")],
                vec![
                    TableCell {
                        children: selected_paragraph("Alice"),
                        width: None,
                    },
                    plain_cell("30"),
                ],
            ],
            vec![ColumnumnAlign::Left, ColumnumnAlign::Right],
        );
        let block = BlockNode::Table(table);
        assert_eq!(block.selected_text().trim(), "Alice");
    }

    /// A cell holding plain text, as `Table::to_markdown` and
    /// `Table::table_data` see it (neither needs a selection).
    fn plain_cell(text: &str) -> TableCell {
        TableCell {
            children: Paragraph::new(text.to_string()),
            width: None,
        }
    }

    fn table_of(rows: Vec<Vec<TableCell>>, column_aligns: Vec<ColumnumnAlign>) -> Table {
        Table {
            children: rows
                .into_iter()
                .map(|children| TableRow { children })
                .collect(),
            column_aligns,
            span: None,
            column_widths_cache: TableColumnWidthsCache::default(),
        }
    }

    #[test]
    fn test_image_node_source() {
        use gpui::{ImageFormat, ImageSource, Resource};

        fn image_node(url: &str) -> ImageNode {
            ImageNode {
                url: url.into(),
                ..Default::default()
            }
        }

        // Document-provided values stay URI-backed, including `file://` and
        // scheme-less strings, so the document never gets implicit
        // filesystem access through `Resource::Embedded`.
        fn assert_uri(url: &str) {
            match image_node(url).source() {
                ImageSource::Resource(Resource::Uri(uri)) => assert_eq!(uri.as_ref(), url),
                _ => panic!("expected Uri for {url:?}"),
            }
        }
        assert_uri("https://example.com/logo.png");
        assert_uri("http://example.com/logo.png");
        assert_uri("website/public/logo.svg");
        assert_uri("./images/a.png");
        assert_uri("../images/a.png");
        assert_uri("/absolute/path/logo.svg");
        assert_uri("file:///absolute/path/logo.svg");
        assert_uri(r"C:\images\logo.png");
        assert_uri("docs/a:b.png");
        assert_uri("data:text/plain;base64,aGVsbG8=");

        // A `data:` image is decoded once and the same decoded image is
        // handed to every render.
        let node = image_node("data:image/png;base64,iVBORw0KGgo=");
        let ImageSource::Image(first) = node.source() else {
            panic!("expected an embedded image");
        };
        assert_eq!(first.format(), ImageFormat::Png);
        assert_eq!(first.bytes(), b"\x89PNG\r\n\x1a\n");
        let ImageSource::Image(second) = node.source() else {
            panic!("expected an embedded image");
        };
        assert!(Arc::ptr_eq(&first, &second));
    }

    /// Images with nothing between them share a line, as a browser draws
    /// `<img>` inline; the plain image path stacked them one per row.
    #[test]
    fn a_paragraph_of_several_images_is_an_inline_flow() {
        use crate::text::format::markdown;

        let mut node_cx = NodeContext::default();
        for (source, expected) in [
            ("![a](a.png)", true),
            ("![a](a.png)![b](b.png)", true),
            (
                "[![a](a.png)](https://a.com)[![b](b.png)](https://b.com)",
                true,
            ),
            ("![a](a.png) ![b](b.png)", true),
        ] {
            let document = markdown::parse(source, &mut node_cx).unwrap();
            let BlockNode::Paragraph(paragraph) = &document.blocks[0] else {
                panic!("expected a paragraph for {source}");
            };
            assert_eq!(paragraph.should_render_inline_flow(), expected, "{source}");
        }
    }

    /// Superscript and subscript change size and baseline, which a plain
    /// `Inline` cannot paint, so a script mark takes the inline flow.
    #[test]
    fn a_paragraph_with_a_superscript_is_an_inline_flow() {
        use crate::text::format::markdown;

        let mut node_cx = NodeContext::default();
        for (source, expected) in [
            ("plain body", false),
            ("mc<sup>2</sup>", true),
            ("H<sub>2</sub>O", true),
        ] {
            let document = markdown::parse(source, &mut node_cx).unwrap();
            let BlockNode::Paragraph(paragraph) = &document.blocks[0] else {
                panic!("expected a paragraph for {source}");
            };
            assert_eq!(paragraph.should_render_inline_flow(), expected, "{source}");
        }
    }

    fn image_paragraph(alt: &str, url: &str) -> Paragraph {
        let image = ImageNode {
            url: url.into(),
            alt: Some(alt.into()),
            ..Default::default()
        };
        Paragraph {
            span: None,
            children: vec![InlineNode::image(image)],
            link_refs: HashMap::new(),
            state: Arc::new(Mutex::new(InlineState::default())),
            render_cache: ParagraphRenderCache::default(),
        }
    }

    /// A paragraph that is only an image takes the flow, like any image
    /// (#4787); when the image fails to load it still shows the broken image
    /// icon and alt text in the paragraph's typography, instead of nothing.
    #[test]
    fn image_only_paragraph_that_fails_to_load_shows_its_alt_text() {
        use super::super::inline::test_fonts::{BODY, WideMonoTextSystem};
        use super::super::inline_flow::broken_image_size;
        use gpui::{
            AbsoluteLength, AvailableSpace, Context, Render, Size, TestApp, TextStyle, canvas, size,
        };
        use std::{cell::Cell, rc::Rc};

        struct Probe {
            measured: Rc<Cell<Option<(Size<Pixels>, Size<Pixels>)>>>,
        }

        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let measured = self.measured.clone();
                canvas(
                    move |_, window, cx| {
                        let style = TextStyle {
                            font_family: BODY.into(),
                            font_size: AbsoluteLength::Pixels(px(10.)),
                            line_height: px(20.).into(),
                            ..Default::default()
                        };
                        let node_cx = NodeContext::default();
                        crate::test_support::override_images(ImageSource::from(
                            |_: &mut Window, _: &mut App| {
                                Some(Err(gpui::ImageCacheError::Asset("not found".into())))
                            },
                        ));
                        let paragraph = image_paragraph("The build graph", "missing.png");
                        assert!(paragraph.should_render_inline_flow());
                        window.with_text_style(
                            Some(style.subtract(&Default::default())),
                            |window| {
                                let mut element = paragraph.render(None, &node_cx, window, cx);
                                let laid_out = element.layout_as_root(
                                    size(
                                        AvailableSpace::Definite(px(300.)),
                                        AvailableSpace::MinContent,
                                    ),
                                    window,
                                    cx,
                                );
                                let expected = broken_image_size(
                                    "The build graph",
                                    &window.text_style(),
                                    window.line_height(),
                                    window.rem_size(),
                                    window,
                                );
                                measured.set(Some((laid_out, expected)));
                            },
                        );
                    },
                    |_, _, _, _| {},
                )
                .size_full()
            }
        }

        let measured = Rc::new(Cell::new(None));
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        let mut window = app.open_window(|_, _| Probe {
            measured: measured.clone(),
        });
        window.draw();

        let (laid_out, expected) = measured.get().expect("measured in prepaint");
        let alt_width = WideMonoTextSystem::width_of("The build graph", BODY, px(10.));
        assert!(
            expected.width > alt_width,
            "{expected:?} has room for the icon and the alt text"
        );
        // The placeholder stands on the line's baseline, as a broken `<img>`
        // does in a browser, so the line's room below it adds to its height.
        assert!(
            laid_out.height > expected.height,
            "{laid_out:?} holds the broken image {expected:?} on a line"
        );
        assert!(
            laid_out.width >= expected.width,
            "{laid_out:?} holds the broken image {expected:?}"
        );
    }

    fn selected_code_block(code: &str, lang: Option<&str>) -> BlockNode {
        let block = CodeBlock::new(
            code.to_string().into(),
            lang.map(|l| l.to_string().into()),
            None::<Span>,
        );
        if let Ok(mut state) = block.state.lock() {
            let len = state.text.len();
            state.selection = Some((0..len).into());
        }
        BlockNode::CodeBlock(block)
    }

    #[test]
    fn code_block_equality_includes_code_content() {
        let first = CodeBlock::new("let value = 1;".into(), Some("rust".into()), None::<Span>);
        let second = CodeBlock::new("let value = 2;".into(), Some("rust".into()), None::<Span>);

        assert_ne!(first, second);
    }
}
