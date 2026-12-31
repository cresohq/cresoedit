//! Header-only helpers for deduplicating and undoing externally imported chats.

use std::collections::HashSet;
use std::path::Path;

use serde_json::Value;

use super::ChatFiles;
use super::error::{At as _, ChatFilesError};
use super::file::{self, Unread};
use crate::{ExternalTool, ImportedFrom};

/// Session IDs and already-imported external chats found in a project's headers.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct KnownImportIds {
    /// Remote session IDs belonging to CresoEdit-started chats (current and previous).
    pub creso_session_ids: HashSet<String>,
    /// External `(tool, session_id)` pairs already imported into this project.
    pub imported: HashSet<(ExternalTool, String)>,
}

/// Result of attempting to undo one imported chat on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoImportOutcome {
    /// The chat was still uncontinued and has been deleted.
    Deleted,
    /// The chat was kept because the user has continued it since import.
    KeptContinued,
    /// The chat was already gone.
    Missing,
}

impl ChatFiles {
    /// Called on protocol threads before forwarding any session, even a one-shot, to the hub.
    pub(crate) fn record_session(id: &str) {
        let dir = Self::default_dir();
        if let Err(error) = std::fs::create_dir_all(&dir).and_then(|()| append_session(&dir, id)) {
            tracing::warn!(%error, "Could not remember agent session");
        }
    }

    pub(super) fn remember_header(
        &self,
        header: &serde_json::Map<String, Value>,
    ) -> Result<(), ChatFilesError> {
        for key in ["remote_session_id", "previous_remote_session_id"] {
            if let Some(id) = header.get(key).and_then(Value::as_str) {
                append_session(&self.dir, id).map_err(|source| ChatFilesError::Io {
                    path: self.dir.join(LEDGER),
                    source,
                })?;
            }
        }
        Ok(())
    }

    /// Includes earlier versions and sessions without a remaining chat file.
    ///
    /// # Errors
    /// Returns an error when the old store or session ledger cannot be read.
    pub fn import_exclusions(&mut self, earlier: &Path) -> Result<HashSet<String>, ChatFilesError> {
        self.take_over_all(earlier)?;
        let mut ids = self.all_creso_session_ids()?;
        let path = self.dir.join(LEDGER);
        match std::fs::read_to_string(&path) {
            Ok(data) => ids.extend(
                data.lines()
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned),
            ),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => return Err(ChatFilesError::Io { path, source }),
        }
        Ok(ids)
    }

    /// Reads only chat headers in `project` to collect known CresoEdit session IDs and already
    /// imported external chats, without loading message bodies.
    ///
    /// # Errors
    ///
    /// Returns [`ChatFilesError`] when the project directory cannot be listed.
    pub fn known_import_ids(&mut self, project: &Path) -> Result<KnownImportIds, ChatFilesError> {
        let dir = self.project_dir(project);
        let headers = self.headers(&dir)?;
        let mut known = KnownImportIds::default();
        for (_, header) in headers {
            if header.deleted {
                continue;
            }
            for key in ["remote_session_id", "previous_remote_session_id"] {
                if let Some(id) = header.chat.get(key).and_then(Value::as_str)
                    && !id.is_empty()
                {
                    known.creso_session_ids.insert(id.to_owned());
                }
            }
            if let Some(value) = header.chat.get("imported_from")
                && let Ok(origin) = serde_json::from_value::<ImportedFrom>(value.clone())
                && !origin.session_id.is_empty()
            {
                known.imported.insert((origin.tool, origin.session_id));
            }
        }
        Ok(known)
    }

    /// Collects all CresoEdit `remote_session_id` and `previous_remote_session_id` values across
    /// every saved project, reading first-line headers only.
    fn all_creso_session_ids(&mut self) -> Result<HashSet<String>, ChatFilesError> {
        let mut ids = HashSet::new();
        let projects_root = self.dir.join("projects");
        let dirs = match std::fs::read_dir(&projects_root) {
            Ok(dirs) => dirs,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(ids),
            Err(source) => {
                return Err(ChatFilesError::Io {
                    path: projects_root,
                    source,
                });
            }
        };
        for entry in dirs {
            let dir = entry.at(&projects_root)?.path();
            if !dir.is_dir() {
                continue;
            }
            let headers = self.headers(&dir)?;
            for (_, header) in headers {
                if header.deleted {
                    continue;
                }
                for key in ["remote_session_id", "previous_remote_session_id"] {
                    if let Some(id) = header.chat.get(key).and_then(Value::as_str)
                        && !id.is_empty()
                    {
                        ids.insert(id.to_owned());
                    }
                }
            }
        }
        Ok(ids)
    }

    /// Deletes an imported chat on disk if the user has not continued it since import.
    ///
    /// # Errors
    ///
    /// Returns [`ChatFilesError`] on I/O or unreadable header errors.
    pub fn delete_imported_if_uncontinued(
        &mut self,
        project: &Path,
        chat_id: &str,
        imported_messages: usize,
    ) -> Result<UndoImportOutcome, ChatFilesError> {
        let path = self.chat_path(project, chat_id);
        let header = match file::read_header(&path) {
            Ok(header) => header,
            Err(Unread::Missing) => return Ok(UndoImportOutcome::Missing),
            Err(err) => return Err(self.unread(&path, chat_id, err)),
        };
        if header.deleted {
            return Ok(UndoImportOutcome::Missing);
        }
        let handoff_pending = header
            .chat
            .get("needs_history_handoff")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let turn_running = header
            .chat
            .get("turn_running")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let has_session = ["remote_session_id", "previous_remote_session_id"]
            .iter()
            .any(|key| {
                header
                    .chat
                    .get(*key)
                    .and_then(Value::as_str)
                    .is_some_and(|id| !id.trim().is_empty())
            });
        // A chat that was continued (and possibly re-archived later) must never be removed by Undo.
        let continued = !handoff_pending
            || has_session
            || turn_running
            || header.messages > imported_messages
            || header.queued > 0
            || header.scheduled > 0;
        if continued {
            return Ok(UndoImportOutcome::KeptContinued);
        }
        if self.delete(project, chat_id)? {
            Ok(UndoImportOutcome::Deleted)
        } else {
            Ok(UndoImportOutcome::Missing)
        }
    }
}

const LEDGER: &str = "session-ids";

fn append_session(dir: &Path, id: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    if id.is_empty() {
        return Ok(());
    }
    if id.contains(['\n', '\r']) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(LEDGER))?;
    file.write_all(format!("{id}\n").as_bytes())?;
    file.sync_data()
}
