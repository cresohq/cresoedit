use std::sync::atomic::AtomicBool;

use super::{PAGE, PAGE_SIZE, TestResult, pattern, write_file};

use crate::hex::{HexBuffer, SearchQuery, find};

fn query(needle: &[u8]) -> SearchQuery {
    SearchQuery {
        needle: needle.to_vec(),
        ignore_ascii_case: false,
    }
}

#[test]
fn finds_matches_across_page_and_chunk_boundaries() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut bytes = vec![0_u8; 2 * 1024 * 1024 + 100];
    let marker = b"NEEDLE";
    let at_page = PAGE - 3;
    let at_chunk = 1024 * 1024 - 2;
    for at in [at_page, at_chunk] {
        if let Some(slot) = bytes.get_mut(at..at + marker.len()) {
            slot.copy_from_slice(marker);
        }
    }
    let path = write_file(dir.path(), "big.bin", &bytes)?;
    let snapshot = HexBuffer::open(&path)?.snapshot();
    let cancel = AtomicBool::new(false);
    let q = query(marker);
    assert_eq!(
        find(&snapshot, &q, 0, true, true, &cancel)?,
        Some(at_page as u64)
    );
    let after = at_page as u64;
    assert_eq!(
        find(&snapshot, &q, after, true, false, &cancel)?,
        Some(at_chunk as u64)
    );
    // Wraps around to the first match.
    assert_eq!(
        find(&snapshot, &q, at_chunk as u64, true, false, &cancel)?,
        Some(after)
    );
    // Backward from the end finds the last one, then the earlier one, then wraps.
    let end = snapshot.len();
    assert_eq!(
        find(&snapshot, &q, end, false, false, &cancel)?,
        Some(at_chunk as u64)
    );
    assert_eq!(
        find(&snapshot, &q, at_chunk as u64, false, false, &cancel)?,
        Some(after)
    );
    assert_eq!(
        find(&snapshot, &q, after, false, false, &cancel)?,
        Some(at_chunk as u64)
    );
    Ok(())
}

#[test]
fn finds_edited_bytes_and_text_without_case() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "a.bin", &pattern(3 * PAGE))?;
    let mut buffer = HexBuffer::open(&path)?;
    // Inserted bytes straddle a page boundary of the file.
    buffer.insert(PAGE_SIZE - 2, b"MiXeD");
    let snapshot = buffer.snapshot();
    let cancel = AtomicBool::new(false);
    let exact = query(b"MiXeD");
    assert_eq!(
        find(&snapshot, &exact, 0, true, true, &cancel)?,
        Some(PAGE_SIZE - 2)
    );
    assert_eq!(
        find(&snapshot, &query(b"mixed"), 0, true, true, &cancel)?,
        None
    );
    let loose = SearchQuery {
        needle: b"mixed".to_vec(),
        ignore_ascii_case: true,
    };
    assert_eq!(
        find(&snapshot, &loose, 0, true, true, &cancel)?,
        Some(PAGE_SIZE - 2)
    );
    Ok(())
}

#[test]
fn empty_short_and_cancelled_searches_find_nothing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = write_file(dir.path(), "a.bin", b"abcabc")?;
    let snapshot = HexBuffer::open(&path)?.snapshot();
    let cancel = AtomicBool::new(false);
    assert_eq!(find(&snapshot, &query(b""), 0, true, true, &cancel)?, None);
    assert_eq!(
        find(&snapshot, &query(b"abcabcabc"), 0, true, true, &cancel)?,
        None
    );
    assert_eq!(
        find(&snapshot, &query(b"abc"), 0, true, false, &cancel)?,
        Some(3)
    );
    assert_eq!(
        find(&snapshot, &query(b"abc"), 3, true, false, &cancel)?,
        Some(0)
    );
    assert_eq!(
        find(&snapshot, &query(b"c"), 6, true, true, &cancel)?,
        Some(2)
    );
    let cancelled = AtomicBool::new(true);
    assert_eq!(
        find(&snapshot, &query(b"abc"), 0, true, true, &cancelled)?,
        None
    );
    Ok(())
}
