//! How typed text becomes a cell: `=…` is a formula, `'…` is literal text, and plain numbers,
//! `TRUE`/`FALSE`, and ISO dates become values. Everything else stays text exactly as typed.

use crate::numfmt::{NumberKind, parse_iso_date, parts_to_serial, plain_number};

/// What typed text means.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Typed {
    Empty,
    /// A formula without its `=`.
    Formula(String),
    Text(String),
    Number(f64),
    Bool(bool),
    /// A date serial; the flag says whether a time was typed.
    Date(f64, bool),
}

/// Reads typed `text` for a cell whose number format is `kind`. A cell formatted as text
/// keeps everything but formulas as text, as Excel does.
pub(crate) fn parse(text: &str, kind: NumberKind, date1904: bool) -> Typed {
    if text.is_empty() {
        return Typed::Empty;
    }
    if let Some(literal) = text.strip_prefix('\'') {
        return Typed::Text(literal.to_owned());
    }
    if let Some(formula) = text
        .strip_prefix('=')
        .filter(|formula| !formula.trim().is_empty())
    {
        return Typed::Formula(formula.to_owned());
    }
    if kind == NumberKind::Text {
        return Typed::Text(text.to_owned());
    }
    if text.eq_ignore_ascii_case("true") {
        return Typed::Bool(true);
    }
    if text.eq_ignore_ascii_case("false") {
        return Typed::Bool(false);
    }
    if let Some(number) = plain_number(text) {
        return Typed::Number(number);
    }
    if let Some((parts, time)) = parse_iso_date(text)
        && let Some(serial) = parts_to_serial(parts, date1904)
    {
        return Typed::Date(serial, time);
    }
    Typed::Text(text.to_owned())
}

/// Text as the cell editor shows it: with a leading `'` when typing it plainly would make it
/// something other than this text.
pub(crate) fn quote_text(text: &str, kind: NumberKind) -> String {
    match parse(text, kind, false) {
        Typed::Text(parsed) if parsed == text => text.to_owned(),
        Typed::Empty => String::new(),
        _ => format!("'{text}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_typed_text() {
        let general = NumberKind::General;
        assert_eq!(parse("", general, false), Typed::Empty);
        assert_eq!(
            parse("=SUM(A1:A3)", general, false),
            Typed::Formula("SUM(A1:A3)".into())
        );
        assert_eq!(
            parse("'=SUM(A1)", general, false),
            Typed::Text("=SUM(A1)".into())
        );
        assert_eq!(parse("=", general, false), Typed::Text("=".into()));
        assert_eq!(parse("42", general, false), Typed::Number(42.0));
        assert_eq!(parse("007", general, false), Typed::Text("007".into()));
        assert_eq!(parse("true", general, false), Typed::Bool(true));
        assert_eq!(
            parse("2024-01-31", general, false),
            Typed::Date(45_322.0, false)
        );
        assert_eq!(
            parse("42", NumberKind::Text, false),
            Typed::Text("42".into())
        );
        assert_eq!(
            parse("=A1", NumberKind::Text, false),
            Typed::Formula("A1".into())
        );
    }

    #[test]
    fn quotes_text_that_would_read_differently() {
        let general = NumberKind::General;
        assert_eq!(quote_text("hello", general), "hello");
        assert_eq!(quote_text("=A1", general), "'=A1");
        assert_eq!(quote_text("42", general), "'42");
        assert_eq!(quote_text("'quoted", general), "''quoted");
        assert_eq!(quote_text("007", general), "007");
        assert_eq!(quote_text("42", NumberKind::Text), "42");
    }
}
