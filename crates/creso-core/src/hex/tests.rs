mod format;
mod model;
mod search;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{
    Change, FileSource, HexBuffer, HexError, HexSaveTarget, PAGE_SIZE, PageCache, PageKey, save,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Deterministic bytes covering every value, including NULs and invalid UTF-8.
/// [`PAGE_SIZE`] as a length of test data.
pub(super) const PAGE: usize = 64 * 1024;

#[test]
fn the_test_page_matches_the_page_size() {
    assert_eq!(u64::try_from(PAGE).ok(), Some(PAGE_SIZE));
}

pub(super) fn pattern(len: usize) -> Vec<u8> {
    (0..len)
        .map(|index| u8::try_from((index * 7 + index / 251) % 256).unwrap_or(0))
        .collect()
}

pub(super) fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, std::io::Error> {
    let path = dir.join(name);
    fs::write(&path, bytes)?;
    Ok(path)
}

/// All bytes of `buffer`, read through a snapshot.
pub(super) fn contents(buffer: &HexBuffer) -> Result<Vec<u8>, HexError> {
    let snapshot = buffer.snapshot();
    let mut out = vec![0; usize::try_from(snapshot.len()).unwrap_or(0)];
    snapshot.read(0, &mut out)?;
    Ok(out)
}

/// Loads every page `read_cached` asks for, then returns the bytes.
fn read_through_cache(
    buffer: &HexBuffer,
    cache: &mut PageCache,
    offset: u64,
    len: u64,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    for _ in 0..8 {
        match buffer.read_cached(offset, len, cache) {
            Ok(bytes) => return Ok(bytes),
            Err(missing) => {
                for page in missing {
                    let data = page.source.read_page(page.page)?;
                    cache.insert(page.key(), data);
                }
            }
        }
    }
    Err("pages never became available".into())
}

#[test]
fn an_empty_file_opens_edits_and_saves() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "empty.bin", &[])?;
    let mut buffer = HexBuffer::open(&path)?;
    assert_eq!(buffer.len(), 0);
    assert!(!buffer.is_dirty());
    assert!(
        buffer
            .read_cached(0, 16, &PageCache::default())
            .is_ok_and(|bytes| bytes.is_empty())
    );
    assert_eq!(buffer.delete(0, 1), None);
    assert_eq!(
        buffer.overwrite(0, &[0x00, 0xFF]),
        Some(Change { offset: 0, len: 2 })
    );
    assert!(buffer.is_dirty());
    let saved = save(
        &buffer.snapshot(),
        buffer.source(),
        &HexSaveTarget::InPlace { overwrite: false },
    )?;
    assert!(buffer.mark_saved(saved.source));
    assert!(!buffer.is_dirty());
    assert_eq!(fs::read(&path)?, [0x00, 0xFF]);
    Ok(())
}

#[test]
fn saving_writes_untouched_bytes_exactly() -> TestResult {
    let dir = tempfile::tempdir()?;
    // NULs, a lone continuation byte, an invalid sequence, CRLF, and a BOM-like start.
    let mut original = vec![0xEF, 0xBB, 0xBF, 0x00, 0x80, 0xC3, 0x28, b'\r', b'\n', 0xFF];
    original.extend(pattern(3 * PAGE + 5));
    let path = write_file(dir.path(), "data.bin", &original)?;
    let mut buffer = HexBuffer::open(&path)?;
    buffer.overwrite(4, &[0x7F]);
    let saved = save(
        &buffer.snapshot(),
        buffer.source(),
        &HexSaveTarget::InPlace { overwrite: false },
    )?;
    assert!(buffer.mark_saved(saved.source));
    let mut expected = original;
    if let Some(byte) = expected.get_mut(4) {
        *byte = 0x7F;
    }
    assert_eq!(fs::read(&path)?, expected);
    // Reopening shows the same bytes.
    assert_eq!(contents(&HexBuffer::open(&path)?)?, expected);
    Ok(())
}

#[test]
fn inserts_and_deletes_across_pages_keep_offsets_undo_and_save() -> TestResult {
    let dir = tempfile::tempdir()?;
    let original = pattern(3 * PAGE + 9);
    let path = write_file(dir.path(), "pages.bin", &original)?;
    let mut buffer = HexBuffer::open(&path)?;
    let mut model = original.clone();
    let page = PAGE;

    buffer.insert(PAGE_SIZE - 1, b"ABC");
    model.splice(page - 1..page - 1, *b"ABC");
    buffer.delete(2 * PAGE_SIZE - 4, 10);
    model.drain(2 * page - 4..2 * page + 6);
    buffer.overwrite(3 * PAGE_SIZE - 2, &[1, 2, 3, 4]);
    model.splice(3 * page - 2..3 * page + 2, [1, 2, 3, 4]);
    assert_eq!(buffer.len(), model.len() as u64);

    let mut cache = PageCache::default();
    let around = read_through_cache(&buffer, &mut cache, PAGE_SIZE - 8, 32)?;
    assert_eq!(around, model.get(page - 8..page + 24).unwrap_or_default());
    let seam = read_through_cache(&buffer, &mut cache, 2 * PAGE_SIZE - 20, 64)?;
    assert_eq!(
        seam,
        model.get(2 * page - 20..2 * page + 44).unwrap_or_default()
    );

    let saved = save(
        &buffer.snapshot(),
        buffer.source(),
        &HexSaveTarget::InPlace { overwrite: false },
    )?;
    assert!(buffer.mark_saved(saved.source));
    assert_eq!(fs::read(&path)?, model);

    // The history survives the save (the old file was replaced, not rewritten).
    while buffer.undo().is_some() {}
    assert_eq!(contents(&buffer)?, original);
    assert!(buffer.is_dirty());
    while buffer.redo().is_some() {}
    assert_eq!(contents(&buffer)?, model);
    assert!(!buffer.is_dirty());
    Ok(())
}

#[test]
fn dirty_state_follows_undo_redo_and_save() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "a.bin", b"hello")?;
    let mut buffer = HexBuffer::open(&path)?;
    buffer.overwrite(0, b"J");
    assert!(buffer.is_dirty());
    buffer.undo();
    assert!(!buffer.is_dirty());
    buffer.redo();
    assert!(buffer.is_dirty());
    let saved = save(
        &buffer.snapshot(),
        buffer.source(),
        &HexSaveTarget::InPlace { overwrite: false },
    )?;
    assert!(buffer.mark_saved(saved.source));
    assert!(!buffer.is_dirty());
    buffer.undo();
    assert!(buffer.is_dirty());
    assert_eq!(contents(&buffer)?, b"hello");
    Ok(())
}

#[test]
fn the_second_hex_digit_joins_the_first_in_one_undo_step() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "a.bin", &[0x12, 0x34])?;
    let mut buffer = HexBuffer::open(&path)?;
    buffer.overwrite(0, &[0xA2]);
    buffer.amend_byte(0, 0xAB);
    assert_eq!(contents(&buffer)?, [0xAB, 0x34]);
    buffer.undo();
    assert_eq!(contents(&buffer)?, [0x12, 0x34]);
    // A replayed save between digits keeps them in separate undo steps.
    buffer.overwrite(0, &[0xA2]);
    buffer.note_save_boundary();
    buffer.amend_byte(0, 0xAB);
    buffer.undo();
    assert_eq!(contents(&buffer)?, [0xA2, 0x34]);
    assert!(!buffer.is_dirty());
    buffer.undo();
    assert!(!buffer.can_undo());
    // An inserted byte is amended the same way.
    buffer.insert(1, &[0xC0]);
    buffer.amend_byte(1, 0xCD);
    assert_eq!(contents(&buffer)?, [0x12, 0xCD, 0x34]);
    buffer.undo();
    assert_eq!(contents(&buffer)?, [0x12, 0x34]);
    Ok(())
}

#[test]
fn a_changed_file_needs_confirmation_and_keeps_the_edits() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "a.bin", b"original")?;
    let mut buffer = HexBuffer::open(&path)?;
    buffer.overwrite(0, b"O");
    // Another program replaces the file by rename.
    let other = write_file(dir.path(), "other.bin", b"replaced by someone")?;
    fs::rename(&other, &path)?;
    assert!(buffer.source().changed_on_disk());
    let result = save(
        &buffer.snapshot(),
        buffer.source(),
        &HexSaveTarget::InPlace { overwrite: false },
    );
    assert!(matches!(result, Err(HexError::Conflict)));
    assert!(buffer.is_dirty());
    assert_eq!(fs::read(&path)?, b"replaced by someone");
    // Overwriting writes the edited opened version.
    let saved = save(
        &buffer.snapshot(),
        buffer.source(),
        &HexSaveTarget::InPlace { overwrite: true },
    )?;
    assert!(buffer.mark_saved(saved.source));
    assert_eq!(fs::read(&path)?, b"Original");
    Ok(())
}

#[test]
fn a_file_rewritten_in_place_fails_to_save_without_losing_edits() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "a.bin", b"0123456789")?;
    let mut buffer = HexBuffer::open(&path)?;
    buffer.overwrite(0, b"X");
    fs::write(&path, b"something else entirely")?;
    let result = save(
        &buffer.snapshot(),
        buffer.source(),
        &HexSaveTarget::InPlace { overwrite: true },
    );
    assert!(matches!(result, Err(HexError::SourceChanged)), "{result:?}");
    assert!(buffer.is_dirty());
    assert_eq!(fs::read(&path)?, b"something else entirely");
    Ok(())
}

#[test]
fn a_failed_write_keeps_the_buffer_dirty() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "a.bin", b"abc")?;
    let mut buffer = HexBuffer::open(&path)?;
    buffer.overwrite(0, b"z");
    let target = HexSaveTarget::SaveAs(dir.path().join("missing").join("copy.bin"));
    assert!(save(&buffer.snapshot(), buffer.source(), &target).is_err());
    assert!(buffer.is_dirty());
    assert_eq!(contents(&buffer)?, b"zbc");
    Ok(())
}

#[test]
fn save_as_writes_a_copy_and_the_buffer_follows_it() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "a.bin", &[0, 1, 2])?;
    let mut buffer = HexBuffer::open(&path)?;
    buffer.delete(1, 1);
    let copy = dir.path().join("copy.bin");
    let saved = save(
        &buffer.snapshot(),
        buffer.source(),
        &HexSaveTarget::SaveAs(copy.clone()),
    )?;
    assert_eq!(saved.path, copy);
    assert!(buffer.mark_saved(saved.source));
    assert_eq!(buffer.source().path(), copy);
    assert_eq!(fs::read(&copy)?, [0, 2]);
    assert_eq!(fs::read(&path)?, [0, 1, 2]);
    Ok(())
}

#[test]
fn mark_saved_refuses_a_file_of_another_length() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "a.bin", b"abc")?;
    let mut buffer = HexBuffer::open(&path)?;
    buffer.insert(0, b"x");
    let other = FileSource::open(&write_file(dir.path(), "b.bin", b"ab")?)?;
    assert!(!buffer.mark_saved(other));
    assert!(buffer.is_dirty());
    Ok(())
}

#[test]
fn the_page_cache_reports_missing_pages_once_and_drops_the_oldest() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "a.bin", &pattern(2 * PAGE))?;
    let buffer = HexBuffer::open(&path)?;
    let cache = PageCache::default();
    let missing = buffer
        .read_cached(PAGE_SIZE - 4, 8, &cache)
        .err()
        .unwrap_or_default();
    let pages: Vec<u64> = missing.iter().map(|page| page.page).collect();
    assert_eq!(pages, [0, 1]);

    let mut small = PageCache::with_capacity(2);
    let data: Arc<[u8]> = Arc::from(&[1_u8][..]);
    for page in 0..3 {
        small.insert(PageKey { source: 9, page }, data.clone());
    }
    assert_eq!(small.len(), 2);
    assert!(!small.contains(PageKey { source: 9, page: 0 }));
    assert!(small.contains(PageKey { source: 9, page: 2 }));
    Ok(())
}
