//! EditorConfig section globs (`*`, `**`, `?`, `[abc]`, `{a,b}`, `{1..3}`).
//!
//! Follows the EditorConfig specification: a glob without `/` matches the file name at any
//! depth below the `.editorconfig`; a glob with `/` is anchored to the `.editorconfig`
//! directory (a leading `/` is ignored).

/// One parsed glob element.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Literal(char),
    /// `?`: any single character except `/`.
    AnyChar,
    /// `*`: any run of characters except `/`.
    Star,
    /// `**`: any run of characters, including `/`.
    DoubleStar,
    /// `**/` at a directory boundary: zero or more whole directories.
    AnyDirs,
    /// `[abc]`, `[a-z]`, `[!abc]`: one character (never `/`).
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
    /// `{a,b,c}`: any of the alternatives.
    Alternatives(Vec<Vec<Self>>),
    /// `{1..3}`: an integer in the inclusive range.
    Range(i64, i64),
}

/// A compiled EditorConfig section glob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glob {
    tokens: Vec<Token>,
    basename_only: bool,
}

impl Glob {
    /// Compiles an EditorConfig section name. Malformed constructs (an unclosed `[` or `{`)
    /// match literally, as in the reference implementation.
    #[must_use]
    pub fn new(pattern: &str) -> Self {
        let chars: Vec<char> = pattern.chars().collect();
        let basename_only = !has_unescaped_slash(&chars);
        let chars = match chars.split_first() {
            Some(('/', rest)) => rest,
            _ => chars.as_slice(),
        };
        Self {
            tokens: parse(chars, 0),
            basename_only,
        }
    }

    /// Whether `relative` (a `/`-separated path relative to the `.editorconfig` directory)
    /// matches this glob.
    #[must_use]
    pub fn matches(&self, relative: &str) -> bool {
        let subject = if self.basename_only {
            relative.rsplit('/').next().unwrap_or(relative)
        } else {
            relative
        };
        let text: Vec<char> = subject.chars().collect();
        let mut budget = MATCH_STEP_BUDGET;
        let matched = match_tokens(&self.tokens, None, &text, &mut budget);
        if budget == 0 {
            tracing::warn!(
                path = relative,
                "EditorConfig glob too complex; section skipped"
            );
        }
        matched
    }
}

fn has_unescaped_slash(chars: &[char]) -> bool {
    let mut escaped = false;
    for &ch in chars {
        if escaped {
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '/' {
            return true;
        }
    }
    false
}

/// Brace groups nested deeper than this match their `{` literally. The parser recurses once per
/// level, so an untrusted `[{{{{…}}}}]` would otherwise overflow the stack and abort the app.
const MAX_BRACE_DEPTH: usize = 32;

fn parse(chars: &[char], depth: usize) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while let Some(&ch) = chars.get(i) {
        i += 1;
        match ch {
            '\\' => {
                if let Some(&next) = chars.get(i) {
                    tokens.push(Token::Literal(next));
                    i += 1;
                } else {
                    tokens.push(Token::Literal('\\'));
                }
            }
            '?' => tokens.push(Token::AnyChar),
            '*' => i = parse_stars(chars, i, &mut tokens),
            '[' => match parse_class(chars, i) {
                Some((token, next)) => {
                    tokens.push(token);
                    i = next;
                }
                None => tokens.push(Token::Literal('[')),
            },
            '{' if depth < MAX_BRACE_DEPTH => match closing_brace(chars, i) {
                Some(close) => {
                    let inner = chars.get(i..close).unwrap_or_default();
                    parse_braces(inner, depth + 1, &mut tokens);
                    i = close + 1;
                }
                None => tokens.push(Token::Literal('{')),
            },
            other => tokens.push(Token::Literal(other)),
        }
    }
    tokens
}

/// Parses a run of `*` starting after the first one at `i`; returns the next index.
fn parse_stars(chars: &[char], mut i: usize, tokens: &mut Vec<Token>) -> usize {
    let mut count = 1;
    while chars.get(i) == Some(&'*') {
        count += 1;
        i += 1;
    }
    if count == 1 {
        tokens.push(Token::Star);
        return i;
    }
    let at_boundary = matches!(tokens.last(), None | Some(Token::Literal('/')));
    if at_boundary && chars.get(i) == Some(&'/') {
        tokens.push(Token::AnyDirs);
        i + 1
    } else {
        tokens.push(Token::DoubleStar);
        i
    }
}

/// Parses a `[...]` class whose body starts at `start`. Returns the token and the index after
/// the closing `]`, or `None` when the class is unterminated or contains `/`.
fn parse_class(chars: &[char], start: usize) -> Option<(Token, usize)> {
    let mut i = start;
    let negated = matches!(chars.get(i), Some('!' | '^'));
    if negated {
        i += 1;
    }
    let mut ranges = Vec::new();
    let mut first = true;
    loop {
        let mut ch = *chars.get(i)?;
        if ch == ']' && !first {
            return Some((Token::Class { negated, ranges }, i + 1));
        }
        if ch == '/' {
            return None;
        }
        first = false;
        i += 1;
        if ch == '\\' {
            ch = *chars.get(i)?;
            i += 1;
        }
        let is_range = chars.get(i) == Some(&'-') && chars.get(i + 1).is_some_and(|c| *c != ']');
        if is_range {
            let mut end = *chars.get(i + 1)?;
            i += 2;
            if end == '\\' {
                end = *chars.get(i)?;
                i += 1;
            }
            ranges.push((ch.min(end), ch.max(end)));
        } else {
            ranges.push((ch, ch));
        }
    }
}

/// Index of the `}` matching a `{` whose body starts at `start`.
fn closing_brace(chars: &[char], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = start;
    while let Some(&ch) = chars.get(i) {
        match ch {
            '\\' => i += 1,
            '{' => depth += 1,
            '}' if depth == 0 => return Some(i),
            '}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_braces(inner: &[char], depth: usize, tokens: &mut Vec<Token>) {
    if let Some((lo, hi)) = numeric_range(inner) {
        tokens.push(Token::Range(lo.min(hi), lo.max(hi)));
        return;
    }
    let parts = split_alternatives(inner);
    if parts.len() < 2 {
        // `{single}` has no alternatives and matches literally.
        tokens.push(Token::Literal('{'));
        tokens.extend(parse(inner, depth));
        tokens.push(Token::Literal('}'));
        return;
    }
    tokens.push(Token::Alternatives(
        parts.into_iter().map(|part| parse(part, depth)).collect(),
    ));
}

fn numeric_range(inner: &[char]) -> Option<(i64, i64)> {
    let text: String = inner.iter().collect();
    let (lo, hi) = text.split_once("..")?;
    Some((parse_integer(lo)?, parse_integer(hi)?))
}

fn parse_integer(text: &str) -> Option<i64> {
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Splits a brace body at top-level commas.
fn split_alternatives(inner: &[char]) -> Vec<&[char]> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    let mut i = 0;
    while let Some(&ch) = inner.get(i) {
        match ch {
            '\\' => i += 1,
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(inner.get(start..i).unwrap_or_default());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(inner.get(start..).unwrap_or_default());
    parts
}

/// Tokens still to match after the current sequence (used by alternatives).
struct Continuation<'a> {
    tokens: &'a [Token],
    next: Option<&'a Self>,
}

/// Backtracking steps one match may take. Pathological globs from an untrusted
/// `.editorconfig` (`*a*a*a*a…b`) give up instead of running for exponential time.
const MATCH_STEP_BUDGET: u32 = 100_000;

fn match_tokens(
    mut tokens: &[Token],
    cont: Option<&Continuation<'_>>,
    mut text: &[char],
    budget: &mut u32,
) -> bool {
    // Single-character tokens advance in this loop instead of recursing, so a long literal
    // glob matched against a long path cannot overflow the stack.
    loop {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let Some((first, rest)) = tokens.split_first() else {
            return cont.map_or(text.is_empty(), |cont| {
                match_tokens(cont.tokens, cont.next, text, budget)
            });
        };
        let single = |accept: &dyn Fn(char) -> bool| {
            text.split_first()
                .filter(|(ch, _)| accept(**ch))
                .map(|(_, tail)| tail)
        };
        let tail = match first {
            Token::Literal(expected) => single(&|ch| ch == *expected),
            Token::AnyChar => single(&|ch| ch != '/'),
            Token::Class { negated, ranges } => single(&|ch| {
                let in_class = ranges.iter().any(|(lo, hi)| (*lo..=*hi).contains(&ch));
                ch != '/' && in_class != *negated
            }),
            Token::Star => return match_run(rest, cont, text, false, budget),
            Token::DoubleStar => return match_run(rest, cont, text, true, budget),
            Token::AnyDirs => return match_any_dirs(rest, cont, text, budget),
            Token::Alternatives(alternatives) => {
                let after = Continuation {
                    tokens: rest,
                    next: cont,
                };
                return alternatives
                    .iter()
                    .any(|alt| match_tokens(alt, Some(&after), text, budget));
            }
            Token::Range(lo, hi) => return match_range((*lo, *hi), rest, cont, text, budget),
        };
        let Some(tail) = tail else {
            return false;
        };
        tokens = rest;
        text = tail;
    }
}

/// `**/`: zero or more whole directories, then `rest`.
fn match_any_dirs(
    rest: &[Token],
    cont: Option<&Continuation<'_>>,
    text: &[char],
    budget: &mut u32,
) -> bool {
    let mut remaining = text;
    loop {
        if match_tokens(rest, cont, remaining, budget) {
            return true;
        }
        let Some(slash) = remaining.iter().position(|c| *c == '/') else {
            return false;
        };
        remaining = remaining.get(slash + 1..).unwrap_or_default();
    }
}

fn match_run(
    rest: &[Token],
    cont: Option<&Continuation<'_>>,
    text: &[char],
    cross: bool,
    budget: &mut u32,
) -> bool {
    let mut remaining = text;
    loop {
        if match_tokens(rest, cont, remaining, budget) {
            return true;
        }
        if *budget == 0 {
            return false;
        }
        match remaining.split_first() {
            Some((ch, tail)) if cross || *ch != '/' => remaining = tail,
            _ => return false,
        }
    }
}

fn match_range(
    (lo, hi): (i64, i64),
    rest: &[Token],
    cont: Option<&Continuation<'_>>,
    text: &[char],
    budget: &mut u32,
) -> bool {
    let sign = usize::from(text.first() == Some(&'-'));
    let digits = text
        .iter()
        .skip(sign)
        .take_while(|c| c.is_ascii_digit())
        .count();
    (1..=digits).rev().any(|len| {
        let end = sign + len;
        let Some(number) = text.get(..end) else {
            return false;
        };
        let number: String = number.iter().collect();
        let leading_zero = len > 1 && text.get(sign) == Some(&'0');
        !leading_zero
            && number.parse::<i64>().is_ok_and(|n| (lo..=hi).contains(&n))
            && match_tokens(rest, cont, text.get(end..).unwrap_or_default(), budget)
    })
}

#[cfg(test)]
mod tests;
