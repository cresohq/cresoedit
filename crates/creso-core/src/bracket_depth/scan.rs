//! Scans one line for brackets outside strings and comments, carrying state across lines.

use std::ops::Range;

use super::rules::{QuoteRule, Rules, SingleQuote};

/// Where the scanner is at a line boundary: inside code, a block comment, or a string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Lex {
    #[default]
    Code,
    Block {
        nest: u16,
    },
    Str {
        quote: u8,
        triple: bool,
        escapes: bool,
        multiline: bool,
    },
    Raw {
        hashes: u16,
    },
}

/// The scanner state at the start of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct LineState {
    /// Number of brackets open before the line.
    pub(crate) depth: u32,
    pub(crate) lex: Lex,
}

/// A bracket found in a line: its byte column, its nesting level, and whether it closes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineBracket {
    pub(crate) column: usize,
    pub(crate) level: u32,
    pub(crate) unmatched: bool,
}

/// Something [`scan_line`] found in a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LineEvent {
    /// A bracket in code.
    Bracket(LineBracket),
    /// The byte range of a comment in the line, with its delimiters.
    Comment(Range<usize>),
}

fn starts_with(line: &[u8], at: usize, marker: &[u8]) -> bool {
    !marker.is_empty() && line.get(at..).is_some_and(|rest| rest.starts_with(marker))
}

fn byte_is(line: &[u8], at: usize, byte: u8) -> bool {
    line.get(at) == Some(&byte)
}

/// Scans `line` (with or without its line break) from `state`, calls `emit` for every bracket
/// in code and every comment, and leaves `state` at the start of the next line.
pub(crate) fn scan_line(
    rules: &Rules,
    line: &[u8],
    state: &mut LineState,
    mut emit: impl FnMut(LineEvent),
) {
    let mut i = 0;
    let mut block_start = matches!(state.lex, Lex::Block { .. }).then_some(0);
    while let Some(&byte) = line.get(i) {
        let next = match state.lex {
            Lex::Code => {
                if let Some(next) = code_step(rules, line, i, byte, state, &mut emit) {
                    next
                } else {
                    emit(LineEvent::Comment(i..line.len()));
                    break;
                }
            }
            Lex::Block { nest } => block_step(rules, line, i, nest, state),
            Lex::Str {
                quote,
                triple,
                escapes,
                ..
            } => {
                if escapes && byte == b'\\' {
                    i + 2
                } else if byte != quote {
                    i + 1
                } else if !triple {
                    state.lex = Lex::Code;
                    i + 1
                } else if byte_is(line, i + 1, quote) && byte_is(line, i + 2, quote) {
                    state.lex = Lex::Code;
                    i + 3
                } else {
                    i + 1
                }
            }
            Lex::Raw { hashes } => {
                let hashes = usize::from(hashes);
                if byte == b'"' && (1..=hashes).all(|k| byte_is(line, i + k, b'#')) {
                    state.lex = Lex::Code;
                    i + 1 + hashes
                } else {
                    i + 1
                }
            }
        };
        match (block_start, matches!(state.lex, Lex::Block { .. })) {
            (None, true) => block_start = Some(i),
            (Some(start), false) => {
                emit(LineEvent::Comment(start..next.min(line.len())));
                block_start = None;
            }
            _ => {}
        }
        i = next;
    }
    if let Some(start) = block_start
        && matches!(state.lex, Lex::Block { .. })
    {
        emit(LineEvent::Comment(start..line.len()));
    }
    if let Lex::Str {
        multiline: false, ..
    } = state.lex
    {
        state.lex = Lex::Code;
    }
}

fn block_step(rules: &Rules, line: &[u8], i: usize, nest: u16, state: &mut LineState) -> usize {
    let Some((open, close)) = rules.block else {
        state.lex = Lex::Code;
        return i;
    };
    if starts_with(line, i, close) {
        state.lex = if nest <= 1 {
            Lex::Code
        } else {
            Lex::Block { nest: nest - 1 }
        };
        i + close.len()
    } else if rules.nested_block && starts_with(line, i, open) {
        state.lex = Lex::Block {
            nest: nest.saturating_add(1),
        };
        i + open.len()
    } else {
        i + 1
    }
}

/// One step in code. Returns the next index, or `None` when the rest of the line is a comment.
fn code_step(
    rules: &Rules,
    line: &[u8],
    i: usize,
    byte: u8,
    state: &mut LineState,
    emit: &mut impl FnMut(LineEvent),
) -> Option<usize> {
    if let Some((open, _)) = rules.block
        && starts_with(line, i, open)
    {
        state.lex = Lex::Block { nest: 1 };
        return Some(i + open.len());
    }
    let comment_may_start = !rules.comment_needs_space
        || i.checked_sub(1)
            .and_then(|prev| line.get(prev))
            .is_none_or(u8::is_ascii_whitespace);
    let is_attribute = rules.hash_attribute && byte == b'#' && byte_is(line, i + 1, b'[');
    if comment_may_start
        && !is_attribute
        && rules
            .line_comments
            .iter()
            .any(|marker| starts_with(line, i, marker))
    {
        return None;
    }
    if rules.verbatim_at && byte == b'@' && byte_is(line, i + 1, b'"') {
        state.lex = Lex::Str {
            quote: b'"',
            triple: false,
            escapes: false,
            multiline: true,
        };
        return Some(i + 2);
    }
    match byte {
        b'(' | b'[' | b'{' => {
            emit(LineEvent::Bracket(LineBracket {
                column: i,
                level: state.depth,
                unmatched: false,
            }));
            state.depth = state.depth.saturating_add(1);
        }
        b')' | b']' | b'}' => {
            if state.depth == 0 {
                emit(LineEvent::Bracket(LineBracket {
                    column: i,
                    level: 0,
                    unmatched: true,
                }));
            } else {
                state.depth -= 1;
                emit(LineEvent::Bracket(LineBracket {
                    column: i,
                    level: state.depth,
                    unmatched: false,
                }));
            }
        }
        b'"' => {
            if let Some(rule) = rules.double {
                return Some(open_quote(rules, line, i, byte, rule, state));
            }
        }
        b'\'' => match rules.single {
            SingleQuote::None => {}
            SingleQuote::Str(rule) => return Some(open_quote(rules, line, i, byte, rule, state)),
            SingleQuote::RustChar => return Some(skip_rust_char(line, i)),
        },
        b'`' => {
            if let Some(rule) = rules.backtick {
                return Some(open_quote(rules, line, i, byte, rule, state));
            }
        }
        b'r' if rules.rust_raw => {
            if let Some((hashes, len)) = rust_raw_start(line, i) {
                state.lex = Lex::Raw { hashes };
                return Some(i + len);
            }
        }
        _ => {}
    }
    Some(i + 1)
}

fn open_quote(
    rules: &Rules,
    line: &[u8],
    i: usize,
    quote: u8,
    rule: QuoteRule,
    state: &mut LineState,
) -> usize {
    let triple =
        rules.triple && quote != b'`' && byte_is(line, i + 1, quote) && byte_is(line, i + 2, quote);
    state.lex = Lex::Str {
        quote,
        triple,
        escapes: rule.escapes,
        multiline: triple || rule.multiline,
    };
    if triple { i + 3 } else { i + 1 }
}

/// Skips a Rust character literal at `i` (`'a'`, `'\n'`, `'\u{1F600}'`), or just the quote of a
/// lifetime or label (`'a`, `'outer:`).
fn skip_rust_char(line: &[u8], i: usize) -> usize {
    let Some(&next) = line.get(i + 1) else {
        return i + 1;
    };
    if next == b'\\' {
        // Escapes are at most `\u{10FFFF}`; anything longer is not a character literal.
        return (i + 3..(i + 12).min(line.len()))
            .find(|&j| byte_is(line, j, b'\''))
            .map_or(i + 1, |close| close + 1);
    }
    let char_len = match next {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    };
    if byte_is(line, i + 1 + char_len, b'\'') {
        i + 2 + char_len
    } else {
        i + 1
    }
}

/// Detects `r"`, `r#"`, `br##"` … at `i` (the `r`). Returns the hash count and prefix length.
fn rust_raw_start(line: &[u8], i: usize) -> Option<(u16, usize)> {
    let is_ident = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
    let prev = i.checked_sub(1).and_then(|p| line.get(p));
    let starts_token = match prev {
        None => true,
        Some(b'b') => i
            .checked_sub(2)
            .and_then(|p| line.get(p))
            .is_none_or(|byte| !is_ident(byte)),
        Some(byte) => !is_ident(byte),
    };
    if !starts_token {
        return None;
    }
    let hashes = line
        .get(i + 1..)?
        .iter()
        .take_while(|&&byte| byte == b'#')
        .count();
    byte_is(line, i + 1 + hashes, b'"')
        .then(|| u16::try_from(hashes).ok().map(|count| (count, hashes + 2)))
        .flatten()
}
