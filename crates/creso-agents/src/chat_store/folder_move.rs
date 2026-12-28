//! Moves a project's chats when its folder is renamed: their files are named after the folder's
//! path, and every chat names the folder it runs in.

use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};

use creso_core::hash::fnv1a;
use creso_core::{FolderMove, move_stored_data};
use serde_json::value::RawValue;

use super::{WorkspaceChatStore, write_json_atomic};
use crate::AgentError;

/// JSON object whose values stay exactly as they are on disk.
type RawObject = BTreeMap<String, Box<RawValue>>;

impl WorkspaceChatStore {
    /// Moves the chats of the project at `project.from()` in `store_dir` to its new path. Folders
    /// named in the chats follow `folders` (the project folder, and folders of CresoEdit that are
    /// named after it).
    ///
    /// Blocking. Nothing may have the chats loaded meanwhile. Tries every file even when one
    /// fails.
    ///
    /// # Errors
    ///
    /// Returns the first [`AgentError`] of a file that could not be moved or rewritten.
    pub fn follow_folder_move(
        store_dir: &Path,
        project: &FolderMove,
        folders: &[FolderMove],
    ) -> Result<(), AgentError> {
        let (from, to) = (file_stem(project.from()), file_stem(project.to()));
        let mut first_error = None;
        let mut note = |result: Result<(), AgentError>| {
            if let Err(err) = result {
                tracing::warn!(error = %err, "Could not move a chat file of a renamed project");
                first_error.get_or_insert(err);
            }
        };
        for suffix in [
            "json",
            "archive.json",
            "archive-index.json",
            "archive-index.chats",
        ] {
            let moved = move_stored_data(
                &store_dir.join(format!("{from}.{suffix}")),
                &store_dir.join(format!("{to}.{suffix}")),
            );
            note(moved.map(|_| ()).map_err(AgentError::from));
        }
        for suffix in ["json", "archive.json"] {
            let path = store_dir.join(format!("{to}.{suffix}"));
            note(rewrite(&path, |file| rewrite_chat_list(file, folders)));
        }
        match transcripts(&store_dir.join(format!("{to}.archive-index.chats"))) {
            Ok(paths) => {
                for path in paths {
                    note(rewrite(&path, |chat| rewrite_chat(chat, folders)));
                }
            }
            Err(err) => note(Err(err)),
        }
        first_error.map_or(Ok(()), Err)
    }
}

/// The name of a project's chat files. Unlike `workspace_hash` this does not ask the disk, where
/// the old folder no longer exists.
fn file_stem(project: &Path) -> String {
    format!("{:016x}", fnv1a(project.to_string_lossy().as_bytes()))
}

fn transcripts(directory: &Path) -> Result<Vec<PathBuf>, AgentError> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err.into()),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            paths.push(path);
        }
    }
    Ok(paths)
}

/// Applies `change` to the JSON object in `path`, and writes it back when that returns `true`.
fn rewrite(
    path: &Path,
    change: impl FnOnce(&mut RawObject) -> Result<bool, AgentError>,
) -> Result<(), AgentError> {
    let mut text = String::new();
    match fs::File::open(path) {
        Ok(mut file) => file.read_to_string(&mut text)?,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err.into()),
    };
    let mut object: RawObject = serde_json::from_str(&text)?;
    if change(&mut object)? {
        let directory = path.parent().unwrap_or_else(|| Path::new("."));
        write_json_atomic(directory, path, &object, true)?;
    }
    Ok(())
}

fn rewrite_chat_list(file: &mut RawObject, folders: &[FolderMove]) -> Result<bool, AgentError> {
    let Some(raw) = file.get("chats") else {
        return Ok(false);
    };
    let mut chats: Vec<RawObject> = serde_json::from_str(raw.get())?;
    let mut changed = false;
    for chat in &mut chats {
        changed |= rewrite_chat(chat, folders)?;
    }
    if changed {
        file.insert(
            String::from("chats"),
            serde_json::value::to_raw_value(&chats)?,
        );
    }
    Ok(changed)
}

fn rewrite_chat(chat: &mut RawObject, folders: &[FolderMove]) -> Result<bool, AgentError> {
    let moved_folder = rewrite_path(chat, "cwd", folders)?;
    let moved_target = rewrite_target(chat, folders)?;
    Ok(moved_folder || moved_target)
}

fn rewrite_target(chat: &mut RawObject, folders: &[FolderMove]) -> Result<bool, AgentError> {
    let Some(raw) = chat.get("target") else {
        return Ok(false);
    };
    let Some(mut target) = serde_json::from_str::<Option<RawObject>>(raw.get())? else {
        return Ok(false);
    };
    if !rewrite_path(&mut target, "location", folders)? {
        return Ok(false);
    }
    chat.insert(
        String::from("target"),
        serde_json::value::to_raw_value(&target)?,
    );
    Ok(true)
}

fn rewrite_path(
    object: &mut RawObject,
    key: &str,
    folders: &[FolderMove],
) -> Result<bool, AgentError> {
    let Some(raw) = object.get(key) else {
        return Ok(false);
    };
    let path: PathBuf = serde_json::from_str(raw.get())?;
    let Some(next) = folders.iter().find_map(|moved| moved.rebase(&path)) else {
        return Ok(false);
    };
    object.insert(key.to_owned(), serde_json::value::to_raw_value(&next)?);
    Ok(true)
}
