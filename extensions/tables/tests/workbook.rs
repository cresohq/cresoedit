//! Real, separate extension process and ZIP round trips through the public host.
use creso_extensions::{
    editors::{Cell, EditorContribution, ExtensionEditors, Input, Selection},
    session::{SessionProgram, SessionRegistry},
};
use std::{
    fmt::Write as _,
    io::{Read as _, Write as _},
    path::Path,
    sync::Arc,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn fixture(path: &Path) -> TestResult {
    let mut zip = ZipWriter::new(std::fs::File::create(path)?);
    let mut part = |name: &str, data: &str| -> TestResult {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(data.as_bytes())?;
        Ok(())
    };
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let pkg = "http://schemas.openxmlformats.org/package/2006/relationships";
    part(
        "[Content_Types].xml",
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/xl/workbook.xml" ContentType="application/vnd.ms-excel.sheet.macroEnabled.main+xml"/></Types>"#,
    )?;
    part(
        "_rels/.rels",
        &format!(
            r#"<Relationships xmlns="{pkg}"><Relationship Id="r1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
        ),
    )?;
    part(
        "xl/workbook.xml",
        &format!(
            r#"<workbook xmlns="{main}" xmlns:r="{rel}"><sheets><sheet name="Data" sheetId="1" r:id="r1"/><sheet name="Notes" sheetId="2" r:id="r2"/><sheet name="Locked" sheetId="3" r:id="r3"/></sheets></workbook>"#
        ),
    )?;
    let mut relationships = format!(r#"<Relationships xmlns="{pkg}">"#);
    for (i, data) in [
        r#"<row r="1"><c r="A1"><v>4</v></c><c r="B1"><f>A1*2</f><v>8</v></c></row>"#,
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>hello</t></is></c></row>"#,
        "",
    ]
    .iter()
    .enumerate()
    {
        let n = i + 1;
        write!(
            relationships,
            r#"<Relationship Id="r{n}" Type="{rel}/worksheet" Target="worksheets/sheet{n}.xml"/>"#
        )?;
        let protection = if n == 3 {
            r#"<sheetProtection sheet="1"/>"#
        } else {
            ""
        };
        part(
            &format!("xl/worksheets/sheet{n}.xml"),
            &format!(
                r#"<worksheet xmlns="{main}"><sheetData>{data}</sheetData>{protection}</worksheet>"#
            ),
        )?;
    }
    write!(
        relationships,
        r#"<Relationship Id="s" Type="{rel}/styles" Target="styles.xml"/></Relationships>"#
    )?;
    part(
        "xl/styles.xml",
        &format!(
            r#"<styleSheet xmlns="{main}"><fonts count="1"><font><name val="Calibri"/></font></fonts><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs></styleSheet>"#
        ),
    )?;
    part("xl/_rels/workbook.xml.rels", &relationships)?;
    part("xl/vbaProject.bin", "untouched macro payload")?;
    zip.finish()?;
    Ok(())
}

fn editors() -> std::io::Result<ExtensionEditors> {
    Ok(ExtensionEditors::new(
        1,
        "other.vendor",
        SessionProgram::from_binary(std::fs::read(env!("CARGO_BIN_EXE_creso-tables"))?),
        &[EditorContribution {
            id: "workbook".into(),
            title: "Workbook".into(),
            extensions: vec!["xlsm".into()],
            text_buffer: false,
            binary: false,
            default: true,
            surface: creso_extensions::editors::Surface::Grid,
        }],
        Arc::new(SessionRegistry::default()),
    )
    .with_recovery(true))
}

fn command(id: &str) -> Input {
    Input::Command { id: id.into() }
}
fn submit(id: &str, text: &str) -> Input {
    Input::Submit {
        id: id.into(),
        text: text.into(),
        backwards: false,
    }
}

#[test]
fn full_multiline_workbook_value_survives_save() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("notes.xlsm");
    fixture(&path)?;
    let editors = editors()?;
    let (doc, _) = editors.open("workbook", &path.to_string_lossy())?;
    let text = "line one\nline two & more".repeat(90);
    doc.input(submit("edit", &text), Selection::default(), 10)?;
    assert_eq!(doc.cell_text(Cell::default())?, text);
    doc.save(None)?;
    drop(doc);
    let (doc, _) = editors.open("workbook", &path.to_string_lossy())?;
    assert_eq!(doc.cell_text(Cell::default())?, text);
    Ok(())
}

#[test]
fn edits_and_undo_across_sheets_preserve_formulas_protection_and_macros() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.xlsm");
    fixture(&path)?;
    let editors = editors()?;
    let (doc, layout) = editors.open("workbook", &path.to_string_lossy())?;
    assert!(layout.selection_events && layout.own_save_conflicts);
    let page = doc.rows(0, 2)?;
    let formula = page
        .rows
        .first()
        .and_then(|row| row.cells.get(1))
        .ok_or("missing formula")?;
    assert_eq!(formula.text, "8");
    assert_eq!(formula.edit_text.as_deref(), Some("=A1*2"));
    let send = |input| doc.input(input, Selection::default(), 10);
    send(command("bold"))?;
    assert!(
        doc.rows(0, 1)?
            .rows
            .first()
            .and_then(|r| r.cells.first())
            .is_some_and(|c| c.style.bold)
    );
    send(Input::Undo)?;
    send(submit("edit", "9"))?;
    assert!(send(command("row")).is_err());
    send(command("sheet-1"))?;
    send(Input::Paste {
        text: "Munich\tDE\nParis\tFR".into(),
    })?;
    send(command("sheet-2"))?;
    assert!(send(submit("edit", "no")).is_err());
    send(Input::Undo)?;
    assert_eq!(send(Input::Copy)?.clipboard.as_deref(), Some("hello"));
    assert_eq!(send(Input::Undo)?.dirty, Some(false));
    send(Input::Redo)?;
    send(Input::Redo)?;
    send(submit("filter", "Paris"))?;
    assert_eq!(send(Input::Copy)?.clipboard.as_deref(), Some("Paris"));
    send(submit("edit", "Lyon"))?;
    send(command("clear"))?;
    assert!(doc.reload().is_err());
    let saved = dir.path().join("copy.xlsm");
    assert!(
        doc.save(Some(&dir.path().join("wrong.xlsx").to_string_lossy()))
            .is_err()
    );
    let result = doc.save(Some(&saved.to_string_lossy()))?;
    assert_eq!(result.dirty, Some(false));
    assert_eq!(result.selection, None);
    doc.reload()?;
    assert_eq!(send(Input::Copy)?.clipboard.as_deref(), Some("9"));
    let mut zip = ZipArchive::new(std::fs::File::open(saved)?)?;
    let mut read = |name: &str| -> Result<String, Box<dyn std::error::Error>> {
        let mut text = String::new();
        zip.by_name(name)?.read_to_string(&mut text)?;
        Ok(text)
    };
    assert!(read("xl/worksheets/sheet1.xml")?.contains("<f>A1*2</f>"));
    assert!(read("xl/worksheets/sheet2.xml")?.contains("Lyon"));
    assert_eq!(read("xl/vbaProject.bin")?, "untouched macro payload");
    Ok(())
}

#[test]
fn restore_keeps_filtered_edits_formatting_and_undo_across_saved_sheets() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.xlsm");
    fixture(&path)?;
    let editors = editors()?;
    let (doc, _) = editors.open("workbook", &path.to_string_lossy())?;
    let recovery = doc.recovery().ok_or("missing recovery")?;
    let send = |input| doc.input(input, Selection::default(), 10);
    send(submit("edit", "25"))?;
    send(command("bold"))?;
    let copy = dir.path().join("copy.xlsm");
    doc.save(Some(&copy.to_string_lossy()))?;
    let saved = std::fs::read(&copy)?;
    send(command("sheet-1"))?;
    send(Input::Paste {
        text: "Paris\nBonn".into(),
    })?;
    send(submit("filter", "Bonn"))?;
    send(submit("edit", "Berlin"))?;
    drop(doc);
    assert!(
        editors
            .reopen("wrong", &copy.to_string_lossy(), Some(&recovery))
            .is_err()
    );
    let (doc, layout) = editors.reopen("workbook", &copy.to_string_lossy(), Some(&recovery))?;
    assert!(layout.dirty);
    assert_eq!(std::fs::read(&copy)?, saved);
    let send = |input| doc.input(input, Selection::default(), 10);
    send(command("clear"))?;
    let page = doc.rows(0, 2)?;
    let mut cells = page
        .rows
        .iter()
        .filter_map(|row| row.cells.first())
        .map(|cell| cell.text.as_str());
    assert_eq!(cells.next(), Some("Paris"));
    assert_eq!(cells.next(), Some("Berlin"));
    send(Input::Undo)?;
    assert_eq!(send(Input::Undo)?.dirty, Some(false));
    assert_eq!(send(Input::Undo)?.dirty, Some(true));
    assert_eq!(send(Input::Copy)?.clipboard.as_deref(), Some("25"));
    send(Input::Redo)?;
    assert!(
        doc.rows(0, 1)?
            .rows
            .first()
            .and_then(|row| row.cells.first())
            .is_some_and(|cell| cell.style.bold)
    );
    send(Input::Redo)?;
    send(Input::Redo)?;
    doc.save(None)?;
    let mut zip = ZipArchive::new(std::fs::File::open(copy)?)?;
    let mut sheet = String::new();
    zip.by_name("xl/worksheets/sheet2.xml")?
        .read_to_string(&mut sheet)?;
    assert!(sheet.contains("Berlin"));
    Ok(())
}

#[test]
fn wide_rows_span_protocol_frames_and_undo_keeps_a_valid_grid() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("wide.xlsm");
    fixture(&path)?;
    let editors = editors()?;
    let (doc, _) = editors.open("workbook", &path.to_string_lossy())?;
    let send = |input| doc.input(input, Selection::default(), 10);
    send(command("sheet-1"))?;
    let row = vec!["a long value across a wide row"; 257].join("\t");
    let text = vec![row; 64].join("\n");
    send(Input::Paste { text })?;
    let page = doc.rows(0, 64)?;
    assert_eq!(page.rows.len(), 64);
    assert!(page.rows.iter().all(|r| r.cells.len() == 256));
    send(command("right"))?;
    assert_eq!(
        send(Input::Copy)?.clipboard.as_deref(),
        Some("a long value across a wide row")
    );
    send(Input::Undo)?;
    send(submit("goto", "A1"))?;
    assert_eq!(send(Input::Copy)?.clipboard.as_deref(), Some("hello"));
    Ok(())
}

#[test]
fn recreating_a_deleted_workbook_requires_confirmation_and_preserves_a_replacement() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.xlsm");
    fixture(&path)?;
    let editors = editors()?;
    let (doc, _) = editors.open("workbook", &path.to_string_lossy())?;
    doc.input(submit("edit", "25"), Selection::default(), 10)?;
    std::fs::remove_file(&path)?;
    assert!(doc.save(None).is_err());
    assert!(!path.exists());
    std::fs::write(&path, "replacement")?;
    assert!(doc.save(None).is_err());
    assert_eq!(std::fs::read_to_string(&path)?, "replacement");
    std::fs::remove_file(&path)?;
    assert!(doc.save(None).is_err());
    doc.save(None)?;
    doc.reload()?;
    assert_eq!(
        doc.input(Input::Copy, Selection::default(), 10)?
            .clipboard
            .as_deref(),
        Some("25")
    );
    Ok(())
}

#[test]
fn save_confirmation_tracks_each_disk_version_and_navigation_reaches_xfd() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.xlsm");
    fixture(&path)?;
    let editors = editors()?;
    let (doc, _) = editors.open("workbook", &path.to_string_lossy())?;
    let send = |input| doc.input(input, Selection::default(), 10);
    let last = send(submit("goto", "XFD1048576"))?
        .selection
        .ok_or("no cursor")?;
    assert_eq!(
        last.cursor,
        Cell {
            row: 1_048_575,
            column: 255
        }
    );
    assert!(
        doc.input(
            Input::Paste {
                text: "1\t2".into()
            },
            last,
            10
        )
        .is_err()
    );
    send(submit("goto", "A1"))?;
    assert_eq!(send(Input::Cut)?.clipboard.as_deref(), Some("4"));
    for data in ["outside", "another change"] {
        std::fs::write(&path, data)?;
        assert!(doc.save(None).is_err());
        assert_eq!(std::fs::read_to_string(&path)?, data);
    }
    doc.save(None)?;
    doc.reload()?;
    assert_eq!(send(Input::Copy)?.clipboard.as_deref(), Some(""));
    Ok(())
}
