//! The buffer against a plain `Vec<u8>` model, over random edits, undo, and redo.

use proptest::prelude::*;

use super::{contents, pattern, write_file};
use crate::hex::{HexBuffer, PageCache};

#[derive(Debug, Clone)]
enum Op {
    Overwrite(usize, Vec<u8>),
    Insert(usize, Vec<u8>),
    Delete(usize, usize),
    Amend(usize, u8),
    Undo,
    Redo,
}

fn op() -> impl Strategy<Value = Op> {
    let bytes = || proptest::collection::vec(any::<u8>(), 1..6);
    prop_oneof![
        (any::<usize>(), bytes()).prop_map(|(at, b)| Op::Overwrite(at, b)),
        (any::<usize>(), bytes()).prop_map(|(at, b)| Op::Insert(at, b)),
        (any::<usize>(), 1..40_usize).prop_map(|(at, n)| Op::Delete(at, n)),
        (any::<usize>(), any::<u8>()).prop_map(|(at, b)| Op::Amend(at, b)),
        Just(Op::Undo),
        Just(Op::Redo),
    ]
}

/// The bytes of a state, and the offset and inserted length of the edit that made it.
type State = (Vec<u8>, Option<(usize, usize)>);

/// The model's states: `history[..=current]` were reached by edits, the rest can be redone.
/// Each state remembers the offset and inserted length of the edit that made it.
struct Model {
    history: Vec<State>,
    current: usize,
}

impl Model {
    fn bytes(&self) -> &[u8] {
        self.history
            .get(self.current)
            .map_or(&[], |(bytes, _)| bytes.as_slice())
    }

    fn last_edit(&self) -> Option<(usize, usize)> {
        self.history.get(self.current).and_then(|(_, edit)| *edit)
    }

    fn push(&mut self, next: Vec<u8>, edit: (usize, usize)) {
        self.history.truncate(self.current + 1);
        self.history.push((next, Some(edit)));
        self.current += 1;
    }

    /// The second hex digit: replaces the last state's bytes, keeping its edit.
    fn amend(&mut self, next: Vec<u8>) {
        self.history.truncate(self.current + 1);
        if let Some((bytes, _)) = self.history.get_mut(self.current) {
            *bytes = next;
        }
    }
}

fn apply(buffer: &mut HexBuffer, model: &mut Model, op: &Op) {
    let len = model.bytes().len();
    let at = |offset: usize| if len == 0 { 0 } else { offset % (len + 1) };
    match op {
        Op::Overwrite(offset, bytes) => {
            let offset = at(*offset);
            if buffer.overwrite(offset as u64, bytes).is_some() {
                let mut next = model.bytes().to_vec();
                let end = (offset + bytes.len()).min(len);
                next.splice(offset..end, bytes.iter().copied());
                model.push(next, (offset, bytes.len()));
            }
        }
        Op::Insert(offset, bytes) => {
            let offset = at(*offset);
            if buffer.insert(offset as u64, bytes).is_some() {
                let mut next = model.bytes().to_vec();
                next.splice(offset..offset, bytes.iter().copied());
                model.push(next, (offset, bytes.len()));
            }
        }
        Op::Delete(offset, count) => {
            let offset = at(*offset);
            if buffer.delete(offset as u64, *count as u64).is_some() {
                let mut next = model.bytes().to_vec();
                next.drain(offset..(offset + count).min(len));
                model.push(next, (offset, 0));
            }
        }
        Op::Amend(offset, byte) => {
            if len == 0 {
                return;
            }
            let offset = offset % len;
            buffer.amend_byte(offset as u64, *byte);
            let mut next = model.bytes().to_vec();
            if let Some(slot) = next.get_mut(offset) {
                *slot = *byte;
            }
            if model.last_edit() == Some((offset, 1)) {
                model.amend(next);
            } else {
                model.push(next, (offset, 1));
            }
        }
        Op::Undo => {
            if buffer.undo().is_some() {
                model.current -= 1;
            }
        }
        Op::Redo => {
            if buffer.redo().is_some() {
                model.current += 1;
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn edits_undo_and_redo_match_a_plain_vector(ops in proptest::collection::vec(op(), 1..60)) {
        let dir = tempfile::tempdir().map_err(|e| TestCaseError::fail(e.to_string()))?;
        let original = pattern(300);
        let path = write_file(dir.path(), "model.bin", &original)
            .map_err(|e| TestCaseError::fail(e.to_string()))?;
        let mut buffer = HexBuffer::open(&path).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let mut model = Model { history: vec![(original.clone(), None)], current: 0 };
        for op in &ops {
            apply(&mut buffer, &mut model, op);
            let bytes = contents(&buffer).map_err(|e| TestCaseError::fail(e.to_string()))?;
            prop_assert_eq!(bytes.as_slice(), model.bytes(), "after {:?}", op);
            prop_assert_eq!(buffer.len(), model.bytes().len() as u64);
        }
        // Reading through the page cache gives the same bytes.
        let mut cache = PageCache::default();
        let len = buffer.len();
        let read = loop {
            match buffer.read_cached(0, len, &cache) {
                Ok(bytes) => break bytes,
                Err(missing) => {
                    for page in missing {
                        let data = page.source.read_page(page.page)
                            .map_err(|e| TestCaseError::fail(e.to_string()))?;
                        cache.insert(page.key(), data);
                    }
                }
            }
        };
        prop_assert_eq!(read.as_slice(), model.bytes());
        // Undoing everything restores the file and a clean state.
        while buffer.undo().is_some() {}
        let bytes = contents(&buffer).map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert_eq!(bytes, original);
        prop_assert!(!buffer.is_dirty());
    }
}
