//! A file of any size and the bytes that were typed over. Only visible bytes are read.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};

use creso_extension_api::files::{self, SaveError};

/// Bytes copied at once while saving.
const CHUNK: usize = 1024 * 1024;

/// One byte that was typed over.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Edit {
    pub(crate) offset: u64,
    pub(crate) before: u8,
    pub(crate) after: u8,
}

#[derive(Debug)]
pub(crate) struct Bytes {
    path: PathBuf,
    file: File,
    len: u64,
    /// What differs from `file`.
    changed: BTreeMap<u64, u8>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// How many undo steps led to the content on disk. `None` when undo cannot lead there.
    saved: Option<usize>,
}

impl Bytes {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        Ok(Self {
            path: path.to_owned(),
            len: file.metadata()?.len(),
            file,
            changed: BTreeMap::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            saved: Some(0),
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) const fn len(&self) -> u64 {
        self.len
    }

    pub(crate) fn dirty(&self) -> bool {
        self.saved != Some(self.undo.len())
    }

    /// Up to `count` bytes from `offset`, with the edits.
    pub(crate) fn read(&self, offset: u64, count: usize) -> io::Result<Vec<u8>> {
        let mut file = &self.file;
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::with_capacity(count);
        file.take(count as u64).read_to_end(&mut bytes)?;
        let end = offset.saturating_add(bytes.len() as u64);
        for (at, byte) in self.changed.range(offset..end) {
            if let Some(slot) = usize::try_from(at - offset)
                .ok()
                .and_then(|index| bytes.get_mut(index))
            {
                *slot = *byte;
            }
        }
        Ok(bytes)
    }

    pub(crate) fn edit(&mut self, edit: Edit) {
        if self.saved.is_some_and(|saved| saved > self.undo.len()) {
            // The saved content was among the undone edits that are dropped here.
            self.saved = None;
        }
        self.redo.clear();
        self.changed.insert(edit.offset, edit.after);
        self.undo.push(edit);
    }

    /// Takes the last edit back and returns its offset.
    pub(crate) fn undo(&mut self) -> Option<u64> {
        let edit = self.undo.pop()?;
        self.changed.insert(edit.offset, edit.before);
        self.redo.push(edit);
        Some(edit.offset)
    }

    pub(crate) fn redo(&mut self) -> Option<u64> {
        let edit = self.redo.pop()?;
        self.changed.insert(edit.offset, edit.after);
        self.undo.push(edit);
        Some(edit.offset)
    }

    /// Writes everything to `path` and goes on with that file.
    pub(crate) fn save(&mut self, path: &Path) -> Result<(), SaveError> {
        files::atomic_write_with(path, |target| {
            let mut offset = 0;
            while offset < self.len {
                let bytes = self.read(offset, CHUNK)?;
                if bytes.is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "Another program made the file shorter",
                    ));
                }
                target.write_all(&bytes)?;
                offset += bytes.len() as u64;
            }
            Ok(())
        })?;
        self.saved_as(path)?;
        Ok(())
    }

    /// `path` holds the current content: reads it from there from now on.
    pub(crate) fn saved_as(&mut self, path: &Path) -> io::Result<()> {
        let file = File::open(path)?;
        self.len = file.metadata()?.len();
        self.file = file;
        path.clone_into(&mut self.path);
        self.changed.clear();
        self.mark_saved();
        Ok(())
    }

    /// The current content was saved, but the file may have changed since.
    pub(crate) const fn mark_saved(&mut self) {
        self.saved = Some(self.undo.len());
    }
}
