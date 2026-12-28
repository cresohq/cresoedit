use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use super::{BufferBackup, MAX_SLOT_AGE, SlotId, SlotSummary, UnsavedStore};
use crate::{
    Document, DocumentId, DocumentTextSnapshot, LanguageId, LineEnding, OpenEncoding, TextEncoding,
};

type TestResult = Result<(), Box<dyn Error>>;

fn untitled(name: &str, language: LanguageId, text: &str) -> Document {
    let mut doc = Document::new_untitled_named(DocumentId::new(1), name, language);
    doc.sync_content(text);
    doc
}

fn edited_file(path: &Path, text: &str) -> Result<Document, Box<dyn Error>> {
    let mut doc = Document::from_file(DocumentId::new(2), path.to_path_buf())?;
    doc.sync_content(text);
    Ok(doc)
}

fn store(dir: &Path) -> UnsavedStore {
    UnsavedStore::new(dir.join("unsaved"))
}

#[test]
fn round_trips_untitled_tabs_and_edited_files() -> TestResult {
    let dir = tempfile::tempdir()?;
    let project = dir.path().join("project");
    fs::create_dir(&project)?;
    let file = project.join("main.rs");
    fs::write(&file, "fn main() {}\n")?;
    let store = store(dir.path());
    let slot = SlotId::generate();

    let mut edited = edited_file(&file, "fn main() { run(); }\n")?;
    edited.set_line_ending(LineEnding::Crlf);
    let buffers = [
        BufferBackup::of(
            &untitled("Untitled-1", LanguageId::Json, "{}"),
            "d1".into(),
            true,
        ),
        BufferBackup::of(
            &untitled("Untitled-3", LanguageId::PlainText, "notes"),
            "d3".into(),
            true,
        ),
        BufferBackup::of(&edited, "d2".into(), true),
    ];
    store.write_slot(&slot, Some(&project), &buffers)?;

    let slots = store.scan(MAX_SLOT_AGE, SystemTime::now())?;
    assert_eq!(
        slots,
        vec![SlotSummary {
            id: slot.clone(),
            project: Some(project),
        }]
    );
    let restored = store.read_slot(&slot)?;
    let names: Vec<_> = restored.iter().map(|b| b.untitled_name.as_str()).collect();
    assert_eq!(names, ["Untitled-1", "Untitled-3", ""]);
    let texts: Vec<_> = restored.iter().map(|b| b.text.as_str()).collect();
    assert_eq!(texts, ["{}", "notes", "fn main() { run(); }\n"]);

    let mut docs = restored
        .into_iter()
        .map(|buffer| buffer.into_document(DocumentId::new(9)));
    let first = docs.next().ok_or("missing untitled tab")?;
    assert_eq!(first.document.display_name(), "Untitled-1");
    assert_eq!(first.document.language(), LanguageId::Json);
    assert!(first.document.is_dirty());
    assert!(!first.changed_on_disk);
    let _second = docs.next().ok_or("missing second untitled tab")?;
    let file_doc = docs.next().ok_or("missing edited file")?;
    assert_eq!(file_doc.document.path(), Some(file.as_path()));
    assert_eq!(file_doc.document.text(), "fn main() { run(); }\n");
    assert_eq!(file_doc.document.line_ending(), LineEnding::Crlf);
    assert!(file_doc.document.is_dirty(), "restored edits stay unsaved");
    assert!(!file_doc.changed_on_disk);
    Ok(())
}

#[test]
fn file_changed_on_disk_is_reported_and_keeps_the_unsaved_text() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("notes.md");
    fs::write(&file, "one\n")?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    let backup = BufferBackup::of(&edited_file(&file, "one\nmine\n")?, "d1".into(), true);
    store.write_slot(&slot, None, &[backup])?;

    fs::write(&file, "theirs\n")?;
    let buffer = store.read_slot(&slot)?.pop().ok_or("missing buffer")?;
    let restored = buffer.into_document(DocumentId::new(1));
    assert!(restored.changed_on_disk);
    assert_eq!(restored.document.text(), "one\nmine\n");
    assert!(restored.document.is_dirty());
    Ok(())
}

#[test]
fn a_reopened_encoding_survives_the_backup() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("prices.txt");
    // "5 €" in ISO-8859-15; read as Windows-1252 the last byte would be "¤".
    fs::write(&file, b"5 \xA4\n")?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    let mut doc = Document::from_file_with(
        DocumentId::new(2),
        file,
        OpenEncoding::Exact(TextEncoding::Iso8859_15),
    )?;
    doc.sync_content("5 \u{20AC}\n6 \u{20AC}\n");
    store.write_slot(&slot, None, &[BufferBackup::of(&doc, "d2".into(), true)])?;

    let restored = store.read_slot(&slot)?.pop().ok_or("missing backup")?;
    let restored = restored.into_document(DocumentId::new(9));
    assert!(!restored.changed_on_disk);
    assert!(restored.document.is_dirty());
    assert_eq!(restored.document.encoding(), TextEncoding::Iso8859_15);
    Ok(())
}

#[test]
fn a_file_that_never_existed_restores_as_unsaved_new_file() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("new.txt");
    let mut doc = Document::new_at_path(DocumentId::new(1), file.clone());
    doc.sync_content("draft");
    let store = store(dir.path());
    let slot = SlotId::generate();
    store.write_slot(&slot, None, &[BufferBackup::of(&doc, "d1".into(), true)])?;

    let buffer = store.read_slot(&slot)?.pop().ok_or("missing buffer")?;
    let restored = buffer.into_document(DocumentId::new(1));
    assert!(!restored.changed_on_disk);
    assert_eq!(restored.document.path(), Some(file.as_path()));
    assert_eq!(restored.document.text(), "draft");
    assert!(restored.document.is_dirty());
    Ok(())
}

#[test]
fn a_fish_file_backed_up_as_shell_restores_as_fish() -> TestResult {
    let dir = tempfile::tempdir()?;
    for (name, stored, expected) in [
        ("config.fish", LanguageId::Shell, LanguageId::Fish),
        ("config.fish", LanguageId::PlainText, LanguageId::PlainText),
        ("notes.txt", LanguageId::Shell, LanguageId::Shell),
    ] {
        let file = dir.path().join(name);
        fs::write(&file, "echo a\n")?;
        let mut edited = edited_file(&file, "echo b\n")?;
        edited.set_language(stored);
        let store = store(dir.path());
        let slot = SlotId::generate();
        store.write_slot(&slot, None, &[BufferBackup::of(&edited, "d1".into(), true)])?;
        let restored = store
            .read_slot(&slot)?
            .into_iter()
            .next()
            .ok_or("no buffer")?
            .into_document(DocumentId::new(3));
        assert_eq!(restored.document.language(), expected, "{name}");
    }
    Ok(())
}

#[test]
fn unchanged_texts_are_kept_and_closed_buffers_removed() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    let a = untitled("Untitled-1", LanguageId::PlainText, "a");
    let b = untitled("Untitled-2", LanguageId::PlainText, "b");
    store.write_slot(
        &slot,
        None,
        &[
            BufferBackup::of(&a, "d1".into(), true),
            BufferBackup::of(&b, "d2".into(), true),
        ],
    )?;
    let slot_dir = store.root().join(slot.as_str());
    // Marked unchanged: the file in the slot is the backup, whatever the snapshot says.
    let mut stale = BufferBackup::of(&a, "d1".into(), false);
    stale.text = DocumentTextSnapshot::from_normalized("not written");
    store.write_slot(&slot, None, &[stale])?;

    assert_eq!(fs::read_to_string(slot_dir.join("d1.txt"))?, "a");
    assert!(
        !slot_dir.join("d2.txt").exists(),
        "closed buffer's text is removed"
    );
    let restored = store.read_slot(&slot)?;
    assert_eq!(restored.len(), 1);
    assert!(restored.iter().all(|b| b.base_fingerprint.is_some()));
    Ok(())
}

#[test]
fn writing_no_buffers_removes_the_slot() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    let doc = untitled("Untitled-1", LanguageId::PlainText, "a");
    store.write_slot(&slot, None, &[BufferBackup::of(&doc, "d1".into(), true)])?;
    store.write_slot(&slot, None, &[])?;
    assert!(!store.root().join(slot.as_str()).exists());
    assert_eq!(store.scan(MAX_SLOT_AGE, SystemTime::now())?, Vec::new());
    store.remove_slot(&slot)?;
    Ok(())
}

#[test]
fn scan_reads_nothing_without_a_store_and_removes_old_slots() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path());
    assert_eq!(store.scan(MAX_SLOT_AGE, SystemTime::now())?, Vec::new());

    let slot = SlotId::generate();
    let doc = untitled("Untitled-1", LanguageId::PlainText, "a");
    store.write_slot(&slot, None, &[BufferBackup::of(&doc, "d1".into(), true)])?;
    fs::create_dir_all(store.root().join("not-a-slot"))?;
    assert_eq!(store.scan(MAX_SLOT_AGE, SystemTime::now())?.len(), 1);

    let later = SystemTime::now() + MAX_SLOT_AGE + Duration::from_secs(60);
    assert_eq!(store.scan(MAX_SLOT_AGE, later)?, Vec::new());
    assert!(!store.root().join(slot.as_str()).exists());
    assert!(
        store.root().join("not-a-slot").exists(),
        "foreign folders stay"
    );
    Ok(())
}

#[test]
fn invalid_keys_and_slot_names_are_rejected() -> TestResult {
    assert!(SlotId::parse("../etc").is_none());
    assert!(SlotId::parse("sABC").is_none());
    assert!(SlotId::parse("").is_none());
    let generated = SlotId::generate();
    assert_eq!(SlotId::parse(generated.as_str()), Some(generated));
    assert_ne!(SlotId::generate(), SlotId::generate());

    let dir = tempfile::tempdir()?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    let doc = untitled("Untitled-1", LanguageId::PlainText, "a");
    store.write_slot(
        &slot,
        None,
        &[
            BufferBackup::of(&doc, "../escape".into(), true),
            BufferBackup::of(&doc, "d1".into(), true),
            BufferBackup::of(&doc, "d1".into(), true),
        ],
    )?;
    assert_eq!(store.read_slot(&slot)?.len(), 1);
    assert!(!dir.path().join("escape.txt").exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn backups_are_readable_by_the_user_only() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir()?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    let doc = untitled("Untitled-1", LanguageId::PlainText, "secret");
    store.write_slot(&slot, None, &[BufferBackup::of(&doc, "d1".into(), true)])?;
    let slot_dir = store.root().join(slot.as_str());
    let mode = |path: &Path| fs::metadata(path).map(|meta| meta.permissions().mode() & 0o777);
    assert_eq!(mode(store.root())?, 0o700);
    assert_eq!(mode(&slot_dir)?, 0o700);
    assert_eq!(mode(&slot_dir.join("d1.txt"))?, 0o600);
    assert_eq!(mode(&slot_dir.join("tabs.toml"))?, 0o600);
    Ok(())
}

#[test]
fn fingerprints_are_stable_and_ignore_rope_chunking() {
    assert_eq!(
        DocumentTextSnapshot::from_normalized("a").fingerprint(),
        0xaf63_dc4c_8601_ec8c
    );
    let long = "line of text\n".repeat(10_000);
    let mut edited = Document::new_untitled_named(DocumentId::new(1), "x", LanguageId::PlainText);
    edited.sync_content(&format!("{long}tail"));
    edited.sync_content(&format!("{long}tail"));
    assert_eq!(
        edited.text_snapshot().fingerprint(),
        DocumentTextSnapshot::from_normalized(&format!("{long}tail")).fingerprint()
    );
    assert_ne!(
        DocumentTextSnapshot::from_normalized("a").fingerprint(),
        DocumentTextSnapshot::from_normalized("b").fingerprint()
    );
}

#[test]
fn a_file_known_to_have_changed_on_disk_stays_reported() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("notes.md");
    fs::write(&file, "theirs\n")?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    // Restored once already: the base is the file's new text, but the edits predate it.
    let mut backup = BufferBackup::of(&edited_file(&file, "mine\n")?, "d1".into(), true);
    backup.changed_on_disk = true;
    store.write_slot(&slot, None, &[backup])?;

    let buffer = store.read_slot(&slot)?.pop().ok_or("missing buffer")?;
    assert!(buffer.into_document(DocumentId::new(1)).changed_on_disk);
    Ok(())
}

/// Regression for #233: one buffer whose path is not valid UTF-8 used to fail the whole slot, so
/// no buffer of the window was backed up.
#[cfg(unix)]
#[test]
fn a_non_utf8_path_skips_only_that_buffer() -> TestResult {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let dir = tempfile::tempdir()?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    let mut bad = BufferBackup::of(
        &untitled("Untitled-1", LanguageId::PlainText, "lost"),
        "d1".into(),
        true,
    );
    bad.path = Some(OsString::from_vec(b"/tmp/f\xff.txt".to_vec()).into());
    let good = BufferBackup::of(
        &untitled("Untitled-2", LanguageId::PlainText, "kept"),
        "d2".into(),
        true,
    );
    let project = dir.path().join("project");
    store.write_slot(&slot, Some(&project), &[bad, good])?;

    let slots = store.scan(MAX_SLOT_AGE, SystemTime::now())?;
    assert_eq!(
        slots,
        vec![SlotSummary {
            id: slot.clone(),
            project: Some(project),
        }]
    );
    let texts: Vec<_> = store
        .read_slot(&slot)?
        .into_iter()
        .map(|buffer| buffer.text)
        .collect();
    assert_eq!(texts, ["kept"]);
    assert!(!store.root().join(slot.as_str()).join("d1.txt").exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_non_utf8_project_still_backs_up_its_buffers_without_it() -> TestResult {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let dir = tempfile::tempdir()?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    let project = std::path::PathBuf::from(OsString::from_vec(b"/tmp/root\xff".to_vec()));
    let doc = untitled("Untitled-1", LanguageId::PlainText, "kept");
    store.write_slot(
        &slot,
        Some(&project),
        &[BufferBackup::of(&doc, "d1".into(), true)],
    )?;

    let slots = store.scan(MAX_SLOT_AGE, SystemTime::now())?;
    assert_eq!(
        slots,
        vec![SlotSummary {
            id: slot.clone(),
            project: None,
        }]
    );
    assert_eq!(store.read_slot(&slot)?.len(), 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_slot_whose_only_buffers_have_non_utf8_paths_is_removed() -> TestResult {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let dir = tempfile::tempdir()?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    let doc = untitled("Untitled-1", LanguageId::PlainText, "a");
    store.write_slot(&slot, None, &[BufferBackup::of(&doc, "d1".into(), true)])?;
    let mut bad = BufferBackup::of(&doc, "d1".into(), true);
    bad.path = Some(OsString::from_vec(b"/tmp/f\xff.txt".to_vec()).into());
    store.write_slot(&slot, None, &[bad])?;

    assert!(!store.root().join(slot.as_str()).exists());
    assert_eq!(store.scan(MAX_SLOT_AGE, SystemTime::now())?, Vec::new());
    Ok(())
}

#[test]
fn backups_follow_a_renamed_project_folder() -> TestResult {
    let dir = tempfile::tempdir()?;
    let old = dir.path().join("old");
    let new = dir.path().join("new");
    fs::create_dir(&old)?;
    let file = old.join("main.rs");
    fs::write(&file, "saved\n")?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    let edited = edited_file(&file, "edited\n")?;
    let backup = BufferBackup::of(&edited, String::from("b1"), true);
    store.write_slot(&slot, Some(&old), &[backup])?;

    fs::rename(&old, &new)?;
    store.follow_folder_move(&slot, &crate::FolderMove::new(&old, &new))?;

    let slots = store.scan(MAX_SLOT_AGE, SystemTime::now())?;
    assert_eq!(
        slots.first().and_then(|slot| slot.project.as_deref()),
        Some(new.as_path())
    );
    let buffers = store.read_slot(&slot)?;
    let buffer = buffers.first().ok_or("no buffer")?;
    assert_eq!(buffer.path.as_deref(), Some(new.join("main.rs").as_path()));
    assert_eq!(buffer.text, "edited\n");
    Ok(())
}

#[test]
fn a_missing_or_damaged_text_costs_only_its_own_buffer() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    let buffers = ["one", "two", "three"].map(|text| {
        let doc = untitled(text, LanguageId::PlainText, text);
        BufferBackup::of(&doc, format!("d-{text}"), true)
    });
    store.write_slot(&slot, None, &buffers)?;
    let slot_dir = store.root().join(slot.as_str());
    fs::remove_file(slot_dir.join("d-one.txt"))?;
    fs::write(slot_dir.join("d-two.txt"), b"\xFF\xFE")?;

    let restored = store.read_slot(&slot)?;
    let texts: Vec<_> = restored.iter().map(|b| b.text.as_str()).collect();
    assert_eq!(texts, ["three"]);
    Ok(())
}

/// A damaged list, or one of a newer version, is reported and stays on disk with its texts.
#[test]
fn a_slot_that_cannot_be_read_is_kept_and_does_not_hide_the_others() -> TestResult {
    for manifest in ["not toml [", "version = 99\n"] {
        let dir = tempfile::tempdir()?;
        let store = store(dir.path());
        let doc = untitled("Untitled-1", LanguageId::PlainText, "text");
        let (damaged, good) = (SlotId::generate(), SlotId::generate());
        for slot in [&damaged, &good] {
            store.write_slot(slot, None, &[BufferBackup::of(&doc, "d1".into(), true)])?;
        }
        let damaged_dir = store.root().join(damaged.as_str());
        fs::write(damaged_dir.join("tabs.toml"), manifest)?;

        let slots = store.scan(MAX_SLOT_AGE, SystemTime::now())?;
        let ids: Vec<_> = slots.iter().map(|slot| &slot.id).collect();
        assert_eq!(ids, [&good], "{manifest}");
        assert!(store.read_slot(&damaged).is_err(), "{manifest}");
        assert_eq!(fs::read_to_string(damaged_dir.join("d1.txt"))?, "text");
    }
    Ok(())
}

/// The file became something that is not text: the unsaved text is still there, and saving it
/// first asks about the change on disk.
#[test]
fn unsaved_text_survives_a_file_that_can_no_longer_be_opened() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("notes.md");
    // Empty like the document of a file that did not open: only the failed read tells them apart.
    fs::write(&file, "")?;
    let store = store(dir.path());
    let slot = SlotId::generate();
    let backup = BufferBackup::of(&edited_file(&file, "mine\n")?, "d1".into(), true);
    store.write_slot(&slot, None, &[backup])?;

    fs::write(&file, b"\0\x01\x02\0")?;
    let buffer = store.read_slot(&slot)?.pop().ok_or("missing buffer")?;
    let restored = buffer.into_document(DocumentId::new(1));
    assert!(restored.changed_on_disk);
    assert_eq!(restored.document.path(), Some(file.as_path()));
    assert_eq!(restored.document.text(), "mine\n");
    assert!(restored.document.is_dirty());
    Ok(())
}
