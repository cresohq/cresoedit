//! Unit and property tests for [`super::Document`].

use std::error::Error;
use std::fs;
use std::path::PathBuf;

use proptest::prelude::*;
use tempfile::tempdir;

use super::{Document, DocumentId, DocumentTextSnapshot, LineEnding};
use crate::encoding::{DecodeError, OpenEncoding};
use crate::{CoreError, FileKind, LanguageId, ReadOnlyPolicy, TextEncoding};

/// Saves `doc` to `path` the way the UI does: writes a snapshot with
/// [`DocumentTextSnapshot::save_to`], then records it with [`Document::mark_saved_snapshot`].
fn save_as(doc: &mut Document, path: PathBuf) -> Result<(), CoreError> {
    let snapshot = doc.text_snapshot();
    let (line_ending, encoding) = (doc.line_ending(), doc.encoding());
    snapshot.save_to(&path, line_ending, encoding, ReadOnlyPolicy::Refuse)?;
    doc.rebind_path(path);
    doc.mark_saved_snapshot(snapshot, line_ending, encoding);
    Ok(())
}

/// Saves `doc` to its current path (see [`save_as`]) and returns that path.
fn save(doc: &mut Document) -> Result<PathBuf, Box<dyn Error>> {
    let path = doc.path().ok_or("document has no path")?.to_path_buf();
    save_as(doc, path.clone())?;
    Ok(path)
}

#[test]
fn dirty_state_clears_when_reverted_to_saved_content() {
    let mut doc = Document::new_scratch(
        DocumentId::new(1),
        "demo.rs",
        LanguageId::Rust,
        "fn main() {}\n",
    );
    assert!(!doc.is_dirty());

    doc.sync_content("fn main() { let x = 1; }\n");
    assert!(doc.is_dirty());

    doc.sync_content("fn main() {}\n");
    assert!(!doc.is_dirty());
}

#[test]
fn atomic_save_preserves_crlf_and_detects_language() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let file_path = dir.path().join("controller.php");
    fs::write(&file_path, "<?php\r\necho 'hi';\r\n")?;

    let mut doc = Document::from_file(DocumentId::new(2), file_path.clone())?;
    assert_eq!(doc.language(), LanguageId::Php);
    assert_eq!(doc.line_ending(), LineEnding::Crlf);
    assert_eq!(doc.text(), "<?php\necho 'hi';\n");
    assert!(!doc.is_dirty());

    doc.sync_content("<?php\necho 'updated';\n");
    assert!(doc.is_dirty());
    save(&mut doc)?;
    assert!(!doc.is_dirty());

    let disk = fs::read_to_string(&file_path)?;
    assert_eq!(disk, "<?php\r\necho 'updated';\r\n");
    Ok(())
}

#[test]
fn a_new_file_opens_empty_and_is_created_by_the_first_save() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("notes.rs");
    let mut doc = Document::new_at_path(DocumentId::new(1), path.clone());
    assert_eq!(doc.path(), Some(path.as_path()));
    assert_eq!(doc.language(), LanguageId::Rust);
    assert_eq!(doc.text(), "");
    assert!(!doc.is_dirty());
    assert!(!path.exists());

    doc.sync_content("fn main() {}\n");
    assert_eq!(save(&mut doc)?, path);
    assert_eq!(fs::read_to_string(&path)?, "fn main() {}\n");
    assert!(!doc.is_dirty());
    Ok(())
}

#[test]
fn saving_preserves_the_language_until_the_path_changes() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("script.txt");
    fs::write(&path, "echo hello\n")?;
    let mut doc = Document::from_file(DocumentId::new(6), path.clone())?;
    doc.set_language(LanguageId::Shell);
    doc.sync_content("echo goodbye\n");
    doc.rebind_path(path.clone());
    assert_eq!(doc.language(), LanguageId::Shell);
    assert!(doc.is_dirty());

    save(&mut doc)?;
    assert_eq!(doc.language(), LanguageId::Shell);
    assert!(!doc.is_dirty());
    assert_eq!(fs::read_to_string(path)?, "echo goodbye\n");

    save_as(&mut doc, dir.path().join("script.py"))?;
    assert_eq!(doc.language(), LanguageId::Python);
    Ok(())
}

#[test]
fn from_file_opens_images_without_reading_utf8() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let file_path = dir.path().join("preview.png");
    // Minimal valid 1×1 PNG.
    #[rustfmt::skip]
    let png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8,
        0xFF, 0xFF, 0x3F, 0x00, 0x05, 0xFE, 0x02, 0xFE, 0xA7, 0x35, 0x81, 0x84, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    fs::write(&file_path, png)?;

    let doc = Document::from_file(DocumentId::new(4), file_path.clone())?;
    assert!(doc.is_image());
    assert!(!doc.is_svg());
    assert!(!doc.can_edit_text());
    assert_eq!(doc.kind(), FileKind::Image);
    assert_eq!(doc.path(), Some(file_path.as_path()));
    assert_eq!(doc.text(), "");
    assert_eq!(doc.byte_size(), u64::try_from(png.len())?);
    assert_eq!(doc.pixel_size(), Some(crate::PixelSize::new(1, 1)));
    assert!(!doc.is_dirty());
    Ok(())
}

/// #370: renaming an open PNG to `.txt` must not turn its empty placeholder into text to save.
#[test]
fn renamed_raster_image_stays_a_viewer_without_text() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("shot.png");
    fs::write(
        &path,
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00],
    )?;
    let mut doc = Document::from_file(DocumentId::new(40), path)?;
    for renamed in ["shot.txt", "shot.svg", "shot"] {
        doc.rebind_path(dir.path().join(renamed));
        assert_eq!(doc.kind(), FileKind::Image, "renamed to {renamed}");
        assert!(doc.is_viewer_only() && !doc.can_edit_text() && !doc.is_svg());
        doc.sync_content("placeholder");
        assert_eq!(doc.text(), "");
        assert!(!doc.is_dirty());
    }

    // An SVG keeps its editable source when renamed to a raster name.
    let svg_path = dir.path().join("logo.svg");
    fs::write(&svg_path, "<svg/>\n")?;
    let mut svg = Document::from_file(DocumentId::new(41), svg_path)?;
    svg.rebind_path(dir.path().join("logo.png"));
    assert_eq!(svg.kind(), FileKind::Text);
    assert!(svg.can_edit_text());
    assert_eq!(svg.text(), "<svg/>\n");
    Ok(())
}

#[test]
fn from_file_loads_svg_source_for_code_view() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let file_path = dir.path().join("logo.svg");
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\"/>\n";
    fs::write(&file_path, svg)?;

    let mut doc = Document::from_file(DocumentId::new(5), file_path.clone())?;
    assert!(doc.is_image());
    assert!(doc.is_svg());
    assert!(doc.can_edit_text());
    assert_eq!(doc.language(), LanguageId::Html);
    assert_eq!(doc.text(), svg);
    assert_eq!(doc.byte_size(), u64::try_from(svg.len())?);
    assert_eq!(doc.pixel_size(), None);

    doc.sync_content("<svg/>\n");
    assert!(doc.is_dirty());
    save(&mut doc)?;
    assert!(!doc.is_dirty());
    assert_eq!(fs::read_to_string(&file_path)?, "<svg/>\n");
    Ok(())
}

#[test]
fn set_line_ending_marks_dirty_only_when_it_changes() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("crlf.txt");
    fs::write(&path, "one\r\ntwo\r\n")?;
    let mut doc = Document::from_file(DocumentId::new(1), path.clone())?;
    doc.set_line_ending(LineEnding::Crlf);
    assert!(!doc.is_dirty());
    doc.set_line_ending(LineEnding::Lf);
    assert!(doc.is_dirty());
    save(&mut doc)?;
    assert_eq!(fs::read_to_string(&path)?, "one\ntwo\n");
    Ok(())
}

#[test]
fn line_ending_changes_remain_dirty_after_syncing_text() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("mixed.txt");
    fs::write(&path, "one\r\ntwo\rthree\n")?;
    let mut doc = Document::from_file(DocumentId::new(1), path.clone())?;
    assert_eq!(doc.line_ending(), LineEnding::Crlf);
    assert_eq!(doc.text(), "one\ntwo\nthree\n");
    doc.toggle_line_ending();
    doc.sync_content("one\ntwo\nthree\n");
    assert!(doc.is_dirty());
    doc.toggle_line_ending();
    assert!(!doc.is_dirty());
    doc.toggle_line_ending();
    save(&mut doc)?;
    let reloaded = Document::from_file(doc.id(), path)?;
    assert_eq!(reloaded.line_ending(), LineEnding::Lf);
    assert_eq!(reloaded.text(), doc.text());
    assert!(!reloaded.is_dirty());
    Ok(())
}

#[test]
fn utf8_bom_unicode_and_former_invalid_utf8_survive_save() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("note.txt");
    let unicode = "\u{feff}e\u{301}🦀\r\n";
    fs::write(&path, unicode)?;
    let mut doc = Document::from_file(DocumentId::new(1), path.clone())?;
    assert_eq!(doc.encoding(), TextEncoding::Utf8Bom);
    assert_eq!(doc.text(), "e\u{301}🦀\n");
    save(&mut doc)?;
    assert_eq!(fs::read(&path)?, unicode.as_bytes());

    let cases = [
        (
            &b"prefix\xf0\x9f"[..],
            TextEncoding::Windows1252,
            "prefixðŸ",
        ),
        (&b"\xff\xfet\x00"[..], TextEncoding::Utf16Le, "t"),
    ];
    for (bytes, encoding, text) in cases {
        fs::write(&path, bytes)?;
        let mut doc = Document::from_file(doc.id(), path.clone())?;
        assert_eq!((doc.encoding(), doc.text().as_str()), (encoding, text));
        save(&mut doc)?;
        assert_eq!(fs::read(&path)?, bytes);
    }
    Ok(())
}

#[test]
fn failed_save_as_keeps_document_and_existing_files() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("source.txt");
    fs::write(&path, "saved")?;
    let mut doc = Document::from_file(DocumentId::new(1), path.clone())?;
    doc.sync_content("unsaved");
    assert!(save_as(&mut doc, dir.path().to_path_buf()).is_err());
    assert_eq!(doc.path(), Some(path.as_path()));
    assert_eq!(doc.text(), "unsaved");
    assert!(doc.is_dirty());
    assert_eq!(fs::read_to_string(&path)?, "saved");
    Ok(())
}

#[test]
fn asynchronous_save_tracks_the_written_revision_and_its_line_endings() {
    let mut doc = Document::new_scratch(DocumentId::new(1), "note", LanguageId::PlainText, "old\n");
    doc.sync_content("new\n");
    doc.toggle_line_ending();
    doc.mark_saved_snapshot(
        DocumentTextSnapshot::from_normalized("old\n"),
        LineEnding::Lf,
        TextEncoding::Utf8,
    );
    assert_eq!(doc.byte_size(), 4);
    assert_eq!(doc.text(), "new\n");
    assert!(doc.is_dirty());
    doc.sync_content("old\n");
    assert!(doc.is_dirty());
    doc.toggle_line_ending();
    assert!(!doc.is_dirty());
}

proptest! {
    #[test]
    // A leading U+FEFF becomes the byte order mark, and text full of null bytes can read as
    // UTF-16, so the generators leave both out.
    fn lf_documents_round_trip_losslessly(content in "[^\r\u{0}\u{feff}]{0,512}") {
        let dir = tempdir().map_err(|e| TestCaseError::fail(e.to_string()))?;
        let path = dir.path().join("roundtrip.rs");

        let mut doc = Document::new_untitled(DocumentId::new(10), 1, LanguageId::Rust);
        doc.sync_content(&content);
        save_as(&mut doc, path.clone()).map_err(|e| TestCaseError::fail(e.to_string()))?;

        let reloaded = Document::from_file(DocumentId::new(11), path)
            .map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert_eq!(reloaded.text(), content);
        prop_assert!(!reloaded.is_dirty());
    }

    #[test]
    fn crlf_documents_round_trip_losslessly(
        lines in prop::collection::vec("[^\r\n\u{0}\u{feff}]{0,64}", 1..16),
        final_newline in any::<bool>(),
    ) {
        let dir = tempdir()?;
        let path = dir.path().join("roundtrip.txt");
        let mut content = lines.join("\n");
        if final_newline {
            content.push('\n');
        }
        let mut doc = Document::new_untitled(DocumentId::new(10), 1, LanguageId::PlainText);
        doc.toggle_line_ending();
        doc.sync_content(&content);
        save_as(&mut doc, path.clone())?;
        prop_assert_eq!(fs::read_to_string(&path)?, content.replace('\n', "\r\n"));
        let reloaded = Document::from_file(doc.id(), path)?;
        prop_assert_eq!(reloaded.text(), content);
        prop_assert!(!reloaded.is_dirty());
    }

    #[test]
    fn undo_and_redo_snapshots_are_dirty_only_away_from_the_saved_revision(
        history in prop::collection::vec("[^\r]{0,64}", 2..12),
    ) {
        let mut doc = Document::new_untitled(DocumentId::new(10), 1, LanguageId::PlainText);
        let saved = history.get(history.len() / 2).ok_or_else(|| TestCaseError::fail("missing revision"))?;
        doc.mark_saved_snapshot(
            DocumentTextSnapshot::from_normalized(saved),
            LineEnding::Lf,
            TextEncoding::Utf8,
        );
        for text in history.iter().chain(history.iter().rev()).chain(&history) {
            doc.sync_content(text);
            prop_assert_eq!(&doc.text(), text);
            prop_assert_eq!(doc.is_dirty(), text != saved);
        }
    }
}

#[test]
fn text_snapshot_is_isolated_from_subsequent_edits() {
    let mut doc = Document::new_untitled(DocumentId::new(99), 1, LanguageId::Rust);
    doc.sync_content("fn before() {}\n");
    let snapshot = doc.text_snapshot();
    doc.sync_content("fn after() {}\n");
    assert_eq!(snapshot.into_string(), "fn before() {}\n");
    assert_eq!(doc.text(), "fn after() {}\n");
}

#[test]
fn detects_documents_exceeding_syntax_highlight_limits() {
    let mut normal = Document::new_untitled(DocumentId::new(100), 1, LanguageId::Sql);
    normal.sync_content("SELECT 1;\nSELECT 2;\n");
    assert_eq!(normal.text_byte_len(), 20);
    assert!(!normal.exceeds_syntax_highlight_limits());

    let mut wide = Document::new_untitled(DocumentId::new(101), 2, LanguageId::Sql);
    wide.sync_content(&"x".repeat(crate::MAX_SYNTAX_HIGHLIGHT_LINE_BYTES + 1));
    assert!(wide.exceeds_syntax_highlight_limits());
}

#[test]
fn syncing_an_editor_rope_shares_it_and_tracks_dirty_state() {
    let mut doc =
        Document::new_scratch(DocumentId::new(7), "a.txt", LanguageId::PlainText, "abc\n");
    let mut editor = doc.rope().clone();
    editor.insert(3, "d");
    doc.sync_rope(editor.clone(), true);
    assert_eq!(doc.text(), "abcd\n");
    assert!(doc.is_dirty());

    // Same length, different content: dirty via the chunk comparison.
    editor.remove(3..4);
    editor.insert(0, "x");
    doc.sync_rope(editor.clone(), true);
    assert_eq!(doc.text(), "xabc\n");
    assert!(doc.is_dirty());

    editor.remove(0..1);
    doc.sync_rope(editor, true);
    assert!(!doc.is_dirty());
}

#[test]
fn syncing_a_rope_with_carriage_returns_normalizes_it() {
    let mut doc = Document::new_untitled(DocumentId::new(8), 1, LanguageId::PlainText);
    doc.sync_rope(ropey::Rope::from_str("a\r\nb\rc\n"), false);
    assert_eq!(doc.text(), "a\nb\nc\n");
    assert_eq!(doc.line_count(), 4);
}

#[test]
fn async_save_snapshot_reports_the_encoded_disk_size() {
    let mut doc =
        Document::new_scratch(DocumentId::new(9), "w.txt", LanguageId::PlainText, "a\nb\n");
    let snapshot = doc.text_snapshot();
    doc.mark_saved_snapshot(snapshot, LineEnding::Crlf, TextEncoding::Utf8);
    assert_eq!(doc.byte_size(), 6);
}

proptest! {
    #[test]
    fn rope_sync_matches_string_sync(
        base in "[^\r]{0,128}",
        edits in prop::collection::vec((any::<prop::sample::Index>(), "[^\r]{0,8}", 0usize..4), 0..16),
    ) {
        let mut by_string = Document::new_scratch(DocumentId::new(1), "s", LanguageId::PlainText, &base);
        let mut by_rope = by_string.clone();
        let mut text = base.clone();
        let mut rope = by_rope.rope().clone();
        for (at, insert, remove) in edits {
            let start = text.floor_char_boundary(at.index(text.len() + 1));
            let end = text.floor_char_boundary((start + remove).min(text.len())).max(start);
            text.replace_range(start..end, &insert);
            rope.remove(start..end);
            rope.insert(start, &insert);
            by_string.sync_content(&text);
            by_rope.sync_rope(rope.clone(), true);
            prop_assert_eq!(by_rope.text(), by_string.text());
            prop_assert_eq!(by_rope.is_dirty(), by_string.is_dirty());
            prop_assert_eq!(by_rope.is_dirty(), text != base);
        }
    }
}

#[test]
fn from_file_opens_media_by_path_without_reading_it() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let file_path = dir.path().join("clip.mp4");
    fs::write(&file_path, b"\x00\x00\x00\x18ftypmp42\xff binary")?;

    let mut doc = Document::from_file(DocumentId::new(7), file_path)?;
    assert!(doc.is_video() && doc.is_viewer_only() && !doc.can_edit_text());
    assert_eq!(doc.kind(), FileKind::Video);
    assert_eq!(doc.text(), "");
    doc.set_viewer_dirty(true);
    assert!(!doc.is_dirty());

    let song = dir.path().join("song.mp3");
    fs::write(&song, b"ID3\x04\x00\xff\xfb binary")?;
    let song = Document::from_file(DocumentId::new(9), song)?;
    assert_eq!(song.kind(), FileKind::Audio);
    assert!(song.is_media() && !song.is_video() && song.is_viewer_only());
    assert!(Document::from_file(DocumentId::new(8), dir.path().join("missing.mov")).is_err());
    Ok(())
}

#[test]
fn from_file_never_opens_a_pdf_as_text() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    // Some PDFs are pure ASCII; they still go to the extension editor for binary files.
    for (name, bytes) in [
        ("paper.pdf", &b"%PDF-1.4\n1 0 obj << >> endobj\n%%EOF\n"[..]),
        ("SCAN.PDF", &b"%PDF-1.7\n\xff\xfe binary"[..]),
    ] {
        let file_path = dir.path().join(name);
        fs::write(&file_path, bytes)?;
        for encoding in [
            OpenEncoding::Detect,
            OpenEncoding::Exact(TextEncoding::Utf8),
        ] {
            assert!(matches!(
                Document::from_file_with(DocumentId::new(6), file_path.clone(), encoding),
                Err(CoreError::Decode(DecodeError::Binary))
            ));
        }
    }
    // The file is not read: a missing PDF is reported the same way.
    assert!(matches!(
        Document::from_file(DocumentId::new(7), dir.path().join("missing.pdf")),
        Err(CoreError::Decode(DecodeError::Binary))
    ));

    let mut text = Document::new_scratch(DocumentId::new(7), "a.txt", LanguageId::PlainText, "x");
    text.set_viewer_dirty(true);
    assert!(!text.is_dirty(), "text documents keep their computed state");
    Ok(())
}

#[test]
fn non_utf8_files_open_and_save_back_byte_for_byte() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let cases: [(&str, &[u8], TextEncoding, &str); 4] = [
        (
            "latin.php",
            b"<?php echo 'Gr\xFC\xDFe';\r\n",
            TextEncoding::Windows1252,
            "<?php echo 'Grüße';\n",
        ),
        (
            "bom.txt",
            b"\xEF\xBB\xBFhi\n",
            TextEncoding::Utf8Bom,
            "hi\n",
        ),
        (
            "wide.txt",
            b"\xFF\xFEa\0\r\0\n\0",
            TextEncoding::Utf16Le,
            "a\n",
        ),
        ("plain.txt", b"x", TextEncoding::Utf8, "x"),
    ];
    for (name, bytes, encoding, text) in cases {
        let path = dir.path().join(name);
        fs::write(&path, bytes)?;
        let mut doc = Document::from_file(DocumentId::new(1), path.clone())?;
        assert_eq!(doc.encoding(), encoding, "{name}");
        assert_eq!(doc.text(), text, "{name}");
        assert_eq!(doc.byte_size(), u64::try_from(bytes.len())?);
        save(&mut doc)?;
        assert_eq!(fs::read(&path)?, bytes, "{name}");
        assert_eq!(doc.byte_size(), u64::try_from(bytes.len())?, "{name}");
    }
    Ok(())
}

#[test]
fn binary_files_do_not_open_as_text() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("data.bin");
    fs::write(&path, b"\x00\x01\x02\xFF\xFE\x00")?;
    let result = Document::from_file(DocumentId::new(1), path);
    assert!(matches!(
        result,
        Err(crate::CoreError::Decode(crate::DecodeError::Binary))
    ));
    Ok(())
}

#[test]
fn reopening_and_saving_with_an_encoding_switch_it() -> Result<(), Box<dyn Error>> {
    let dir = tempdir()?;
    let path = dir.path().join("euro.txt");
    fs::write(&path, b"\xA4 5\n")?;
    let exact = crate::OpenEncoding::Exact(TextEncoding::Iso8859_15);
    let mut doc = Document::from_file_with(DocumentId::new(1), path.clone(), exact)?;
    assert_eq!(doc.text(), "€ 5\n");
    let snapshot = doc.text_snapshot();
    snapshot.save_to(
        &path,
        doc.line_ending(),
        TextEncoding::Utf8,
        ReadOnlyPolicy::Refuse,
    )?;
    doc.mark_saved_snapshot(snapshot, doc.line_ending(), TextEncoding::Utf8);
    assert_eq!(doc.encoding(), TextEncoding::Utf8);
    assert!(!doc.is_dirty());
    assert_eq!(fs::read(&path)?, "€ 5\n".as_bytes());
    Ok(())
}
