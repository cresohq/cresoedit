//! Unsaved edits that survive the end of the process, as CresoEdit keeps them.

use std::fs::{self, File, Metadata};
use std::io::Seek as _;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use super::{TestDocument, TestEditors, TestError};
use crate::editors::{InputParams, Layout, RecoveryAction, RestoreParams, RestoreStep, method};
use crate::session::MAX_LINE;

/// Most steps in one [`method::RESTORE`] request.
const MAX_STEPS: usize = 256;
/// Longest [`RecoveryAction::Record`] context in bytes.
const MAX_CONTEXT: usize = 8192;

/// What identifies one version of a file on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Version {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64),
}

impl Version {
    fn of(metadata: &Metadata) -> std::io::Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified()?,
            #[cfg(unix)]
            identity: (metadata.dev(), metadata.ino()),
        })
    }

    fn at(path: &str) -> Option<Self> {
        Self::of(&fs::metadata(path).ok()?).ok()
    }
}

/// The confirmed edits of one document since it was opened. It outlives the process: pass it to
/// [`TestEditors::reopen`].
#[derive(Debug, Clone)]
pub struct TestRecovery {
    editor: String,
    format: String,
    journal: Arc<Mutex<Journal>>,
}

#[derive(Debug)]
struct Journal {
    /// The opened file. The handle keeps its bytes readable after a save replaced it.
    original: File,
    version: Version,
    path: String,
    /// The file after the last save (or as opened).
    saved: Option<Version>,
    /// The file on disk is not the one these edits belong to.
    save_as_only: bool,
    steps: Vec<RestoreStep>,
}

impl Journal {
    fn open(path: &str) -> Result<Self, TestError> {
        let original = File::open(path)?;
        let version = Version::of(&original.metadata()?)?;
        Ok(Self {
            original,
            version,
            path: path.to_owned(),
            saved: Some(version),
            save_as_only: false,
            steps: Vec::new(),
        })
    }

    /// A copy of the opened bytes when `path` no longer has them.
    fn base(&mut self, path: &str) -> Result<Option<tempfile::NamedTempFile>, TestError> {
        if Version::at(path) == Some(self.version) {
            return Ok(None);
        }
        if Version::of(&self.original.metadata()?)? != self.version {
            // Rewritten in place: the bytes the edits apply to are gone.
            return Err(TestError::Conflict);
        }
        let suffix = Path::new(&self.path)
            .extension()
            .and_then(|extension| extension.to_str())
            .map_or_else(String::new, |extension| format!(".{extension}"));
        let mut copy = tempfile::Builder::new().suffix(&suffix).tempfile()?;
        self.original.rewind()?;
        std::io::copy(&mut self.original, &mut copy)?;
        Ok(Some(copy))
    }

    /// The steps for a new process. The last save names its file only while that is still there.
    fn batches(&self, path: &str, current: bool) -> Result<Vec<RestoreParams>, TestError> {
        let last_save = self
            .steps
            .iter()
            .rposition(|step| matches!(step, RestoreStep::Saved { .. }));
        let mut batches = Vec::new();
        let mut batch = Vec::new();
        let mut bytes = 0;
        for (index, step) in self.steps.iter().enumerate() {
            let step = if current && last_save == Some(index) {
                RestoreStep::saved(Some(path.to_owned()))
            } else {
                step.clone()
            };
            let size = serde_json::to_vec(&step)?.len() + 1;
            if !batch.is_empty() && (bytes + size > MAX_LINE - 4096 || batch.len() >= MAX_STEPS) {
                batches.push(RestoreParams::new(std::mem::take(&mut batch)));
                bytes = 0;
            }
            bytes += size;
            batch.push(step);
        }
        batches.push(RestoreParams::new(batch));
        Ok(batches)
    }
}

impl TestRecovery {
    pub(super) fn new(editor: &str, path: &str, format: &str) -> Result<Self, TestError> {
        Ok(Self {
            editor: editor.to_owned(),
            format: format.to_owned(),
            journal: Arc::new(Mutex::new(Journal::open(path)?)),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Journal> {
        self.journal.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn record(
        &self,
        params: InputParams,
        action: &RecoveryAction,
    ) -> Result<(), TestError> {
        match action {
            RecoveryAction::Record { context } => {
                if serde_json::to_vec(context)?.len() > MAX_CONTEXT {
                    return Err(TestError::protocol("a recovery context over 8 KiB"));
                }
                let step = RestoreStep::edit(params, context.clone());
                self.lock().steps.push(step);
                Ok(())
            }
            RecoveryAction::Reset => self.reset(),
        }
    }

    pub(super) fn reset(&self) -> Result<(), TestError> {
        let mut journal = self.lock();
        *journal = Journal::open(&journal.path)?;
        Ok(())
    }

    pub(super) fn check_save(&self, path: Option<&str>) -> Result<(), TestError> {
        let journal = self.lock();
        if journal.save_as_only && path.is_none_or(|path| path == journal.path) {
            return Err(TestError::Conflict);
        }
        Ok(())
    }

    pub(super) fn saved(&self, path: Option<&str>) {
        let mut journal = self.lock();
        if let Some(path) = path {
            path.clone_into(&mut journal.path);
        }
        journal.saved = Version::at(&journal.path);
        journal.save_as_only = false;
        if !matches!(journal.steps.last(), Some(RestoreStep::Saved { .. })) {
            journal.steps.push(RestoreStep::saved(None));
        }
    }
}

impl TestEditors {
    /// Opens `path` again and replays the unsaved edits of `recovery`, as CresoEdit does after a
    /// crash or an update of the extension. Starts a new process when none runs.
    ///
    /// # Errors
    /// As [`TestEditors::open`]. Also fails when the editor or its
    /// [`Layout::recovery_format`] is another one, when the original bytes are gone, and when the
    /// extension restores nothing.
    pub fn reopen(
        &self,
        editor: &str,
        path: &str,
        recovery: &TestRecovery,
    ) -> Result<(TestDocument, Layout), TestError> {
        if recovery.editor != editor {
            return Err(TestError::protocol("the edits belong to another editor"));
        }
        let mut journal = recovery.lock();
        let copy = journal.base(path)?;
        let source = copy.as_ref().map_or_else(
            || path.to_owned(),
            |copy| copy.path().to_string_lossy().into_owned(),
        );
        let (mut document, mut layout) = self.open_handle(editor, &source, true)?;
        let same_format =
            |layout: &Layout| layout.recovery_format.as_ref() == Some(&recovery.format);
        if !same_format(&layout) {
            return Err(TestError::protocol("the recovery format changed"));
        }
        let current = journal.saved.is_some() && journal.saved == Version::at(path);
        for batch in journal.batches(path, current)? {
            layout = document.request(method::RESTORE, &batch)?;
            document.check_layout(&layout)?;
        }
        if !layout.dirty || !same_format(&layout) {
            return Err(TestError::protocol("no edits were restored"));
        }
        journal.save_as_only = !current;
        path.clone_into(&mut journal.path);
        document.keep_recovery(recovery.clone());
        Ok((document, layout))
    }
}
