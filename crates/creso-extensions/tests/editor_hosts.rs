//! File recovery, text buffers and large messages of custom editors
//! (`tests/support/fake_lines.rs`). Every scenario runs twice: with the host of the app and with
//! the SDK's test host, so extensions are tested against the behavior they meet in the app.
#![cfg(unix)]

#[path = "support/extraction.rs"]
mod extraction;

use std::error::Error;
use std::fs;
use std::sync::Arc;

use creso_core::Rope;
use creso_extension_api::editors::{Cell, Effect, Input, Layout, Selection, Transaction};
use creso_extension_api::testing::{self, TestDocument, TestEditors, TestError, TestRecovery};
use creso_extensions::ExtensionError;
use creso_extensions::editors::{
    EditorContribution, ExtensionEditors, OpenDocument, Recovery, Surface, TextDelta, TextSync,
    validate_transaction,
};
use creso_extensions::session::{SessionProgram, SessionRegistry};

const PROGRAM: &str = env!("CARGO_BIN_EXE_creso-fake-lines-extension");

type Failure = Box<dyn Error>;
type TestResult = Result<(), Failure>;

/// What the scenarios need from a host.
trait Host {
    type Document: Document;
    fn open(&self, path: &str) -> Result<(Self::Document, Layout), Failure>;
    fn open_text(&self) -> Result<Self::Document, Failure>;
    fn reopen(
        &self,
        path: &str,
        recovery: &<Self::Document as Document>::Recovery,
    ) -> Result<(Self::Document, Layout), Failure>;
    fn kill(&self);
}

/// What the scenarios need from an open file.
trait Document {
    type Recovery;
    fn recovery(&self) -> Result<Self::Recovery, Failure>;
    fn input(&self, input: Input, row: u64) -> Result<Effect, Failure>;
    fn lines(&self) -> Result<Vec<String>, Failure>;
    fn cell_text(&self, row: u64) -> Result<String, Failure>;
    /// `Ok(false)` when the host refuses because the file is not the one the edits belong to.
    fn save(&self, path: Option<&str>) -> Result<bool, Failure>;
    fn set_text(&self, revision: u64, text: &str) -> Result<Effect, Failure>;
    /// Applies a proposed edit to `text` (version `revision`) and sends it back.
    fn accept(
        &self,
        transaction: Transaction,
        revision: u64,
        text: &mut String,
    ) -> Result<Effect, Failure>;
    fn move_view(&self, selection: Selection, top: u64) -> Result<(Effect, u64), Failure>;
}

const fn row(row: u64) -> Selection {
    Selection::new(Cell { row, column: 0 })
}

fn set(text: &str) -> Input {
    Input::submit("set", text, false)
}

struct App {
    registry: Arc<SessionRegistry>,
    editors: ExtensionEditors,
}

impl App {
    fn new() -> Result<Self, Failure> {
        extraction::isolate()?;
        let registry = Arc::new(SessionRegistry::default());
        let editor = |id: &str, text_buffer| EditorContribution {
            id: id.into(),
            title: "Lines".into(),
            extensions: vec!["txt".into()],
            binary: false,
            text_buffer,
            default: true,
            surface: Surface::Grid,
        };
        let editors = ExtensionEditors::new(
            5,
            "test.lines",
            SessionProgram::from_binary(fs::read(PROGRAM)?),
            &[editor("lines", false), editor("text", true)],
            Arc::clone(&registry),
        )
        .with_recovery(true);
        Ok(Self { registry, editors })
    }
}

impl Host for App {
    type Document = OpenDocument;
    fn open(&self, path: &str) -> Result<(OpenDocument, Layout), Failure> {
        Ok(self.editors.open("lines", path)?)
    }
    fn open_text(&self) -> Result<OpenDocument, Failure> {
        Ok(self.editors.open("text", "unsaved.txt")?.0)
    }
    fn reopen(&self, path: &str, recovery: &Recovery) -> Result<(OpenDocument, Layout), Failure> {
        Ok(self.editors.reopen("lines", path, Some(recovery))?)
    }
    fn kill(&self) {
        self.registry.stop_extension("test.lines");
    }
}

impl Document for OpenDocument {
    type Recovery = Recovery;
    fn recovery(&self) -> Result<Recovery, Failure> {
        Ok(Self::recovery(self).ok_or("no recovery")?)
    }
    fn input(&self, input: Input, at: u64) -> Result<Effect, Failure> {
        Ok(Self::input(self, input, row(at), 10)?)
    }
    fn lines(&self) -> Result<Vec<String>, Failure> {
        let rows = self.rows(0, 100)?.rows.into_iter();
        Ok(rows
            .flat_map(|row| row.cells)
            .map(|cell| cell.text)
            .collect())
    }
    fn cell_text(&self, row: u64) -> Result<String, Failure> {
        Ok(Self::cell_text(self, Cell { row, column: 0 })?)
    }
    fn save(&self, path: Option<&str>) -> Result<bool, Failure> {
        match Self::save(self, path) {
            Ok(_) => Ok(true),
            Err(ExtensionError::Conflict) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
    fn set_text(&self, revision: u64, text: &str) -> Result<Effect, Failure> {
        Ok(self.sync_text(revision, &TextSync::Snapshot(Rope::from(text)))?)
    }
    fn accept(
        &self,
        transaction: Transaction,
        revision: u64,
        text: &mut String,
    ) -> Result<Effect, Failure> {
        let mut rope = Rope::from(text.as_str());
        validate_transaction(&transaction, revision, &rope)?;
        let stale = validate_transaction(&transaction, revision + 1, &rope);
        assert!(stale.is_err());
        let mut changes = Vec::new();
        for edit in transaction.edits.into_iter().rev() {
            rope.remove(edit.range.clone());
            rope.insert(edit.range.start, &edit.text);
            changes.push(TextDelta {
                new_end: edit.range.start + edit.text.len(),
                range: edit.range,
                after: rope.clone(),
            });
        }
        *text = rope.to_string();
        Ok(self.sync_text(revision + 1, &TextSync::Changes(changes))?)
    }
    fn move_view(&self, selection: Selection, top: u64) -> Result<(Effect, u64), Failure> {
        Ok(self.resume_view(&self.capture_view(selection, top)?)?)
    }
}

struct Sdk {
    files: TestEditors,
    text: TestEditors,
}

impl Sdk {
    fn new() -> Self {
        Self {
            files: TestEditors::new(PROGRAM).with_recovery(),
            text: TestEditors::new(PROGRAM).with_text_buffer(),
        }
    }
}

impl Host for Sdk {
    type Document = TestDocument;
    fn open(&self, path: &str) -> Result<(TestDocument, Layout), Failure> {
        Ok(self.files.open("lines", path)?)
    }
    fn open_text(&self) -> Result<TestDocument, Failure> {
        Ok(self.text.open("text", "unsaved.txt")?.0)
    }
    fn reopen(
        &self,
        path: &str,
        recovery: &TestRecovery,
    ) -> Result<(TestDocument, Layout), Failure> {
        Ok(self.files.reopen("lines", path, recovery)?)
    }
    fn kill(&self) {
        self.files.kill();
    }
}

impl Document for TestDocument {
    type Recovery = TestRecovery;
    fn recovery(&self) -> Result<TestRecovery, Failure> {
        Ok(Self::recovery(self).ok_or("no recovery")?)
    }
    fn input(&self, input: Input, at: u64) -> Result<Effect, Failure> {
        Ok(Self::input(self, input, row(at), 10)?)
    }
    fn lines(&self) -> Result<Vec<String>, Failure> {
        let rows = self.rows(0, 100)?.rows.into_iter();
        Ok(rows
            .flat_map(|row| row.cells)
            .map(|cell| cell.text)
            .collect())
    }
    fn cell_text(&self, row: u64) -> Result<String, Failure> {
        Ok(Self::cell_text(self, Cell { row, column: 0 })?)
    }
    fn save(&self, path: Option<&str>) -> Result<bool, Failure> {
        match Self::save(self, path) {
            Ok(_) => Ok(true),
            Err(TestError::Conflict) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
    fn set_text(&self, revision: u64, text: &str) -> Result<Effect, Failure> {
        Ok(Self::set_text(self, revision, text)?)
    }
    fn accept(
        &self,
        transaction: Transaction,
        revision: u64,
        text: &mut String,
    ) -> Result<Effect, Failure> {
        assert!(testing::validate_transaction(&transaction, revision + 1, text).is_err());
        let edits = testing::apply(&transaction, revision, text)?;
        Ok(self.change_text(revision + 1, edits)?)
    }
    fn move_view(&self, selection: Selection, top: u64) -> Result<(Effect, u64), Failure> {
        Ok(self.resume_view(&self.capture_view(selection, top)?)?)
    }
}

/// Edits and undo history come back after the process ended, also across a save, in more steps
/// than one request holds.
fn restores_edits_across_a_save(host: &impl Host) -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("notes.txt");
    let path = path.to_str().ok_or("path")?;
    fs::write(path, "one\ntwo\n")?;
    let (document, layout) = host.open(path)?;
    assert!(!layout.dirty);
    let recovery = document.recovery()?;
    document.input(set("first"), 0)?;
    assert!(document.save(None)?);
    for index in 0..300 {
        document.input(set(&format!("second {index}")), 1)?;
    }
    host.kill();
    assert!(document.input(set("lost"), 1).is_err());

    let (document, layout) = host.reopen(path, &recovery)?;
    assert!(layout.dirty);
    assert_eq!(document.lines()?, ["first", "second 299"]);
    assert_eq!(
        fs::read_to_string(path)?,
        "first\ntwo\n",
        "restoring writes nothing"
    );
    for _ in 0..299 {
        document.input(Input::Undo, 0)?;
    }
    assert_eq!(document.input(Input::Undo, 0)?.dirty, Some(false));
    assert_eq!(document.input(Input::Undo, 0)?.dirty, Some(true));
    assert_eq!(document.lines()?, ["one", "two"]);
    assert!(document.save(None)?);
    assert_eq!(fs::read_to_string(path)?, "one\ntwo\n");
    Ok(())
}

/// Restored edits never overwrite a file another program put in place, and are refused when the
/// bytes they apply to are gone.
fn keeps_a_foreign_file(host: &impl Host) -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("notes.txt");
    let path = path.to_str().ok_or("path")?;
    fs::write(path, "one\n")?;
    let (document, _) = host.open(path)?;
    document.input(set("mine"), 0)?;
    let recovery = document.recovery()?;
    host.kill();
    let moved = dir.path().join("moved.txt");
    fs::rename(path, &moved)?;
    fs::write(path, "theirs\n")?;

    let (document, _) = host.reopen(path, &recovery)?;
    assert!(!document.save(None)?);
    assert!(!document.save(Some(path))?);
    assert_eq!(fs::read_to_string(path)?, "theirs\n");
    let copy = dir.path().join("copy.txt");
    let copy = copy.to_str().ok_or("path")?;
    assert!(document.save(Some(copy))?);
    assert_eq!(fs::read_to_string(copy)?, "mine\n");

    document.input(set("later"), 0)?;
    host.kill();
    fs::write(moved, "rewritten in place\n")?;
    assert!(host.reopen(copy, &recovery).is_err());
    Ok(())
}

/// The host owns the text: edits are proposals, and text, replies and inputs may be larger than
/// one message.
fn mirrors_the_hosts_text(host: &impl Host) -> TestResult {
    let document = host.open_text()?;
    let mut text = String::from("München\nBonn\n");
    document.set_text(7, &text)?;
    let effect = document.input(set("Köln"), 0)?;
    assert_eq!(document.lines()?, ["München", "Bonn"], "only proposed");
    let transaction = effect.transaction.ok_or("no transaction")?;
    document.accept(transaction, 7, &mut text)?;
    assert_eq!(text, "Köln\nBonn\n");
    assert_eq!(document.lines()?, ["Köln", "Bonn"]);
    assert!(document.save(None).is_err(), "the host saves text");

    let (effect, top) = document.move_view(row(1), 3)?;
    assert_eq!((effect.selection, top), (Some(row(1)), 3));

    // One input whose JSON is larger than a message, and a reply just as large. Characters of
    // several bytes and escapes fall on the borders between parts.
    let long = "ä\u{b}".repeat(300 * 1024);
    let effect = document.input(set(&long), 1)?;
    let transaction = effect.transaction.ok_or("no transaction")?;
    document.accept(transaction, 8, &mut text)?;
    assert_eq!(document.cell_text(1)?, long);
    document.set_text(10, &text)?;
    assert_eq!(document.cell_text(1)?, long);
    let copied = document.input(Input::Copy, 1)?.clipboard;
    assert_eq!(copied.as_deref(), Some(long.as_str()));
    Ok(())
}

/// A reply over the limit and an input that recovery could not replay fail. The document works on.
fn refuses_oversized_messages(host: &impl Host) -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("notes.txt");
    let path = path.to_str().ok_or("path")?;
    fs::write(path, "one\n")?;
    let (document, _) = host.open(path)?;
    assert!(document.input(Input::command("huge"), 0).is_err());
    let escaped = "\u{b}".repeat(1024 * 1024);
    assert!(document.input(set(&escaped), 0).is_err());
    assert_eq!(document.lines()?, ["one"]);
    document.input(set("two"), 0)?;
    let recovery = document.recovery()?;
    host.kill();
    let (document, _) = host.reopen(path, &recovery)?;
    assert_eq!(document.lines()?, ["two"]);
    Ok(())
}

#[test]
fn the_app_refuses_oversized_messages() -> TestResult {
    refuses_oversized_messages(&App::new()?)
}

#[test]
fn the_test_host_refuses_oversized_messages() -> TestResult {
    refuses_oversized_messages(&Sdk::new())
}

#[test]
fn the_app_restores_edits_across_a_save() -> TestResult {
    restores_edits_across_a_save(&App::new()?)
}

#[test]
fn the_test_host_restores_edits_across_a_save() -> TestResult {
    restores_edits_across_a_save(&Sdk::new())
}

#[test]
fn the_app_keeps_a_foreign_file() -> TestResult {
    keeps_a_foreign_file(&App::new()?)
}

#[test]
fn the_test_host_keeps_a_foreign_file() -> TestResult {
    keeps_a_foreign_file(&Sdk::new())
}

#[test]
fn the_app_mirrors_the_hosts_text() -> TestResult {
    mirrors_the_hosts_text(&App::new()?)
}

#[test]
fn the_test_host_mirrors_the_hosts_text() -> TestResult {
    mirrors_the_hosts_text(&Sdk::new())
}
