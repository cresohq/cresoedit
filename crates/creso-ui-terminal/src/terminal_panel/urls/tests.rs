use std::error::Error;
use std::path::{Path, PathBuf};

use super::{
    TerminalLinkTarget, link_at_cell, resolve_existing_terminal_file, resolve_terminal_file_path,
    urls_in_row,
};
use creso_terminal::{
    CellLayout, TerminalCellPos, TerminalColor, TerminalRow, TerminalSnapshot, TerminalSpan,
    TerminalTextStyle,
};

fn span(text: &str) -> TerminalSpan {
    TerminalSpan {
        text: text.to_owned(),
        fg: TerminalColor::Default,
        bg: TerminalColor::Default,
        text_style: TerminalTextStyle::default(),
        inverse: false,
    }
}

fn snapshot(rows: &[&str], cols: u16) -> TerminalSnapshot {
    TerminalSnapshot {
        rows: rows
            .iter()
            .map(|text| TerminalRow {
                spans: vec![span(text)],
                cells: CellLayout::default(),
            })
            .collect(),
        num_rows: u16::try_from(rows.len()).unwrap_or(0),
        num_cols: cols,
        cursor_row: 0,
        cursor_col: 0,
        cursor_visible: false,
        title: String::new(),
        scrollback_offset: 0,
        scrollback_len: 0,
        input_modes: creso_terminal::TerminalInputModes::default(),
        is_alive: true,
        revision: 1,
    }
}

#[test]
fn maps_bare_http_and_www_urls_to_columns() -> Result<(), Box<dyn Error>> {
    let text = "see https://example.com/x and www.a.test!";
    let hits = urls_in_row(text, &CellLayout::default());
    assert_eq!(hits.len(), 2);
    let http = hits.first().ok_or("missing http hit")?;
    assert_eq!(
        http.target,
        TerminalLinkTarget::Url(String::from("https://example.com/x"))
    );
    let www = hits.get(1).ok_or("missing www hit")?;
    assert_eq!(
        www.target,
        TerminalLinkTarget::Url(String::from("https://www.a.test"))
    );
    assert!(www.contains_col(www.start_col));
    assert!(www.contains_col(www.end_col));
    assert!(!www.contains_col(www.end_col.saturating_add(1)));
    Ok(())
}

#[test]
fn resolves_url_and_file_links_under_terminal_cell() {
    let snap = snapshot(
        &[
            "open https://cresohq.com/app now",
            "  --> src/Services/OrderService.php:42:9",
            "#0 /var/www/app/Order.php(18): run()",
            "Fatal error in /var/www/index.php on line 99",
        ],
        80,
    );
    assert_eq!(
        link_at_cell(&snap, TerminalCellPos::new(0, 10)),
        Some(TerminalLinkTarget::Url(String::from(
            "https://cresohq.com/app"
        )))
    );
    assert_eq!(
        link_at_cell(&snap, TerminalCellPos::new(1, 12)),
        Some(TerminalLinkTarget::File {
            raw_path: String::from("src/Services/OrderService.php"),
            line: 42,
            column: 9,
        })
    );
    assert_eq!(
        link_at_cell(&snap, TerminalCellPos::new(2, 10)),
        Some(TerminalLinkTarget::File {
            raw_path: String::from("/var/www/app/Order.php"),
            line: 18,
            column: 1,
        })
    );
    assert_eq!(
        link_at_cell(&snap, TerminalCellPos::new(3, 20)),
        Some(TerminalLinkTarget::File {
            raw_path: String::from("/var/www/index.php"),
            line: 99,
            column: 1,
        })
    );
    assert_eq!(
        resolve_terminal_file_path("src/Order.php", Some(Path::new("/repo"))),
        PathBuf::from("/repo/src/Order.php")
    );
}

#[test]
fn terminal_file_links_require_an_existing_file() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("example.rs");
    std::fs::write(&path, "")?;
    assert_eq!(
        resolve_existing_terminal_file("./example.rs", Some(root.path())),
        Some(path)
    );
    assert_eq!(
        resolve_existing_terminal_file("missing.rs", Some(root.path())),
        None
    );
    assert_eq!(resolve_existing_terminal_file(".", Some(root.path())), None);
    // An unreachable host is reported when the file opens.
    assert_eq!(
        resolve_existing_terminal_file("./example.rs", Some(Path::new("ssh://devbox/srv/app"))),
        Some(PathBuf::from("ssh://devbox/srv/app/example.rs"))
    );
    Ok(())
}

#[test]
fn handles_multibyte_prefixes_before_url() -> Result<(), Box<dyn Error>> {
    let text = "café https://ex.test";
    let hits = urls_in_row(text, &CellLayout::default());
    assert_eq!(hits.len(), 1);
    let hit = hits.first().ok_or("missing url hit")?;
    assert_eq!(hit.start_col, 5);
    assert_eq!(
        hit.target,
        TerminalLinkTarget::Url(String::from("https://ex.test"))
    );
    Ok(())
}

#[test]
fn wide_characters_shift_link_columns_to_the_grid() -> Result<(), Box<dyn Error>> {
    // `日本` covers columns 0-3, the space 4, and the URL starts at column 5.
    let text = "日本 https://ex.test";
    let mut cells = CellLayout::default();
    cells.push_cell(0, 1, 2);
    cells.push_cell(1, 1, 2);
    let hits = urls_in_row(text, &cells);
    let hit = hits.first().ok_or("missing url hit")?;
    assert_eq!((hit.start_col, hit.end_col), (5, 19));
    Ok(())
}
