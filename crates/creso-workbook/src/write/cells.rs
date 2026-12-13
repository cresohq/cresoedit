//! Writing a sheet part again: the XML around `<sheetData>` is kept, rows and cells that did
//! not change or move are copied byte for byte, and only edited ones are written fresh.

use std::fmt::Write as _;

use crate::cellref::{CellRange, cell_name};
use crate::model::{Cell, DataSpan, Origin, Row, Sheet, Value};
use crate::xml::{self, Span};

/// The sheet part with its current rows.
pub(super) fn sheet_xml(sheet: &Sheet) -> String {
    let text = &*sheet.xml;
    let mut splice = super::Splice::new(text);
    let rows = rows_xml(sheet);
    match sheet.data {
        Some(DataSpan::Open { tag, end }) => splice.replace(
            Span {
                start: tag.end,
                end,
            },
            rows,
        ),
        Some(DataSpan::Empty { tag }) => {
            let p = &sheet.prefix;
            splice.replace(
                tag,
                format!("{}{rows}</{p}sheetData>", xml::opening(tag.text(text))),
            );
        }
        None => {}
    }
    if let Some(span) = sheet.dimension
        && let Some(tag) = xml::set_attr(span.text(text), "ref", Some(&used_range(sheet)))
    {
        splice.replace(span, tag);
    }
    splice.finish()
}

/// The used range of the sheet (`A1` when it is empty).
fn used_range(sheet: &Sheet) -> String {
    let mut bounds: Option<CellRange> = None;
    for (&row, cells) in &sheet.rows {
        let (Some(&left), Some(&right)) =
            (cells.cells.keys().next(), cells.cells.keys().next_back())
        else {
            continue;
        };
        let range = bounds.get_or_insert(CellRange {
            top: row,
            left,
            bottom: row,
            right,
        });
        range.top = range.top.min(row);
        range.bottom = range.bottom.max(row);
        range.left = range.left.min(left);
        range.right = range.right.max(right);
    }
    bounds.map_or_else(|| "A1".to_owned(), |range| range.name())
}

fn rows_xml(sheet: &Sheet) -> String {
    let text = &*sheet.xml;
    let mut out = String::with_capacity(text.len() / 2 + 1024);
    for (&index, row) in &sheet.rows {
        if row.cells.is_empty() && row.origin.is_none() {
            continue;
        }
        match row.origin {
            Some(origin) if origin.row == index && !row.edited => {
                out.push_str(origin.span.text(text));
            }
            _ => row_xml(sheet, index, row, &mut out),
        }
    }
    out
}

/// One row written again: its original attributes with the new row number.
fn row_xml(sheet: &Sheet, index: u32, row: &Row, out: &mut String) {
    let p = &sheet.prefix;
    let number = (u64::from(index) + 1).to_string();
    let tag = row
        .origin
        .and_then(|origin| {
            let tag = xml::set_attr(origin.tag.text(&sheet.xml), "r", Some(&number))?;
            xml::set_attr(&tag, "spans", None)
        })
        .unwrap_or_else(|| format!("<{p}row r=\"{number}\">"));
    if row.cells.is_empty() {
        let open = xml::opening(&tag);
        out.push_str(open.strip_suffix('>').unwrap_or(&open));
        out.push_str("/>");
        return;
    }
    out.push_str(&xml::opening(&tag));
    for (&column, cell) in &row.cells {
        cell_xml(sheet, index, column, cell, out);
    }
    let _ = write!(out, "</{p}row>");
}

fn cell_xml(sheet: &Sheet, row: u32, column: u32, cell: &Cell, out: &mut String) {
    match cell.origin {
        Origin::Xml {
            span,
            row: was,
            style,
        } => {
            let element = span.text(&sheet.xml);
            let tag_end = element.find('>').map_or(element.len(), |end| end + 1);
            let (tag, rest) = element.split_at(tag_end);
            // A cell without `r` takes the column after the previous one, which moves once a
            // cell before it is removed: rewritten rows always name their cells.
            let named = has_reference(tag);
            if was == row && style == cell.style && named {
                out.push_str(element);
                return;
            }
            let mut tag = tag.to_owned();
            if was != row || !named {
                tag = xml::set_attr(&tag, "r", Some(&cell_name(row, column))).unwrap_or(tag);
            }
            if style != cell.style {
                let style = (cell.style != 0).then(|| cell.style.to_string());
                tag = xml::set_attr(&tag, "s", style.as_deref()).unwrap_or(tag);
            }
            out.push_str(&tag);
            out.push_str(rest);
        }
        Origin::Edited => fresh_cell(&sheet.prefix, row, column, cell, out),
    }
}

/// A cell typed in CresoEdit. Formulas are written without a cached result (Excel computes
/// it on open); text goes inline, so the shared string table stays as it was.
fn fresh_cell(p: &str, row: u32, column: u32, cell: &Cell, out: &mut String) {
    let reference = cell_name(row, column);
    let style = if cell.style == 0 {
        String::new()
    } else {
        format!(" s=\"{}\"", cell.style)
    };
    if let Some(formula) = &cell.formula {
        let _ = write!(
            out,
            "<{p}c r=\"{reference}\"{style}><{p}f>{}</{p}f></{p}c>",
            xml::escape(&formula.text)
        );
        return;
    }
    let _ = match &cell.value {
        Value::Empty => write!(out, "<{p}c r=\"{reference}\"{style}/>"),
        Value::Number(number) => write!(
            out,
            "<{p}c r=\"{reference}\"{style}><{p}v>{number}</{p}v></{p}c>"
        ),
        Value::Text(text) => write!(
            out,
            "<{p}c r=\"{reference}\"{style} t=\"inlineStr\"><{p}is><{p}t xml:space=\"preserve\">{}</{p}t></{p}is></{p}c>",
            escape_text(text)
        ),
        Value::Bool(value) => write!(
            out,
            "<{p}c r=\"{reference}\"{style} t=\"b\"><{p}v>{}</{p}v></{p}c>",
            u8::from(*value)
        ),
        Value::Error(error) => write!(
            out,
            "<{p}c r=\"{reference}\"{style} t=\"e\"><{p}v>{}</{p}v></{p}c>",
            xml::escape(error)
        ),
    };
}

/// Text for a cell: Excel's `_xHHHH_` escapes where needed, then XML-escaped.
fn escape_text(text: &str) -> String {
    xml::escape(&xml::encode_xstring(text)).into_owned()
}

/// Whether a `<c …>` start tag has an `r` attribute.
fn has_reference(tag: &str) -> bool {
    tag.split_ascii_whitespace()
        .skip(1)
        .any(|attribute| attribute.starts_with("r=") || attribute.starts_with("r ="))
}
