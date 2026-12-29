//! Turns the Markdown of a reply into styled terminal lines.

mod stream;
mod table;

use markdown::mdast::Node;
use markdown::{Constructs, ParseOptions};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

pub(super) use self::stream::Streamed;

use super::render::{ACCENT, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY};
use super::wrap::{Styled, with_prefix};

/// Narrower blocks inside lists and quotes are drawn this wide and cut at the edge.
const MIN_WIDTH: usize = 8;

const TEXT: Style = Style::new().fg(TEXT_PRIMARY);
const MUTED: Style = Style::new().fg(TEXT_MUTED);
const CODE: Style = Style::new().fg(ACCENT);

/// The blocks of the Markdown `source`. Without MDX, any text is valid Markdown.
fn parse(source: &str) -> Option<Node> {
    let options = ParseOptions {
        constructs: Constructs {
            // Tags such as `Vec<String>` are text in a terminal.
            html_flow: false,
            html_text: false,
            ..Constructs::gfm()
        },
        ..ParseOptions::gfm()
    };
    markdown::to_mdast(source, &options).ok()
}

/// Where `node` starts in the source.
fn start_of(node: &Node) -> usize {
    node.position().map_or(0, |position| position.start.offset)
}

/// Whether an empty line stands between two nodes in the source.
fn is_apart(first: &Node, next: &Node) -> bool {
    let next = next.position().map(|position| position.start.line);
    next.zip(last_line(first))
        .is_some_and(|(next, last)| next > last + 1)
}

/// The line `node` ends in. A list also counts the empty lines behind it as its own.
fn last_line(node: &Node) -> Option<usize> {
    let position = node.position()?;
    match node {
        Node::List(_) | Node::ListItem(_) => children(node)
            .last()
            .map_or(Some(position.start.line), last_line),
        _ => Some(position.end.line),
    }
}

fn plain(source: &str, width: usize) -> Vec<Line<'static>> {
    source
        .lines()
        .flat_map(|line| Styled::new(line, TEXT).wrap(width))
        .collect()
}

/// One line of a code block.
fn code_line(line: &str, width: usize) -> Vec<Line<'static>> {
    Styled::new(line, CODE).wrap_exact(width)
}

fn children(node: &Node) -> &[Node] {
    node.children().map_or(&[], Vec::as_slice)
}

/// Formats blocks one below the other, with an empty line between all of them when `spread`,
/// else where the source has one.
fn blocks(nodes: &[Node], width: usize, spread: bool) -> Vec<Line<'static>> {
    let width = width.max(MIN_WIDTH);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut previous: Option<&Node> = None;
    for node in nodes {
        let block = block(node, width);
        if block.is_empty() {
            continue;
        }
        if previous.is_some_and(|previous| spread || is_apart(previous, node)) {
            lines.push(Line::default());
        }
        previous = Some(node);
        lines.extend(block);
    }
    lines
}

/// Formats items of a list, the first one with `number` when the list is `ordered`.
fn list_items(items: &[Node], ordered: bool, number: u32, width: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut previous: Option<&Node> = None;
    for (item, number) in items.iter().zip(number..) {
        let marker = if ordered {
            format!("{number}. ")
        } else {
            String::from("• ")
        };
        if previous.is_some_and(|previous| is_apart(previous, item)) {
            lines.push(Line::default());
        }
        previous = Some(item);
        lines.extend(list_item(item, &marker, width));
    }
    lines
}

fn block(node: &Node, width: usize) -> Vec<Line<'static>> {
    match node {
        Node::Heading(heading) => {
            let style = if heading.depth <= 2 { CODE } else { TEXT };
            inline_block(&heading.children, style.add_modifier(Modifier::BOLD), width)
        }
        Node::List(list) => {
            list_items(&list.children, list.ordered, list.start.unwrap_or(1), width)
        }
        Node::Code(code) if code.value.is_empty() => Vec::new(),
        Node::Code(code) => code
            .value
            .split('\n')
            .flat_map(|line| code_line(line, width))
            .collect(),
        Node::Blockquote(quote) => {
            let bar = Span::styled("│ ", MUTED);
            let inner = blocks(&quote.children, width.saturating_sub(2), true);
            with_prefix(inner, &bar, &bar)
        }
        Node::ThematicBreak(_) => vec![Line::from(Span::styled("─".repeat(width.min(40)), MUTED))],
        Node::Table(table) => table::format(table, width),
        Node::Definition(definition) => {
            let text = format!("[{}]: {}", definition.identifier, definition.url);
            Styled::new(&text, MUTED).wrap(width)
        }
        Node::FootnoteDefinition(footnote) => {
            let marker = format!("[{}] ", footnote.identifier);
            indented(&footnote.children, &marker, width, true)
        }
        Node::Paragraph(paragraph) => inline_block(&paragraph.children, TEXT, width),
        other => inline_block(std::slice::from_ref(other), TEXT, width),
    }
}

fn list_item(node: &Node, marker: &str, width: usize) -> Vec<Line<'static>> {
    let Node::ListItem(item) = node else {
        return block(node, width);
    };
    let marker = match item.checked {
        Some(true) => format!("{marker}[x] "),
        Some(false) => format!("{marker}[ ] "),
        None => marker.to_owned(),
    };
    indented(&item.children, &marker, width, false)
}

fn indented(nodes: &[Node], marker: &str, width: usize, spread: bool) -> Vec<Line<'static>> {
    let indent = Styled::new(marker, MUTED).width();
    let mut content = blocks(nodes, width.saturating_sub(indent), spread);
    if content.is_empty() {
        content.push(Line::default());
    }
    let first = Span::styled(marker.to_owned(), MUTED);
    with_prefix(content, &first, &Span::raw(" ".repeat(indent)))
}

fn inline_block(nodes: &[Node], style: Style, width: usize) -> Vec<Line<'static>> {
    let mut lines = vec![Styled::default()];
    for node in nodes {
        inline(node, style, &mut lines);
    }
    lines.iter().flat_map(|line| line.wrap(width)).collect()
}

/// Appends `node` to the last of `lines`. A line break in the source starts a new line.
fn inline(node: &Node, style: Style, lines: &mut Vec<Styled>) {
    match node {
        Node::Text(text) => push_text(&text.value, style, lines),
        Node::Strong(_) => inline_children(node, style.add_modifier(Modifier::BOLD), lines),
        Node::Emphasis(_) => inline_children(node, style.add_modifier(Modifier::ITALIC), lines),
        Node::Delete(_) => inline_children(node, style.add_modifier(Modifier::CROSSED_OUT), lines),
        Node::InlineCode(code) => push_text(&code.value, style.patch(CODE), lines),
        Node::Break(_) => lines.push(Styled::default()),
        Node::Link(link) => {
            let text = node.to_string();
            inline_children(node, style.add_modifier(Modifier::UNDERLINED), lines);
            let url = link.url.strip_prefix("mailto:").unwrap_or(&link.url);
            // An address that is its own text is not repeated.
            if url != text && url.strip_prefix("http://") != Some(text.as_str()) {
                push_text(&format!(" ({url})"), MUTED, lines);
            }
        }
        Node::Image(image) => {
            push_text(&format!("[{}] ({})", image.alt, image.url), MUTED, lines);
        }
        Node::LinkReference(reference) => {
            inline_children(node, style, lines);
            push_text(&format!(" [{}]", reference.identifier), MUTED, lines);
        }
        Node::FootnoteReference(footnote) => {
            push_text(&format!("[{}]", footnote.identifier), MUTED, lines);
        }
        Node::ImageReference(image) => push_text(&format!("[{}]", image.alt), MUTED, lines),
        _ if node.children().is_some() => inline_children(node, style, lines),
        _ => push_text(&node.to_string(), style, lines),
    }
}

fn inline_children(node: &Node, style: Style, lines: &mut Vec<Styled>) {
    for child in children(node) {
        inline(child, style, lines);
    }
}

fn push_text(text: &str, style: Style, lines: &mut Vec<Styled>) {
    for (index, part) in text.split('\n').enumerate() {
        if index > 0 {
            lines.push(Styled::default());
        }
        if let Some(line) = lines.last_mut() {
            line.push(part, style);
        }
    }
}

/// Style of thinking text.
pub(super) const THINKING: Style = MUTED;
/// Style of table borders.
const BORDER: Style = Style::new().fg(TEXT_SECONDARY);

#[cfg(test)]
mod tests;
