//! Exercise the process-wide language registry in isolation from built-in language tests.
use std::io::{Cursor, Write as _};
use std::path::Path;

use creso_core::language_addons::{BracketStyle, LanguageAddon, LanguageDefinition, Pack};
use creso_core::{
    BracketDepthCache, BufferBackup, Document, DocumentId, LanguageId, Rope, SlotId, UnsavedStore,
    toggle_line_comment,
};
use zip::{ZipWriter, write::SimpleFileOptions};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn install_update_remove_and_restore_preserve_user_choices() -> TestResult {
    let path = Path::new("program.EXM");
    let mut doc = Document::new_at_path(DocumentId::new(1), path.into());
    let mut plain = doc.clone();
    plain.set_language(LanguageId::PlainText);
    let mut def = LanguageDefinition {
        name: "Example".into(),
        extensions: vec!["exm".into(), "rs".into()],
        line_comment: Some("--".into()),
        brackets: Some(BracketStyle::Simple),
        symbols: false,
    };
    let pack = Pack::describe("example", Some(&def))?;
    assert_eq!(LanguageId::from_path(path), LanguageId::PlainText);
    pack.activate();
    assert!(doc.refresh_pack_language());
    assert!(!plain.refresh_pack_language());
    assert_eq!(plain.language(), LanguageId::PlainText);
    assert_eq!(doc.language(), LanguageId::Pack(pack));
    assert_eq!(LanguageId::from_path(Path::new("lib.rs")), LanguageId::Rust);
    assert_eq!(LanguageId::from_vscode_id("Example"), Some(doc.language()));
    assert_eq!(doc.language().syntax_key(), "example");
    assert_eq!(doc.language().display_name(), "Example");
    assert_eq!(LanguageId::Cmake.next(), doc.language());
    assert_eq!(doc.language().next(), LanguageId::PlainText);
    let edit = toggle_line_comment("call()", 0, 0, doc.language()).ok_or("no line comment")?;
    assert_eq!(edit.text, "-- call()");
    let mut cache = BracketDepthCache::for_language(doc.language()).ok_or("no bracket rules")?;
    let text = Rope::from("call(\"[\") -- }");
    let mut tokens = Vec::new();
    cache.brackets_in(&text, 0..text.len(), &mut tokens);
    assert_eq!(tokens.len(), 2);

    check_overlapping_extensions(pack, &def, path)?;

    let dir = tempfile::tempdir()?;
    let store = UnsavedStore::new(dir.path().into());
    let slot = SlotId::generate();
    let mut note = Document::new_untitled(DocumentId::new(2), 1, doc.language());
    note.sync_content("work in progress");
    store.write_slot(
        &slot,
        None,
        &[
            BufferBackup::of(&doc, "d0".into(), true),
            BufferBackup::of(&plain, "d1".into(), true),
            BufferBackup::of(&note, "d2".into(), true),
        ],
    )?;
    def.name = "Renamed".into();
    def.extensions = vec!["other".into()];
    let update = Pack::describe("example", Some(&def))?;
    update.activate();
    assert!(doc.refresh_pack_language());
    assert_eq!(doc.language(), LanguageId::PlainText);
    assert_eq!(
        LanguageId::from_path(Path::new("x.other")),
        LanguageId::Pack(update)
    );
    Pack::deactivate("example");
    let mut backups = store.read_slot(&slot)?;
    let mut restored = backups
        .pop()
        .ok_or("missing backup")?
        .into_document(DocumentId::new(3))
        .document;
    assert_eq!(restored.language(), LanguageId::PlainText);
    let mut explicit = backups
        .pop()
        .ok_or("missing override")?
        .into_document(DocumentId::new(4))
        .document;
    let mut automatic = backups
        .pop()
        .ok_or("missing automatic")?
        .into_document(DocumentId::new(5))
        .document;
    update.activate();
    assert!(!automatic.refresh_pack_language());
    pack.activate();
    assert!(automatic.refresh_pack_language());
    assert!(!explicit.refresh_pack_language());
    assert_eq!(explicit.language(), LanguageId::PlainText);
    update.activate();
    assert!(restored.refresh_pack_language());
    assert_eq!(restored.language(), LanguageId::Pack(update));
    Pack::deactivate("example");
    assert!(restored.refresh_pack_language());
    assert_eq!(restored.language(), LanguageId::PlainText);
    assert_eq!(restored.text(), "work in progress");
    Ok(())
}

fn check_overlapping_extensions(
    pack: &'static Pack,
    def: &LanguageDefinition,
    path: &Path,
) -> TestResult {
    assert!(!pack.affects_symbols());
    let competing = Pack::describe(
        "secondary",
        Some(&LanguageDefinition {
            symbols: true,
            ..def.clone()
        }),
    )?;
    competing.activate();
    assert!(pack.affects_symbols());
    assert_eq!(LanguageId::from_path(path), LanguageId::Pack(pack));
    Pack::deactivate("example");
    assert_eq!(LanguageId::from_path(path), LanguageId::Pack(competing));
    pack.activate();
    Pack::deactivate("secondary");
    Ok(())
}

#[test]
fn signed_metadata_must_match_archive_and_identity() -> TestResult {
    let metadata = serde_json::json!({"name":"Other", "extensions":["oth"], "line_comment":"#"});
    let definition = serde_json::from_value(metadata.clone())?;
    let pack = Pack::describe("other", Some(&definition))?;
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    zip.start_file("manifest.json", options)?;
    serde_json::to_writer(
        &mut zip,
        &serde_json::json!({
            "schema":1,"id":"other","version":"1.0.0","language":metadata
        }),
    )?;
    zip.start_file("other.wasm", options)?;
    zip.write_all(b"\0asm\x01\0\0\0")?;
    zip.start_file("other.highlights.scm", options)?;
    zip.write_all(b"(identifier) @variable")?;
    let bytes = zip.finish()?.into_inner();
    let mut wrong = definition;
    wrong.line_comment = Some("//".into());
    let mismatch = Pack::describe("other", Some(&wrong))?;
    assert!(LanguageAddon::from_release(mismatch.spec(), bytes.clone(), "1.0.0").is_err());
    let package = LanguageAddon::from_release(pack.spec(), bytes, "1.0.0")?;
    let directory = tempfile::tempdir()?;
    package.save(pack.spec(), directory.path())?;
    std::fs::write(directory.path().join("bad.zip"), b"broken")?;
    assert_eq!(Pack::discover(directory.path())?, [pack]);
    for id in ["../other", "rs", "text", "tsx", "go", "c++", "a.b"] {
        assert!(Pack::describe(id, None).is_err(), "{id}");
    }
    Ok(())
}
