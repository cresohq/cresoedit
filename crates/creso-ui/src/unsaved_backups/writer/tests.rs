use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use creso_core::{BufferBackup, Document, DocumentId, LanguageId, SlotId, UnsavedStore};

use super::{Adopted, Job, Writer};

type TestResult = Result<(), Box<dyn Error>>;

fn buffer(name: &str, text: &str) -> BufferBackup {
    let mut doc = Document::new_untitled_named(DocumentId::new(1), name, LanguageId::PlainText);
    doc.sync_content(text);
    BufferBackup::of(&doc, String::from("d1"), true)
}

fn sync(slot: &SlotId, project: Option<&Path>, buffers: Vec<BufferBackup>) -> Job {
    Job::Sync {
        slot: slot.clone(),
        project: project.map(Path::to_path_buf),
        buffers,
        remove: Vec::new(),
    }
}

fn adopt(writer: &mut Writer, project: Option<&Path>) -> Result<Adopted, Box<dyn Error>> {
    let (reply, answer) = async_channel::bounded(1);
    writer.handle(Job::Adopt {
        project: project.map(Path::to_path_buf),
        reply,
    });
    Ok(answer.try_recv()?)
}

fn texts(adopted: &Adopted) -> Vec<&str> {
    adopted.buffers.iter().map(|b| b.text.as_str()).collect()
}

#[test]
fn open_windows_keep_their_slots_until_released() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = UnsavedStore::new(dir.path().join("unsaved"));
    let project = PathBuf::from("/work/app");
    let mut writer = Writer::open(store, SystemTime::now());
    let slot = SlotId::generate();
    writer.handle(sync(&slot, Some(&project), vec![buffer("Untitled-1", "a")]));

    assert!(
        adopt(&mut writer, Some(&project))?.slots.is_empty(),
        "owned"
    );
    writer.handle(Job::Release(slot.clone()));
    assert!(adopt(&mut writer, None)?.slots.is_empty(), "other project");
    let adopted = adopt(&mut writer, Some(&project))?;
    assert_eq!(adopted.slots, vec![slot]);
    assert_eq!(texts(&adopted), ["a"]);
    assert!(
        adopt(&mut writer, Some(&project))?.slots.is_empty(),
        "an adopted slot is owned by the window that took it"
    );
    Ok(())
}

#[test]
fn a_new_start_adopts_slots_left_by_the_last_run() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("unsaved");
    let first = SlotId::generate();
    let second = SlotId::generate();
    let mut last_run = Writer::open(UnsavedStore::new(root.clone()), SystemTime::now());
    last_run.handle(sync(&first, None, vec![buffer("Untitled-1", "one")]));
    last_run.handle(sync(&second, None, vec![buffer("Untitled-2", "two")]));

    let mut writer = Writer::open(UnsavedStore::new(root), SystemTime::now());
    let adopted = adopt(&mut writer, None)?;
    assert_eq!(adopted.slots.len(), 2);
    assert_eq!(texts(&adopted), ["one", "two"]);
    Ok(())
}

#[test]
fn adopted_slots_are_removed_after_the_next_backup() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("unsaved");
    let old = SlotId::generate();
    let mut last_run = Writer::open(UnsavedStore::new(root.clone()), SystemTime::now());
    last_run.handle(sync(&old, None, vec![buffer("Untitled-1", "one")]));

    let mut writer = Writer::open(UnsavedStore::new(root.clone()), SystemTime::now());
    let adopted = adopt(&mut writer, None)?;
    let slot = SlotId::generate();
    writer.handle(Job::Sync {
        slot: slot.clone(),
        project: None,
        buffers: vec![buffer("Untitled-1", "one")],
        remove: adopted.slots,
    });
    assert!(!root.join(old.as_str()).exists());
    assert!(root.join(slot.as_str()).exists());

    writer.handle(Job::Release(slot));
    assert_eq!(texts(&adopt(&mut writer, None)?), ["one"]);
    Ok(())
}

#[test]
fn flush_replies_after_earlier_jobs() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut writer = Writer::open(
        UnsavedStore::new(dir.path().join("unsaved")),
        SystemTime::now(),
    );
    let (reply, answer) = async_channel::bounded(1);
    writer.handle(Job::Flush(reply));
    answer.try_recv()?;
    Ok(())
}

#[test]
fn a_failed_write_rewrites_every_text_and_keeps_adopted_slots() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("unsaved");
    let old = SlotId::generate();
    let mut last_run = Writer::open(UnsavedStore::new(root.clone()), SystemTime::now());
    last_run.handle(sync(&old, None, vec![buffer("Untitled-1", "one")]));

    let mut writer = Writer::open(UnsavedStore::new(root.clone()), SystemTime::now());
    let adopted = adopt(&mut writer, None)?;
    let slot = SlotId::generate();
    writer.handle(sync(&slot, None, vec![buffer("Untitled-1", "first")]));
    // The store folder turns into a file: the next write fails.
    std::fs::remove_dir_all(&root)?;
    std::fs::write(&root, "")?;
    writer.handle(Job::Sync {
        slot: slot.clone(),
        project: None,
        buffers: vec![buffer("Untitled-1", "second")],
        remove: adopted.slots,
    });
    std::fs::remove_file(&root)?;

    let mut unchanged = buffer("Untitled-1", "third");
    unchanged.text_changed = false;
    writer.handle(sync(&slot, None, vec![unchanged]));
    let text = std::fs::read_to_string(root.join(slot.as_str()).join("d1.txt"))?;
    assert_eq!(text, "third", "the write after a failure rewrites the text");
    assert!(!root.join(old.as_str()).exists());
    Ok(())
}

fn has_unowned(writer: &mut Writer, project: Option<&Path>) -> Result<bool, Box<dyn Error>> {
    let (reply, answer) = async_channel::bounded(1);
    writer.handle(Job::HasUnowned {
        project: project.map(Path::to_path_buf),
        reply,
    });
    Ok(answer.try_recv()?)
}

#[test]
fn unowned_slots_are_reported_without_being_adopted() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("unsaved");
    let mut last_run = Writer::open(UnsavedStore::new(root.clone()), SystemTime::now());
    last_run.handle(sync(
        &SlotId::generate(),
        None,
        vec![buffer("Untitled-1", "one")],
    ));

    let mut writer = Writer::open(UnsavedStore::new(root), SystemTime::now());
    assert!(!has_unowned(&mut writer, Some(Path::new("/work/app")))?);
    assert!(has_unowned(&mut writer, None)?);
    assert!(has_unowned(&mut writer, None)?, "asking takes nothing over");
    assert_eq!(adopt(&mut writer, None)?.slots.len(), 1);
    assert!(
        !has_unowned(&mut writer, None)?,
        "the adopting window owns it"
    );
    Ok(())
}
