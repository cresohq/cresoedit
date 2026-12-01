//! Soft-wrap reflow helpers for terminal width changes.
//!
//! `vt100` truncates or pads rows when the column count changes. Real terminals
//! instead unwrap soft-wrapped runs and re-wrap them at the new width so text is
//! not permanently lost when the panel is narrowed and widened again.

/// One physical grid row captured before a width change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PhysicalRow {
    pub(crate) text: String,
    /// `true` when this row soft-wraps into the next physical row.
    pub(crate) soft_wrapped: bool,
}

/// Joins soft-wrapped physical rows into logical lines (hard breaks only).
#[must_use]
pub(crate) fn logical_lines(rows: &[PhysicalRow]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for row in rows {
        current.push_str(&row.text);
        if !row.soft_wrapped {
            lines.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Drops unused blank rows at the bottom of a captured viewport.
///
/// Soft-wrapped trailing rows are kept so a wrap run is not broken mid-line.
#[must_use]
pub(crate) fn trim_trailing_blank_rows(mut rows: Vec<PhysicalRow>) -> Vec<PhysicalRow> {
    while let Some(last) = rows.last() {
        if rows.len() <= 1 {
            break;
        }
        if last.soft_wrapped || !last.text.is_empty() {
            break;
        }
        // A blank row that ends a soft-wrap run still belongs to that run.
        let ends_wrap = rows
            .get(rows.len().saturating_sub(2))
            .is_some_and(|prev| prev.soft_wrapped);
        if ends_wrap {
            break;
        }
        rows.pop();
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::{PhysicalRow, logical_lines, trim_trailing_blank_rows};

    #[test]
    fn joins_soft_wrapped_rows_into_one_logical_line() {
        let rows = vec![
            PhysicalRow {
                text: "ABCDEFGHIJ".into(),
                soft_wrapped: true,
            },
            PhysicalRow {
                text: "KLMNOP".into(),
                soft_wrapped: false,
            },
            PhysicalRow {
                text: "next".into(),
                soft_wrapped: false,
            },
        ];
        assert_eq!(
            logical_lines(&rows),
            vec!["ABCDEFGHIJKLMNOP".to_owned(), "next".to_owned()]
        );
    }

    #[test]
    fn keeps_unfinished_soft_wrap_as_logical_line() {
        let rows = vec![PhysicalRow {
            text: "partial".into(),
            soft_wrapped: true,
        }];
        assert_eq!(logical_lines(&rows), vec!["partial".to_owned()]);
    }

    #[test]
    fn trims_blank_viewport_tail_but_keeps_wrap_runs() {
        let rows = trim_trailing_blank_rows(vec![
            PhysicalRow {
                text: "keep".into(),
                soft_wrapped: false,
            },
            PhysicalRow {
                text: String::new(),
                soft_wrapped: false,
            },
            PhysicalRow {
                text: String::new(),
                soft_wrapped: false,
            },
        ]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows.first().map(|row| row.text.as_str()), Some("keep"));

        let wrapped_tail = trim_trailing_blank_rows(vec![
            PhysicalRow {
                text: "ABC".into(),
                soft_wrapped: true,
            },
            PhysicalRow {
                text: String::new(),
                soft_wrapped: false,
            },
        ]);
        assert_eq!(wrapped_tail.len(), 2);
    }
}
