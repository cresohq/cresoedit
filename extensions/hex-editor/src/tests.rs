use std::error::Error;
use std::path::{Path, PathBuf};

use crate::hex::HexPane;
use creso_extension_api::editors::{
    Cell, Changed, Effect, Input, InputParams, Modifiers, Selection, Tone,
};

use crate::doc::{HexDoc, cell_of, offset_of, tool};
use crate::save;

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

fn file(dir: &Path, bytes: &[u8]) -> Result<(PathBuf, HexDoc)> {
    let path = dir.join("data.bin");
    std::fs::write(&path, bytes)?;
    let doc = HexDoc::open(&path)?;
    Ok((path, doc))
}

fn send(doc: &mut HexDoc, input: Input) -> Effect {
    doc.input(InputParams {
        input,
        selection: Selection::default(),
        visible_rows: 10,
        view_page: None,
        clipboard_path: None,
    })
}

fn key(name: &str, shift: bool) -> Input {
    Input::Key {
        key: name.into(),
        modifiers: Modifiers {
            shift,
            ..Modifiers::default()
        },
    }
}

fn text(text: &str) -> Input {
    Input::Text { text: text.into() }
}

fn contents(doc: &HexDoc) -> Result<Vec<u8>> {
    let mut bytes = vec![0; usize::try_from(doc.len())?];
    doc.buffer.snapshot().read(0, &mut bytes)?;
    Ok(bytes)
}

#[test]
fn rows_show_hex_and_characters_with_a_short_last_row() -> Result {
    let dir = tempfile::tempdir()?;
    let bytes: Vec<u8> = (0..20).map(|n| b'A' + n).collect();
    let (_, doc) = file(dir.path(), &bytes)?;
    let layout = doc.layout();
    assert_eq!(layout.rows, 2);
    assert_eq!(layout.columns.len(), 32);
    assert!(layout.own_navigation);
    assert!(layout.own_save_conflicts);
    layout.validate()?;
    let rows = doc.rows(0, 64)?;
    assert_eq!(rows.len(), 2);
    let last = rows.get(1).ok_or("second row")?;
    assert_eq!(last.header.as_deref(), Some("00000010"));
    let texts: Vec<&str> = last.cells.iter().map(|cell| cell.text.as_str()).collect();
    assert_eq!(texts.first(), Some(&"51"));
    assert_eq!(texts.get(4), Some(&""));
    assert_eq!(texts.get(16), Some(&"Q"));
    assert_eq!(texts.len(), 20);
    Ok(())
}

#[test]
fn cells_and_offsets_map_both_ways() {
    assert_eq!(cell_of(0x13, HexPane::Hex), Cell { row: 1, column: 3 });
    assert_eq!(cell_of(0x13, HexPane::Text), Cell { row: 1, column: 19 });
    assert_eq!(
        offset_of(Cell { row: 1, column: 19 }, 100),
        (0x13, HexPane::Text)
    );
    // Past the end lands on the append position.
    assert_eq!(
        offset_of(Cell { row: 9, column: 0 }, 20),
        (20, HexPane::Hex)
    );
}

#[test]
fn two_hex_digits_overwrite_a_byte_and_undo_restores_it() -> Result {
    let dir = tempfile::tempdir()?;
    let (_, mut doc) = file(dir.path(), b"\x00\x11\x22")?;
    send(&mut doc, text("a"));
    let effect = send(&mut doc, text("b"));
    assert_eq!(contents(&doc)?, b"\xAB\x11\x22");
    assert_eq!(effect.dirty, Some(true));
    assert_eq!(effect.changed, Changed::Rows { start: 0, count: 1 });
    assert_eq!(doc.cursor.offset, 1);
    send(&mut doc, Input::Undo);
    assert_eq!(contents(&doc)?, b"\x00\x11\x22");
    Ok(())
}

#[test]
fn insert_mode_and_the_text_pane_add_bytes() -> Result {
    let dir = tempfile::tempdir()?;
    let (_, mut doc) = file(dir.path(), b"ab")?;
    let effect = send(&mut doc, key("insert", false));
    assert!(effect.layout.is_some_and(|layout| {
        layout
            .toolbar
            .iter()
            .any(|tool| tool.id == tool::INSERT && tool.toggled)
    }));
    send(&mut doc, key("tab", false));
    let effect = send(&mut doc, text("xy"));
    assert_eq!(contents(&doc)?, b"xyab");
    assert_eq!(effect.changed, Changed::All);
    assert_eq!(effect.selection, Some(doc.selection()));
    assert_eq!(effect.layout.map(|layout| layout.rows), Some(1));
    Ok(())
}

#[test]
fn shift_moves_select_and_delete_removes_the_selection() -> Result {
    let dir = tempfile::tempdir()?;
    let (_, mut doc) = file(dir.path(), b"0123456789")?;
    send(&mut doc, key("right", false));
    send(&mut doc, key("right", true));
    let effect = send(&mut doc, key("right", true));
    assert_eq!(doc.cursor.selection(doc.len()), Some(1..4));
    assert!(
        effect
            .status
            .is_some_and(|status| status.contains("3 bytes selected"))
    );
    // The selection is painted by the extension; the host only draws the cursor.
    assert_eq!(
        effect.selection.and_then(|selection| selection.anchor),
        None
    );
    let row = doc.rows(0, 1)?;
    let cells = &row.first().ok_or("row")?.cells;
    assert_eq!(
        cells.get(2).and_then(|cell| cell.style.background),
        Some(Tone::Accent)
    );
    assert_eq!(
        cells.get(18).and_then(|cell| cell.style.background),
        Some(Tone::Accent)
    );
    assert_eq!(cells.get(5).and_then(|cell| cell.style.background), None);
    send(&mut doc, key("delete", false));
    assert_eq!(contents(&doc)?, b"0456789");
    Ok(())
}

#[test]
fn copy_and_paste_use_hex_in_the_hex_pane() -> Result {
    let dir = tempfile::tempdir()?;
    let (_, mut doc) = file(dir.path(), b"\xDE\xAD\xBE\xEF")?;
    send(&mut doc, Input::SelectAll);
    let copied = send(&mut doc, Input::Copy);
    assert_eq!(copied.clipboard.as_deref(), Some("DE AD BE EF"));
    send(
        &mut doc,
        Input::Click {
            cell: Cell { row: 0, column: 3 },
            count: 1,
            modifiers: Modifiers::default(),
        },
    );
    send(&mut doc, key("insert", false));
    send(
        &mut doc,
        Input::Paste {
            text: "01 02".into(),
        },
    );
    assert_eq!(contents(&doc)?, b"\xDE\xAD\xBE\x01\x02\xEF");
    let refused = send(
        &mut doc,
        Input::Paste {
            text: "hello".into(),
        },
    );
    assert!(refused.message.is_some());
    Ok(())
}

#[test]
fn find_wraps_and_go_to_jumps() -> Result {
    let dir = tempfile::tempdir()?;
    let (_, mut doc) = file(dir.path(), b"xxABxxABxx")?;
    let find = |doc: &mut HexDoc, text: &str, backwards| {
        send(
            doc,
            Input::Submit {
                id: tool::FIND.into(),
                text: text.into(),
                backwards,
            },
        )
        .prompt_message
    };
    assert_eq!(find(&mut doc, "41 42", false).as_deref(), Some("At 0x2"));
    assert_eq!(find(&mut doc, "41 42", false).as_deref(), Some("At 0x6"));
    assert_eq!(find(&mut doc, "41 42", false).as_deref(), Some("At 0x2"));
    assert_eq!(find(&mut doc, "41 42", true).as_deref(), Some("At 0x6"));
    assert!(find(&mut doc, "4", false).is_some_and(|message| message.contains("whole bytes")));
    send(
        &mut doc,
        Input::Command {
            id: tool::TEXT_MODE.into(),
        },
    );
    assert_eq!(find(&mut doc, "ab", false).as_deref(), Some("At 0x2"));
    assert_eq!(find(&mut doc, "zz", false).as_deref(), Some("No results"));
    let goto = send(
        &mut doc,
        Input::Submit {
            id: tool::GOTO.into(),
            text: "0x9".into(),
            backwards: false,
        },
    );
    assert_eq!(goto.prompt_message.as_deref(), Some(""));
    assert_eq!(doc.cursor.offset, 9);
    Ok(())
}

#[test]
fn saving_writes_in_place_and_save_as_moves_the_document() -> Result {
    let dir = tempfile::tempdir()?;
    let (path, mut doc) = file(dir.path(), b"abc")?;
    send(&mut doc, key("tab", false));
    send(&mut doc, text("z"));
    let saved = save(&mut doc, path.to_str()).map_err(|_| "save failed")?;
    assert_eq!(saved.dirty, Some(false));
    assert_eq!(std::fs::read(&path)?, b"zbc");

    let copy = dir.path().join("copy.bin");
    send(&mut doc, text("y"));
    save(&mut doc, copy.to_str()).map_err(|_| "save as failed")?;
    assert_eq!(std::fs::read(&copy)?, b"zyc");
    assert_eq!(std::fs::read(&path)?, b"zbc");
    assert_eq!(doc.buffer.source().path(), copy.as_path());
    Ok(())
}

#[test]
fn append_blocks_even_a_second_save_and_reload_requires_confirmation() -> Result {
    use creso_extension_api::session::Reply;
    use std::io::Write as _;
    let dir = tempfile::tempdir()?;
    let (path, mut doc) = file(dir.path(), b"abc")?;
    let edited = send(&mut doc, text("f"));
    assert!(
        edited
            .layout
            .is_some_and(|layout| layout.toolbar.iter().any(|t| t.id == tool::RELOAD))
    );
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)?
        .write_all(b"d")?;
    for _ in 0..2 {
        assert!(
            matches!(save(&mut doc, path.to_str()), Err(Reply::Error(message))
            if message.contains("original bytes") && message.contains("Reload") && !message.contains("Save again"))
        );
        assert!(doc.overwrite_next.is_none());
        assert_eq!(std::fs::read(&path)?, b"abcd");
    }
    let command = |id: &str| Input::Command { id: id.into() };
    send(&mut doc, command(tool::RELOAD));
    send(&mut doc, command(tool::CANCEL));
    send(&mut doc, command(tool::DISCARD));
    assert!(doc.buffer.is_dirty());
    send(&mut doc, command(tool::RELOAD));
    assert!(doc.buffer.is_dirty());
    let reloaded = send(&mut doc, command(tool::DISCARD));
    assert_eq!(reloaded.dirty, Some(false));
    assert_eq!(reloaded.changed, Changed::All);
    assert_eq!(contents(&doc)?, b"abcd");
    Ok(())
}

#[test]
fn edits_cancel_reload_confirmation_and_failed_reload_preserves_edits() -> Result {
    let dir = tempfile::tempdir()?;
    let (path, mut doc) = file(dir.path(), b"abc")?;
    let command = |id: &str| Input::Command { id: id.into() };
    send(&mut doc, text("f"));
    send(&mut doc, command(tool::RELOAD));
    send(&mut doc, text("e"));
    send(&mut doc, command(tool::DISCARD));
    assert_eq!(contents(&doc)?, b"\xfebc");
    std::fs::remove_file(path)?;
    send(&mut doc, command(tool::RELOAD));
    let failed = send(&mut doc, command(tool::DISCARD));
    assert!(failed.message.is_some());
    assert!(doc.buffer.is_dirty());
    assert_eq!(contents(&doc)?, b"\xfebc");
    Ok(())
}

#[test]
fn a_file_changed_on_disk_is_replaced_only_on_the_second_save() -> Result {
    let dir = tempfile::tempdir()?;
    let (path, mut doc) = file(dir.path(), b"abc")?;
    send(&mut doc, text("f"));
    // Another program replaces the file (its old bytes stay readable through the open file).
    let other = dir.path().join("other.bin");
    std::fs::write(&other, b"other!")?;
    std::fs::rename(&other, &path)?;
    assert!(save(&mut doc, path.to_str()).is_err());
    assert_eq!(std::fs::read(&path)?, b"other!");
    std::fs::write(&path, b"another change")?;
    assert!(save(&mut doc, path.to_str()).is_err());
    assert_eq!(std::fs::read(&path)?, b"another change");
    assert!(save(&mut doc, path.to_str()).is_ok());
    assert_eq!(std::fs::read(&path)?.len(), 3);
    Ok(())
}

#[test]
fn cut_refuses_oversized_or_lossy_clipboard_without_deleting_bytes() -> Result {
    let dir = tempfile::tempdir()?;
    let (_, mut doc) = file(dir.path(), &vec![0; 2 * 1024 * 1024])?;
    send(&mut doc, Input::SelectAll);
    for _ in 0..2 {
        let effect = send(&mut doc, Input::Cut);
        assert!(effect.clipboard.is_none() && effect.message.is_some());
        assert!(!doc.buffer.is_dirty());
        send(&mut doc, key("tab", false));
    }
    let (_, mut doc) = file(dir.path(), &[0xff])?;
    send(&mut doc, key("tab", false));
    assert!(send(&mut doc, Input::Cut).message.is_some());
    assert_eq!(contents(&doc)?, [0xff]);
    Ok(())
}

#[test]
fn drag_selects_across_rows_and_page_down_uses_viewport() -> Result {
    let dir = tempfile::tempdir()?;
    let (_, mut doc) = file(dir.path(), &[0; 512])?;
    send(
        &mut doc,
        Input::Drag {
            cell: Cell { row: 1, column: 2 },
        },
    );
    assert_eq!(doc.cursor.selection(doc.len()), Some(0..19));
    send(&mut doc, key("pagedown", false));
    assert_eq!(doc.cursor.offset, 18 + 9 * 16);
    let effect = send(
        &mut doc,
        Input::Submit {
            id: tool::GOTO.into(),
            text: "not an offset".into(),
            backwards: false,
        },
    );
    assert!(effect.message.is_some());
    Ok(())
}

#[test]
fn pages_are_answered_as_compact_encoded_json() -> Result {
    let dir = tempfile::tempdir()?;
    let (_, doc) = file(dir.path(), &[0; 64])?;
    let rows = creso_extension_api::editors::Rows {
        rows: doc.rows(0, 4)?,
    };
    let creso_extension_api::session::Reply::Encoded(json) = crate::reply(&rows) else {
        return Err("expected an encoded reply".into());
    };
    let read: creso_extension_api::editors::Rows = serde_json::from_str(json.get())?;
    assert_eq!(read, rows);
    // A dimmed zero byte carries only its color, not every style field.
    assert!(
        json.get()
            .contains(r#"{"text":"00","style":{"color":"muted"}}"#)
    );
    Ok(())
}
