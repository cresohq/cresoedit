//! Snippet body syntax: tab stops, placeholders, mirrors, escapes, and indentation.
//!
//! Supported syntax (VS Code compatible subset):
//! - `$1`, `${1}` — tab stops; `${1:default}` — placeholders (nesting allowed).
//! - A number used more than once is mirrored; empty mirrors copy the first default.
//! - `$0` — final cursor position, implicitly appended at the end when missing.
//! - `\$`, `\}`, `\\` — escapes for literal characters.
//! - `${1|a,b|}` — choices become tab stop 1 with the first option as default.
//!
//! Variables (`$TM_FILENAME`, `${NAME:default}`) and malformed constructs are kept
//! as literal text. Parsing never fails and runs in linear time; expansion is
//! bounded by nesting, mirror-count, and output-size caps.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// Deepest placeholder nesting (and mirror chain) that is honored; deeper
/// constructs stay literal text so hostile bodies cannot exhaust the stack.
const MAX_NESTING: usize = 64;
/// Mirrors stop copying defaults once the output reaches this size.
const MAX_MIRROR_OUTPUT_BYTES: usize = 1 << 20;
/// Total number of mirror expansions per body; bounds fan-out such as
/// `${1:$2$2}${2:$3$3}…`, which would otherwise grow exponentially.
const MAX_MIRROR_EXPANSIONS: usize = 4096;

/// Unit used for one level of indentation when expanding leading tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentUnit {
    /// Keep a hard tab character.
    Tab,
    /// Replace each leading tab by this many spaces.
    Spaces(usize),
}

/// Options for [`SnippetBody::expand`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpandOptions<'a> {
    /// Indentation of the line the snippet is inserted into; prepended to every
    /// line of the body after the first.
    pub base_indent: &'a str,
    /// Replacement for leading tabs in the body.
    pub indent: IndentUnit,
}

/// One tab stop of an expanded snippet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabStop {
    /// Tab stop number (`0` is the final position).
    pub index: u32,
    /// Byte ranges into [`ExpandedSnippet::text`], in document order. More than
    /// one range means the tab stop is mirrored.
    pub ranges: Vec<Range<usize>>,
}

/// Result of expanding a snippet body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandedSnippet {
    /// Text to insert.
    pub text: String,
    /// Tab stops in visiting order: ascending numbers, `$0` always last.
    pub tab_stops: Vec<TabStop>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Text(String),
    TabStop { index: u32, children: Vec<Self> },
}

/// Parsed snippet body, ready to be expanded for a concrete insertion point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetBody {
    nodes: Vec<Node>,
}

impl SnippetBody {
    /// Parses a snippet body. Never fails: malformed syntax stays literal text.
    #[must_use]
    pub fn parse(body: &str) -> Self {
        let mut parser = Parser {
            src: body,
            pos: 0,
            depth: 0,
            unclosed_choice: false,
        };
        let (nodes, _) = parser.parse_nodes(false);
        Self { nodes }
    }

    /// Expands the body into insertable text and tab-stop ranges.
    #[must_use]
    pub fn expand(&self, options: ExpandOptions<'_>) -> ExpandedSnippet {
        let mut defaults = HashMap::new();
        collect_defaults(&self.nodes, &mut defaults);
        let indent_unit = match options.indent {
            IndentUnit::Tab => "\t".to_owned(),
            IndentUnit::Spaces(width) => " ".repeat(width),
        };
        let mut renderer = Renderer {
            out: String::new(),
            base_indent: options.base_indent,
            indent_unit,
            at_line_start: true,
            ranges: BTreeMap::new(),
            defaults,
            mirror_stack: Vec::new(),
            mirror_expansions: 0,
        };
        renderer.render(&self.nodes, true);
        let Renderer {
            out, mut ranges, ..
        } = renderer;
        let final_ranges = ranges
            .remove(&0)
            .unwrap_or_else(|| std::iter::once(out.len()..out.len()).collect());
        let mut tab_stops: Vec<TabStop> = ranges
            .into_iter()
            .map(|(index, ranges)| TabStop { index, ranges })
            .collect();
        tab_stops.push(TabStop {
            index: 0,
            ranges: final_ranges,
        });
        ExpandedSnippet {
            text: out,
            tab_stops,
        }
    }
}

/// Parses and expands `body` in one step.
#[must_use]
pub fn expand_body(body: &str, options: ExpandOptions<'_>) -> ExpandedSnippet {
    SnippetBody::parse(body).expand(options)
}

fn collect_defaults<'a>(nodes: &'a [Node], defaults: &mut HashMap<u32, &'a [Node]>) {
    for node in nodes {
        if let Node::TabStop { index, children } = node {
            if !children.is_empty() {
                defaults.entry(*index).or_insert(children.as_slice());
            }
            collect_defaults(children, defaults);
        }
    }
}

struct Parser<'a> {
    src: &'a str,
    pos: usize,
    depth: usize,
    /// Set once a choice scan reached the end without `|}`; later choices
    /// would fail the same way, so they are kept literal without rescanning.
    unclosed_choice: bool,
}

impl Parser<'_> {
    fn rest(&self) -> &str {
        self.src.get(self.pos..).unwrap_or_default()
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    /// Parses nodes until the end of input or, when `in_placeholder`, until an
    /// unescaped `}`. Returns the nodes and whether a closing `}` was consumed.
    fn parse_nodes(&mut self, in_placeholder: bool) -> (Vec<Node>, bool) {
        let mut nodes = Vec::new();
        while let Some(ch) = self.peek() {
            match ch {
                '\\' => {
                    self.bump();
                    match self.peek() {
                        Some(escaped @ ('$' | '}' | '\\')) => {
                            self.bump();
                            push_char(&mut nodes, escaped);
                        }
                        _ => push_char(&mut nodes, '\\'),
                    }
                }
                '}' if in_placeholder => {
                    self.bump();
                    return (nodes, true);
                }
                '$' => {
                    self.bump();
                    for node in self.parse_dollar() {
                        push_node(&mut nodes, node);
                    }
                }
                _ => {
                    self.bump();
                    push_char(&mut nodes, ch);
                }
            }
        }
        (nodes, false)
    }

    /// Parses what follows a `$` (already consumed).
    fn parse_dollar(&mut self) -> Vec<Node> {
        match self.peek() {
            Some(ch) if ch.is_ascii_digit() => {
                let start = self.pos - 1;
                let parsed = self.take_digits().parse::<u32>();
                parsed.map_or_else(
                    |_| vec![self.literal_from(start)],
                    |index| vec![tab_stop(index, Vec::new())],
                )
            }
            Some('{') => {
                self.bump();
                self.parse_braced(self.pos - 2)
            }
            _ => vec![Node::Text("$".to_owned())],
        }
    }

    /// Parses `${…` after the `{`; `start` is the byte offset of the `$`.
    fn parse_braced(&mut self, start: usize) -> Vec<Node> {
        match self.peek() {
            Some(ch) if ch.is_ascii_digit() => {
                let Ok(index) = self.take_digits().parse::<u32>() else {
                    return vec![self.literal_from(start)];
                };
                match self.peek() {
                    Some('}') => {
                        self.bump();
                        vec![tab_stop(index, Vec::new())]
                    }
                    Some(':') if self.depth < MAX_NESTING => {
                        self.bump();
                        let head = self.literal_from(start);
                        self.depth += 1;
                        let (children, closed) = self.parse_nodes(true);
                        self.depth -= 1;
                        if closed {
                            vec![tab_stop(index, children)]
                        } else {
                            std::iter::once(head).chain(children).collect()
                        }
                    }
                    Some('|') if !self.unclosed_choice => {
                        self.bump();
                        self.parse_choice(start, index)
                    }
                    _ => vec![self.literal_from(start)],
                }
            }
            Some(ch) if ch == '_' || ch.is_ascii_alphabetic() => self.parse_variable(start),
            _ => vec![self.literal_from(start)],
        }
    }

    /// Parses `a,b|}` of a choice; falls back to literal `${n|` when unterminated.
    fn parse_choice(&mut self, start: usize, index: u32) -> Vec<Node> {
        let after_bar = self.pos;
        let mut first = String::new();
        let mut in_first = true;
        while let Some(ch) = self.bump() {
            match ch {
                '\\' => {
                    if let Some(escaped) = self.bump()
                        && in_first
                    {
                        if !matches!(escaped, ',' | '|' | '\\' | '$' | '}') {
                            first.push('\\');
                        }
                        first.push(escaped);
                    }
                }
                '|' if self.peek() == Some('}') => {
                    self.bump();
                    let children = if first.is_empty() {
                        Vec::new()
                    } else {
                        vec![Node::Text(first)]
                    };
                    return vec![tab_stop(index, children)];
                }
                ',' => in_first = false,
                _ if in_first => first.push(ch),
                _ => {}
            }
        }
        self.unclosed_choice = true;
        self.pos = after_bar;
        vec![self.literal_from(start)]
    }

    /// Copies a `${NAME…}` variable verbatim as text (variables are unsupported).
    /// Without a matching `}` the rest of the body is literal text.
    fn parse_variable(&mut self, start: usize) -> Vec<Node> {
        let mut depth = 1_usize;
        while let Some(ch) = self.bump() {
            match ch {
                '\\' => {
                    self.bump();
                }
                '$' if self.peek() == Some('{') => {
                    self.bump();
                    depth += 1;
                }
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        vec![self.literal_from(start)]
    }

    fn take_digits(&mut self) -> &str {
        let start = self.pos;
        while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
            self.pos += 1;
        }
        self.src.get(start..self.pos).unwrap_or_default()
    }

    fn literal_from(&self, start: usize) -> Node {
        Node::Text(self.src.get(start..self.pos).unwrap_or_default().to_owned())
    }
}

const fn tab_stop(index: u32, children: Vec<Node>) -> Node {
    Node::TabStop { index, children }
}

fn push_char(nodes: &mut Vec<Node>, ch: char) {
    if let Some(Node::Text(text)) = nodes.last_mut() {
        text.push(ch);
    } else {
        nodes.push(Node::Text(ch.to_string()));
    }
}

fn push_node(nodes: &mut Vec<Node>, node: Node) {
    match (nodes.last_mut(), node) {
        (Some(Node::Text(text)), Node::Text(more)) => text.push_str(&more),
        (_, node) => nodes.push(node),
    }
}

struct Renderer<'a, 'n> {
    out: String,
    base_indent: &'a str,
    indent_unit: String,
    at_line_start: bool,
    ranges: BTreeMap<u32, Vec<Range<usize>>>,
    defaults: HashMap<u32, &'n [Node]>,
    mirror_stack: Vec<u32>,
    mirror_expansions: usize,
}

impl<'n> Renderer<'_, 'n> {
    /// Renders `nodes`; tab-stop ranges are recorded only when `record` is set
    /// (copies of a default inside a mirror are plain text).
    fn render(&mut self, nodes: &'n [Node], record: bool) {
        for node in nodes {
            match node {
                Node::Text(text) => self.push_text(text),
                Node::TabStop { index, children } => {
                    let start = self.out.len();
                    if children.is_empty() {
                        self.render_mirror(*index);
                    } else {
                        self.render(children, record);
                    }
                    if record {
                        self.ranges
                            .entry(*index)
                            .or_default()
                            .push(start..self.out.len());
                    }
                }
            }
        }
    }

    fn render_mirror(&mut self, index: u32) {
        if self.mirror_stack.contains(&index)
            || self.mirror_stack.len() >= MAX_NESTING
            || self.out.len() >= MAX_MIRROR_OUTPUT_BYTES
            || self.mirror_expansions >= MAX_MIRROR_EXPANSIONS
        {
            return;
        }
        self.mirror_expansions += 1;
        let Some(default) = self.defaults.get(&index).copied() else {
            return;
        };
        self.mirror_stack.push(index);
        self.render(default, false);
        self.mirror_stack.pop();
    }

    fn push_text(&mut self, text: &str) {
        for ch in text.chars() {
            match ch {
                '\n' => {
                    self.out.push('\n');
                    self.out.push_str(self.base_indent);
                    self.at_line_start = true;
                }
                '\t' if self.at_line_start => self.out.push_str(&self.indent_unit),
                ' ' => self.out.push(' '),
                _ => {
                    self.out.push(ch);
                    self.at_line_start = false;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
