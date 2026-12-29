//! Formats a text that grows, without formatting its finished parts again.

use std::ops::Range;

use markdown::mdast::Node;
use ratatui::text::Line;

use super::{
    MIN_WIDTH, THINKING, block, children, code_line, is_apart, list_items, parse, plain, start_of,
};
use crate::tui::wrap::Styled;

/// Most spaces in front of the fence of a code block. With more, it is part of the text.
const MAX_INDENT: usize = 3;

/// The formatted lines of a text that only ever gets longer.
#[derive(Debug)]
pub(in crate::tui) struct Streamed {
    markdown: bool,
    width: usize,
    /// Lines of the finished part, `source[..done]`.
    lines: Vec<Line<'static>>,
    done: usize,
    /// What the finished part ends in the middle of.
    open: Option<Open>,
    /// Lines of the rest, and the length of the source they were made from.
    tail: Vec<Line<'static>>,
    seen: usize,
}

/// A block that is finished only in part.
#[derive(Debug, Clone, Copy)]
enum Open {
    Code(Fence),
    /// A list goes on with the item `number`, below an empty line when `spaced`.
    List {
        number: u32,
        spaced: bool,
    },
}

/// The start of a code block: its marker, how often it stands there, its indentation, and
/// whether a line of the block is shown already.
#[derive(Debug, Clone, Copy)]
struct Fence {
    marker: char,
    length: usize,
    indent: usize,
    started: bool,
}

impl Streamed {
    pub(in crate::tui) const fn markdown(width: usize) -> Self {
        Self::new(width, true)
    }

    /// Text that is shown as it is, such as thinking.
    pub(in crate::tui) const fn plain(width: usize) -> Self {
        Self::new(width, false)
    }

    const fn new(width: usize, markdown: bool) -> Self {
        Self {
            markdown,
            width: if width < MIN_WIDTH { MIN_WIDTH } else { width },
            lines: Vec::new(),
            done: 0,
            open: None,
            tail: Vec::new(),
            seen: 0,
        }
    }

    /// Takes over what was added to `source` since the last call.
    pub(in crate::tui) fn update(&mut self, source: &str) {
        if source.len() == self.seen {
            return;
        }
        self.seen = source.len();
        self.tail = loop {
            self.finish_lines(source);
            let rest = source.get(self.done..).unwrap_or_default();
            break match self.open {
                _ if rest.is_empty() => Vec::new(),
                _ if !self.markdown => Styled::new(rest, THINKING).wrap(self.width),
                Some(Open::Code(fence)) => self.code_tail(fence, rest),
                _ => match self.finish_blocks(rest) {
                    Some(tail) => tail,
                    // A code block opened: its lines are next.
                    None => continue,
                },
            };
        };
    }

    pub(in crate::tui) const fn len(&self) -> usize {
        self.lines.len() + self.tail.len()
    }

    /// The lines in `range`.
    pub(in crate::tui) fn lines(
        &self,
        range: Range<usize>,
    ) -> impl Iterator<Item = &Line<'static>> {
        self.lines
            .iter()
            .chain(&self.tail)
            .skip(range.start)
            .take(range.len())
    }

    #[cfg(test)]
    pub(super) const fn finished(&self) -> usize {
        self.done
    }

    /// Finishes the whole lines of a code block or of plain text.
    fn finish_lines(&mut self, source: &str) {
        while !self.markdown || matches!(self.open, Some(Open::Code(_))) {
            let rest = source.get(self.done..).unwrap_or_default();
            let Some((line, _)) = rest.split_once('\n') else {
                return;
            };
            self.done += line.len() + 1;
            match &mut self.open {
                Some(Open::Code(fence)) if fence.is_closed_by(line) => self.open = None,
                Some(Open::Code(fence)) => {
                    if !std::mem::replace(&mut fence.started, true) && !self.lines.is_empty() {
                        self.lines.push(Line::default());
                    }
                    let content = code_line(fence.content(line), self.width);
                    self.lines.extend(content);
                }
                _ => self
                    .lines
                    .extend(Styled::new(line, THINKING).wrap(self.width)),
            }
        }
    }

    fn code_tail(&self, fence: Fence, rest: &str) -> Vec<Line<'static>> {
        // A closing fence without its line break shows nothing.
        if fence.is_closed_by(rest) {
            return Vec::new();
        }
        let mut lines = code_line(fence.content(rest), self.width);
        if !fence.started && !self.lines.is_empty() {
            lines.insert(0, Line::default());
        }
        lines
    }

    /// Finishes every block, and every item of a list, that has another one behind it. Returns
    /// the lines of the rest, or `None` when the rest is a code block.
    fn finish_blocks(&mut self, rest: &str) -> Option<Vec<Line<'static>>> {
        let Some(root) = parse(rest) else {
            return Some(plain(rest, self.width));
        };
        let nodes = children(&root);
        let (finished, growing) = split_at_growing(nodes, rest);
        for node in finished {
            let lines = self.next_block(node);
            self.lines.extend(lines);
            self.open = None;
        }
        let Some((first, others)) = growing.split_first() else {
            return Some(Vec::new());
        };
        let mut start = line_start(rest, first);
        if matches!(first, Node::Code(_))
            && let Some((line, _)) = rest.get(start..).and_then(|rest| rest.split_once('\n'))
            && let Some(fence) = Fence::opened_by(line)
        {
            self.open = Some(Open::Code(fence));
            self.done += start + line.len() + 1;
            return None;
        }
        let mut tail = if let Node::List(list) = first
            && let (finished, growing) = split_at_growing(&list.children, rest)
            && let (Some(last), Some(next)) = (finished.last(), growing.first())
        {
            let number = self.list_number(list.start);
            let lines = self.next_items(finished, list.ordered, number);
            self.lines.extend(lines);
            let count = u32::try_from(finished.len()).unwrap_or(u32::MAX);
            let number = number.saturating_add(count);
            self.open = Some(Open::List {
                number,
                spaced: is_apart(last, next),
            });
            start = line_start(rest, next);
            self.next_items(growing, list.ordered, number)
        } else {
            self.next_block(first)
        };
        self.done += start;
        for node in others {
            let lines = block(node, self.width);
            let is_first = self.lines.is_empty() && tail.is_empty();
            if !lines.is_empty() && !is_first {
                tail.push(Line::default());
            }
            tail.extend(lines);
        }
        Some(tail)
    }

    /// The lines of the block after the finished ones, with the empty line in front.
    fn next_block(&self, node: &Node) -> Vec<Line<'static>> {
        if let Node::List(list) = node {
            return self.next_items(&list.children, list.ordered, self.list_number(list.start));
        }
        self.with_gap(block(node, self.width), true)
    }

    /// The lines of list items after the finished ones, which can belong to the same list.
    fn next_items(&self, items: &[Node], ordered: bool, number: u32) -> Vec<Line<'static>> {
        let spaced = !matches!(self.open, Some(Open::List { spaced: false, .. }));
        self.with_gap(list_items(items, ordered, number, self.width), spaced)
    }

    /// The number of the next item in a list that starts with `start` in the rest.
    fn list_number(&self, start: Option<u32>) -> u32 {
        match self.open {
            Some(Open::List { number, .. }) => number,
            _ => start.unwrap_or(1),
        }
    }

    fn with_gap(&self, mut lines: Vec<Line<'static>>, spaced: bool) -> Vec<Line<'static>> {
        if spaced && !lines.is_empty() && !self.lines.is_empty() {
            lines.insert(0, Line::default());
        }
        lines
    }
}

/// Splits `nodes` before the last one whose first line is complete. Later text cannot change
/// what stands before it.
fn split_at_growing<'a>(nodes: &'a [Node], source: &str) -> (&'a [Node], &'a [Node]) {
    let is_settled = |node: &Node| {
        let rest = source.get(start_of(node)..);
        rest.is_some_and(|rest| rest.contains('\n'))
    };
    let last = nodes.iter().rposition(is_settled).unwrap_or(0);
    nodes.split_at_checked(last).unwrap_or((&[], nodes))
}

/// Where the first line of `node` starts.
fn line_start(source: &str, node: &Node) -> usize {
    let before = source.get(..start_of(node)).unwrap_or_default();
    before.rfind('\n').map_or(0, |at| at + 1)
}

impl Fence {
    fn opened_by(line: &str) -> Option<Self> {
        let text = line.trim_start_matches(' ');
        let indent = line.len() - text.len();
        let marker = text.chars().next().filter(|ch| matches!(ch, '`' | '~'))?;
        let length = text.len() - text.trim_start_matches(marker).len();
        (length >= 3 && indent <= MAX_INDENT).then_some(Self {
            marker,
            length,
            indent,
            started: false,
        })
    }

    fn is_closed_by(self, line: &str) -> bool {
        let text = line.trim_start_matches(' ');
        let marks = text.trim_end();
        line.len() - text.len() <= MAX_INDENT
            && marks.len() >= self.length
            && marks.chars().all(|ch| ch == self.marker)
    }

    /// A line of the block without the indentation of the block itself.
    fn content(self, line: &str) -> &str {
        let spaces = line.len() - line.trim_start_matches(' ').len();
        line.get(spaces.min(self.indent)..).unwrap_or(line)
    }
}
