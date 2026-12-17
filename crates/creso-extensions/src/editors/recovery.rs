//! An opt-in file editor keeps only the inputs it explicitly confirms as recoverable.
//! Retain the original file descriptor across atomic saves so Undo can cross a save.
//! All locking, file access and reconstruction run on the calling background thread.
use std::fs::{File, Metadata};
use std::io::Seek as _;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use creso_extension_api::editors::{
    Input, InputParams, RecoveryAction, RestoreParams, RestoreStep,
};
use creso_extension_api::session::MAX_LINE;

use super::{
    ExtensionEditors, ExtensionError, FILE_DEADLINE, Layout, OpenDocument, SessionKey, invalid,
    method,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Version {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64),
}

impl Version {
    fn of(meta: &Metadata) -> std::io::Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Ok(Self {
            len: meta.len(),
            modified: meta.modified()?,
            #[cfg(unix)]
            identity: (meta.dev(), meta.ino()),
        })
    }

    pub(super) fn at(path: &str) -> Option<Self> {
        Self::of(&std::fs::metadata(path).ok()?).ok()
    }
}

struct Journal {
    file: File,
    original: Version,
    steps: Vec<RestoreStep>,
    path: String,
    saved: Option<Version>,
    save_as_only: bool,
}

impl Journal {
    fn open(path: &str) -> Result<Self, ExtensionError> {
        let file = File::open(path)?;
        let original = Version::of(&file.metadata()?)?;
        Ok(Self {
            file,
            original,
            path: path.into(),
            saved: Some(original),
            save_as_only: false,
            steps: Vec::new(),
        })
    }

    /// Only materialize the base during recovery if its directory entry was replaced.
    /// The private copy lives just long enough for the new process to open it.
    fn base(&mut self, path: &str) -> Result<Option<tempfile::NamedTempFile>, ExtensionError> {
        if Version::at(path) == Some(self.original) {
            return Ok(None);
        }
        let intact = |file: &File| -> Result<(), ExtensionError> {
            if Version::of(&file.metadata()?)? != self.original {
                return Err(ExtensionError::Provider(
                    "The original file was rewritten in place. Cannot safely restore these edits."
                        .into(),
                ));
            }
            Ok(())
        };
        intact(&self.file)?;
        let suffix = Path::new(&self.path)
            .extension()
            .and_then(|ext| ext.to_str())
            .map_or_else(String::new, |ext| format!(".{ext}"));
        let mut copy = tempfile::Builder::new().suffix(&suffix).tempfile()?;
        self.file.rewind()?;
        std::io::copy(&mut self.file, &mut copy)?;
        intact(&self.file)?;
        Ok(Some(copy))
    }

    fn restore(
        &self,
        document: &OpenDocument,
        path: &str,
        current: bool,
    ) -> Result<Layout, ExtensionError> {
        let last_save = self
            .steps
            .iter()
            .rposition(|step| matches!(step, RestoreStep::Saved { .. }));
        let mut batch = RestoreParams { steps: Vec::new() };
        let mut bytes = 0;
        for (index, step) in self.steps.iter().enumerate() {
            let step = if current && last_save == Some(index) {
                RestoreStep::Saved {
                    path: Some(path.into()),
                }
            } else {
                step.clone()
            };
            let size = serde_json::to_vec(&step)?.len() + 1;
            if !batch.steps.is_empty()
                && (bytes + size > MAX_LINE - 4096 || batch.steps.len() >= 256)
            {
                send(document, &batch)?;
                batch.steps.clear();
                bytes = 0;
            }
            bytes += size;
            batch.steps.push(step);
        }
        if batch.steps.is_empty() {
            return Err(invalid("no edits to recover"));
        }
        send(document, &batch)
    }
}

fn send(document: &OpenDocument, params: &RestoreParams) -> Result<Layout, ExtensionError> {
    let layout = document.request(method::RESTORE, params, FILE_DEADLINE)?;
    document.check_layout(&layout)?;
    Ok(layout)
}

/// Leave room for the context and framing when restoring even a near-limit paste.
pub(super) fn check_size(params: &InputParams) -> Result<(), ExtensionError> {
    let length = match &params.input {
        Input::Paste { text } | Input::Text { text } => text.len(),
        Input::Submit { text, id, .. } => text.len().saturating_add(id.len()),
        Input::Key { key, .. } | Input::Command { id: key } => key.len(),
        _ => 0,
    };
    if length > MAX_LINE / 8 && serde_json::to_vec(params)?.len() > MAX_LINE - 16384 {
        return Err(ExtensionError::Provider(
            "Input too large. Try a smaller selection.".into(),
        ));
    }
    Ok(())
}

/// In-memory undo and recovery data scoped to one editor in one window.
#[derive(Clone)]
pub struct Recovery {
    key: SessionKey,
    editor: String,
    format: String,
    journal: Arc<Mutex<Journal>>,
}

impl std::fmt::Debug for Recovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recovery")
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

impl Recovery {
    pub(super) fn new(
        key: &SessionKey,
        editor: &str,
        path: &str,
        format: &str,
        before: Option<Version>,
    ) -> Result<Self, ExtensionError> {
        let journal = Journal::open(path)?;
        if Some(journal.original) != before {
            return Err(ExtensionError::Provider(
                "File changed while opening. Try again.".into(),
            ));
        }
        Ok(Self {
            key: key.clone(),
            editor: editor.into(),
            format: format.into(),
            journal: Arc::new(Mutex::new(journal)),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Journal> {
        self.journal.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn record(
        &self,
        params: InputParams,
        action: &RecoveryAction,
    ) -> Result<(), ExtensionError> {
        match action {
            RecoveryAction::Record { context } => {
                if serde_json::to_vec(context)?.len() > 8192 {
                    return Err(invalid("oversized recovery context"));
                }
                self.lock().steps.push(RestoreStep::Edit {
                    params,
                    context: context.clone(),
                });
                Ok(())
            }
            RecoveryAction::Reset => self.reset(),
        }
    }

    pub(super) fn reset(&self) -> Result<(), ExtensionError> {
        let mut journal = self.lock();
        *journal = Journal::open(&journal.path)?;
        Ok(())
    }

    /// The file was renamed or moved (Explorer rename, parent folder move): later saves, resets
    /// and conflict checks name `path`. The open descriptor and the versions follow the file.
    pub fn rebind(&self, path: &str) {
        path.clone_into(&mut self.lock().path);
    }

    pub(super) fn check_save(&self, path: Option<&str>) -> Result<(), ExtensionError> {
        let journal = self.lock();
        if journal.save_as_only && path.is_none_or(|path| path == journal.path) {
            return Err(ExtensionError::Conflict);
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
            journal.steps.push(RestoreStep::Saved { path: None });
        }
    }
}

impl ExtensionEditors {
    /// Explicit user retry. Reuse an already restarted process, but always use a fresh handle.
    /// Pass recovery data for dirty file tabs only. This never repeats a write.
    ///
    /// # Errors
    /// As for [`Self::open`]. Rejects incompatible providers, missing original bytes and
    /// incomplete restores. The caller retains the journal for a subsequent attempt.
    pub fn reopen(
        &self,
        editor: &str,
        path: &str,
        recovery: Option<&Recovery>,
    ) -> Result<(OpenDocument, Layout), ExtensionError> {
        self.registry.retry(&self.key);
        let Some(recovery) = recovery else {
            return self.open(editor, path);
        };
        let incompatible = || {
            ExtensionError::Incompatible(
                "Enable a compatible version of this editor to restore your edits.".into(),
            )
        };
        if recovery.key != self.key
            || recovery.editor != editor
            || !self
                .editors
                .iter()
                .any(|entry| entry.id == editor && !entry.text_buffer)
        {
            return Err(incompatible());
        }
        let mut journal = recovery.lock();
        let copy = journal.base(path)?;
        let source = copy
            .as_ref()
            .map_or_else(|| Path::new(path), tempfile::NamedTempFile::path);
        let (mut document, layout) = self.open_handle(editor, &source.to_string_lossy(), true)?;
        if copy.is_none() && Version::at(path) != Some(journal.original) {
            return Err(ExtensionError::Conflict);
        }
        if layout.recovery_format.as_ref() != Some(&recovery.format) {
            return Err(incompatible());
        }
        let current = journal.saved.is_some() && journal.saved == Version::at(path);
        let layout = journal.restore(&document, path, current)?;
        if !layout.dirty || layout.recovery_format.as_ref() != Some(&recovery.format) {
            return Err(incompatible());
        }
        if current && journal.saved != Version::at(path) {
            return Err(ExtensionError::Conflict);
        }
        journal.save_as_only = !current;
        path.clone_into(&mut journal.path);
        document.recovery = Some(recovery.clone());
        Ok((document, layout))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn recovery(path: &Path) -> Result<Recovery, ExtensionError> {
        let key = SessionKey {
            window: 1,
            extension_id: "test".into(),
            purpose: "editors".into(),
        };
        let path = path.to_string_lossy();
        Recovery::new(&key, "grid", &path, "v1", Version::at(&path))
    }

    /// #371: after a rename, a tab that may only Save As still refuses to overwrite its file, and
    /// a reset reads the file under its new name.
    #[test]
    fn a_renamed_file_keeps_its_save_conflict_and_resets() -> TestResult {
        let dir = tempfile::tempdir()?;
        let old = dir.path().join("a.pdf");
        std::fs::write(&old, b"%PDF")?;
        let recovery = recovery(&old)?;
        recovery.lock().save_as_only = true;
        let new = dir.path().join("moved").join("b.pdf");
        std::fs::create_dir(dir.path().join("moved"))?;
        std::fs::rename(&old, &new)?;
        let new = new.to_string_lossy();
        recovery.rebind(&new);
        assert!(matches!(
            recovery.check_save(Some(&new)),
            Err(ExtensionError::Conflict)
        ));
        assert!(recovery.check_save(None).is_err());
        assert!(recovery.check_save(Some("elsewhere.pdf")).is_ok());
        recovery.reset()?;
        assert_eq!(recovery.lock().path, new);
        recovery.saved(None);
        assert_eq!(recovery.lock().saved, Version::at(&new));
        Ok(())
    }
}
