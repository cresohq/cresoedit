//! The chats of all projects in one folder that several programs can rely on.
//!
//! Only one program writes at a time: [`ChatFiles`] exists only while it holds a lock of the
//! operating system, which a crash releases by itself. Anyone may read [`ArchivedChat`]s. Up to 4.6.0
//! the chats were in [`crate::earlier_chats_dir`]; [`ChatFiles::take_over`] fetches them without
//! changing anything there.
//!
//! ```text
//! chats/
//!   lock                    held by the program that writes
//!   store.json              format of the whole folder
//!   moves.json              projects whose folders are being renamed
//!   tmp/                    files being written; emptied on opening
//!   damaged/                files that could not be read, with their content
//!   projects/<project>/
//!     <chat>.json           one chat, see `file`
//!     project.json          counter for the `#N` titles
//!     taken.json            what was taken over from each old file
//! ```
//!
//! Every file is written to `tmp/`, flushed to disk, and renamed, so there is always either the old
//! or the new version. Everything here blocks: call it on a background thread.

mod archived;
mod carry;
mod disk;
mod error;
mod file;
mod imported;
mod moving;
mod old_folder;
mod ops;
mod projects;
mod shape;
mod takeover;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

pub use archived::{ArchivedChat, SearchMessage};
pub use error::{ChatFileProblem, ChatFilesError, ProblemKind};
pub use imported::{KnownImportIds, UndoImportOutcome};
pub use ops::{ChatSummary, ProjectChats, SavedChat, UnknownProviderChat};
pub use takeover::Takeover;

use error::At as _;

/// Format of the folder and of every file in it.
///
/// Raise it only for changes an older version must not write over; it then asks for an update. A
/// later version must still read every lower one (`tests/fixtures/format-1`).
pub const CHAT_FILES_FORMAT: u32 = 1;

/// Name of the file with the format of the whole folder.
const MARKER: &str = "store.json";

/// The chat folder, opened for writing. Dropping it lets the next program write.
#[derive(Debug)]
pub struct ChatFiles {
    dir: PathBuf,
    /// Held for as long as this value lives.
    lock: File,
    /// Chat files known to have no fields this version does not understand, so saving them again
    /// need not read them. Right as long as nobody else writes, which the lock ensures.
    plain: HashSet<PathBuf>,
    /// Chats deleted since opening. A turn that still ran may try to save one of them.
    deleted: HashSet<PathBuf>,
    problems: Vec<ChatFileProblem>,
}

#[derive(Serialize, Deserialize)]
struct Marker {
    format: u32,
}

impl ChatFiles {
    /// The folder of the user's chats.
    #[must_use]
    pub fn default_dir() -> PathBuf {
        creso_core::app_data_dir().join("chats")
    }

    /// Opens the chat folder `dir` for writing, and creates it when it is missing.
    ///
    /// # Errors
    ///
    /// [`ChatFilesError::InUse`] while another program has it open,
    /// [`ChatFilesError::UpdateNeeded`] when a newer version wrote it (nothing is changed then), and
    /// I/O errors.
    pub fn open(dir: &Path) -> Result<Self, ChatFilesError> {
        // Before anything is created in a folder of a newer version.
        let marker = dir.join(MARKER);
        read_marker(&marker)?;
        disk::create_private_dir(dir).at(dir)?;
        let lock = lock(dir)?;
        let mut files = Self {
            dir: dir.to_path_buf(),
            lock,
            plain: HashSet::new(),
            deleted: HashSet::new(),
            problems: Vec::new(),
        };
        // Again, now that nobody else can change it.
        let state = read_marker(&marker)?;
        disk::empty_dir(&files.tmp_dir()).at(&files.tmp_dir())?;
        if let MarkerState::Damaged(reason) = &state {
            // The files name their own format, so a newer one among them is still noticed.
            files.set_aside(&marker, None, reason)?;
        }
        if !matches!(state, MarkerState::Current) {
            let format = CHAT_FILES_FORMAT;
            files.write_json(&marker, &Marker { format })?;
        }
        // The program may have ended while a project's folder was renamed.
        files.finish_move()?;
        Ok(files)
    }

    /// What was noticed since the last call: files set aside because they are damaged, and files
    /// that were left alone. The user has to hear about them.
    #[must_use]
    pub fn take_problems(&mut self) -> Vec<ChatFileProblem> {
        std::mem::take(&mut self.problems)
    }

    fn tmp_dir(&self) -> PathBuf {
        self.dir.join("tmp")
    }

    fn project_dir(&self, project: &Path) -> PathBuf {
        self.project_dir_of(&project_key(project))
    }

    fn project_dir_of(&self, key: &str) -> PathBuf {
        self.dir.join("projects").join(key)
    }
}

impl Drop for ChatFiles {
    fn drop(&mut self) {
        // Closing the file is not enough: a program that is just being started has a copy of the
        // handle for a moment, and the lock would last as long as that.
        if let Err(err) = self.lock.unlock() {
            tracing::warn!(dir = %self.dir.display(), error = %err, "Could not release the chat folder");
        }
    }
}

/// Name of a project's folder: the name of its files in the old folder, so that chats can be taken
/// over without knowing which path the name stands for.
fn project_key(project: &Path) -> String {
    format!("{:016x}", crate::stored_chat::workspace_hash(project))
}

/// Name of a chat's file. A hash, because ids may contain anything and some file systems ignore
/// upper and lower case.
fn chat_file_name(chat_id: &str) -> String {
    let hash = hex::encode(Sha256::digest(chat_id.as_bytes()));
    format!("{}.json", hash.get(..32).unwrap_or(&hash))
}

/// Whether `name` was made by [`chat_file_name`].
fn is_chat_file_name(name: &str) -> bool {
    name.strip_suffix(".json")
        .is_some_and(|stem| stem.len() == 32 && stem.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

enum MarkerState {
    Missing,
    Current,
    Damaged(String),
}

fn read_marker(path: &Path) -> Result<MarkerState, ChatFilesError> {
    let Some(bytes) = disk::read_optional(path).at(path)? else {
        return Ok(MarkerState::Missing);
    };
    match serde_json::from_slice::<Marker>(&bytes) {
        Ok(Marker { format }) if format > CHAT_FILES_FORMAT => {
            Err(ChatFilesError::UpdateNeeded { found: format })
        }
        Ok(_) => Ok(MarkerState::Current),
        Err(err) => Ok(MarkerState::Damaged(err.to_string())),
    }
}

fn lock(dir: &Path) -> Result<File, ChatFilesError> {
    let path = dir.join("lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .at(&path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(ChatFilesError::InUse(dir.to_path_buf())),
        Err(TryLockError::Error(source)) => Err(ChatFilesError::Io { path, source }),
    }
}
