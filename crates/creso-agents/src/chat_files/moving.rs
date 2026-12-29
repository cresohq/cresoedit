//! Takes the chats of a project along when its folder is renamed.
//!
//! Files are named after the project's path, and every chat names the folder it runs in. The note
//! in [`JOURNAL`] is written before the folder gets its new name, so that whoever opens the store
//! next can finish or forget the move, wherever it was stopped. The old folder of earlier versions
//! still has the chats under the old path; what stays here in their place keeps them from coming
//! back.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use creso_core::FolderMove;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::disk::{self, Batch};
use super::error::{At as _, ChatFileProblem, ChatFilesError, ProblemKind};
use super::file::{self, Header, Unread};
use super::{CHAT_FILES_FORMAT, ChatFiles, chat_file_name, is_chat_file_name, project_key};

/// Name of the file with the moves that are not finished.
const JOURNAL: &str = "moves.json";

/// A folder that gets a new name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Folder {
    from: PathBuf,
    to: PathBuf,
}

impl Folder {
    fn of(moved: &FolderMove) -> Self {
        Self {
            from: moved.from().to_path_buf(),
            to: moved.to().to_path_buf(),
        }
    }

    /// The move, once it has happened on the disk.
    fn done(&self) -> Option<FolderMove> {
        let there = self.to.canonicalize().ok()?;
        // Where upper and lower case are the same, the old name still finds the folder.
        let moved = self.from.canonicalize().map_or_else(
            |_| !self.from.exists(),
            |from| from == there && is_respelled(&self.from, &self.to, &there),
        );
        moved.then(|| FolderMove::new(&self.from, &self.to))
    }
}

/// Whether `there`, the folder both names find, is written like `to` where `from` differs.
fn is_respelled(from: &Path, to: &Path, there: &Path) -> bool {
    let mut names = from.components().rev().zip(to.components().rev());
    let mut there = there.components().rev();
    from != to && names.all(|(from, to)| there.next() == Some(to) || from == to)
}

#[derive(Serialize, Deserialize)]
struct Journal {
    format: u32,
    /// The project folder and projects inside it, with the names of their folders here. The new
    /// names follow from the new paths, once they exist.
    projects: Vec<Project>,
    /// What else the chats may name.
    folders: Vec<Folder>,
}

#[derive(Serialize, Deserialize)]
struct Project {
    #[serde(flatten)]
    folder: Folder,
    from_key: String,
}

/// What becomes of a chat's old place.
enum Rest {
    /// The old folder has the chat as well: this stays, so that it is not taken over again.
    Stays(PathBuf, Box<Header>),
    Goes(PathBuf),
}

impl ChatFiles {
    /// Notes that the folders of `projects` are about to get new names, and fetches what is left
    /// for them in the folder `old_dir` of earlier versions. Call it before anything is renamed,
    /// and [`Self::finish_move`] afterwards, also when renaming failed. `folders` are other
    /// folders the chats may run in, if they are renamed as well.
    ///
    /// # Errors
    ///
    /// Any [`ChatFilesError`]. Nothing may be renamed then.
    pub fn begin_move(
        &mut self,
        old_dir: &Path,
        projects: &[FolderMove],
        folders: &[FolderMove],
    ) -> Result<(), ChatFilesError> {
        self.finish_move()?;
        for project in projects {
            self.take_over(old_dir, project.from())?;
        }
        let journal = Journal {
            format: CHAT_FILES_FORMAT,
            projects: projects
                .iter()
                .map(|project| Project {
                    folder: Folder::of(project),
                    from_key: project_key(project.from()),
                })
                .collect(),
            folders: folders.iter().map(Folder::of).collect(),
        };
        self.write_json(&self.journal(), &journal)
    }

    /// Moves the chats of the projects given to [`Self::begin_move`] if their folders have their
    /// new names now, and forgets the move otherwise. Does nothing without one.
    ///
    /// # Errors
    ///
    /// Any [`ChatFilesError`]. The next call, also after opening the store again, goes on.
    pub fn finish_move(&mut self) -> Result<(), ChatFilesError> {
        let path = self.journal();
        let Some(bytes) = disk::read_optional(&path).at(&path)? else {
            return Ok(());
        };
        let journal = match serde_json::from_slice::<Journal>(&bytes) {
            Ok(journal) if journal.format > CHAT_FILES_FORMAT => {
                return Err(ChatFilesError::UpdateNeeded {
                    found: journal.format,
                });
            }
            Ok(journal) => journal,
            Err(err) => {
                self.set_aside(&path, None, &err.to_string())?;
                return Ok(());
            }
        };
        let projects = journal.projects.iter().map(|project| &project.folder);
        let folders: Vec<_> = projects
            .chain(&journal.folders)
            .filter_map(Folder::done)
            .collect();
        for project in &journal.projects {
            if project.folder.done().is_none() {
                continue;
            }
            let to_key = project_key(&project.folder.to);
            if project.from_key != to_key {
                self.move_project(&project.from_key, &to_key, &folders)?;
            }
        }
        disk::remove_file(&path).at(&path)?;
        disk::sync_dir(&self.dir).at(&self.dir)
    }

    fn journal(&self) -> PathBuf {
        self.dir.join(JOURNAL)
    }

    /// Every chat is at its new place before its old one is given up, so stopping in between
    /// leaves it in both, and the next call recognizes it.
    fn move_project(
        &mut self,
        from: &str,
        to: &str,
        folders: &[FolderMove],
    ) -> Result<(), ChatFilesError> {
        let (from, to) = (self.project_dir_of(from), self.project_dir_of(to));
        let mut batch = Batch::default();
        let mut rests = Vec::new();
        for path in chat_paths(&from)? {
            let (header, body) = match file::read_parts(&path) {
                Ok((header, _)) if header.deleted => continue,
                Ok(parts) => parts,
                Err(Unread::Missing) => continue,
                Err(Unread::Damaged(reason)) => {
                    self.set_aside(&path, None, &reason)?;
                    continue;
                }
                Err(Unread::Newer(found)) => {
                    self.problems.push(ChatFileProblem {
                        path,
                        chat_id: None,
                        kind: ProblemKind::Newer,
                        detail: format!("format {found}"),
                    });
                    continue;
                }
                Err(Unread::Io(source)) => return Err(ChatFilesError::Io { path, source }),
            };
            let mut moved = header.clone();
            rewrite_folders(&mut moved.chat, folders);
            if let Some(place) = free_place(&to, &mut moved, &body)? {
                self.plain.remove(&place);
                self.deleted.remove(&place);
                batch.push(self.prepare_chat(&place, &moved, &body)?)?;
            }
            rests.push(match header.origin {
                None => Rest::Goes(path),
                Some(_) => Rest::Stays(path, Box::new(header.tombstone())),
            });
        }
        batch.finish()?;
        if to.is_dir() {
            disk::sync_dir(&to).at(&to)?;
        }
        let number = self.raise_chat_number(&from, |last| last)?;
        self.raise_chat_number(&to, |last| last.max(number))?;
        self.leave(rests, &from)
    }

    fn leave(&mut self, rests: Vec<Rest>, dir: &Path) -> Result<(), ChatFilesError> {
        let mut batch = Batch::default();
        for rest in rests {
            let path = match rest {
                Rest::Goes(path) => {
                    disk::remove_file(&path).at(&path)?;
                    path
                }
                Rest::Stays(path, header) => {
                    batch.push(self.prepare_chat(&path, &header, "")?)?;
                    path
                }
            };
            self.plain.remove(&path);
            self.deleted.insert(path);
        }
        batch.finish()?;
        if dir.is_dir() {
            disk::sync_dir(dir).at(dir)?;
        }
        Ok(())
    }
}

/// Where the chat goes, `None` when it is there already. Another chat with the same id stays,
/// and the moved one gets a new id.
fn free_place(to: &Path, chat: &mut Header, body: &str) -> Result<Option<PathBuf>, ChatFilesError> {
    let id = chat.id.clone();
    for number in 1_u32.. {
        if number > 1 {
            chat.id = format!("{id}~moved{number}");
            chat.chat.insert(String::from("id"), chat.id.clone().into());
        }
        let place = to.join(chat_file_name(&chat.id));
        match file::read_parts(&place) {
            Err(Unread::Missing) => return Ok(Some(place)),
            Ok((there, _)) if there.deleted => return Ok(Some(place)),
            Ok((there, text)) if there == *chat && text == body => return Ok(None),
            // Another chat, or a file nobody may write over.
            Ok(_) | Err(Unread::Newer(_) | Unread::Damaged(_)) => {}
            Err(Unread::Io(source)) => {
                return Err(ChatFilesError::Io {
                    path: place,
                    source,
                });
            }
        }
    }
    Err(ChatFilesError::Missing(id))
}

fn chat_paths(dir: &Path) -> Result<Vec<PathBuf>, ChatFilesError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err).at(dir),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.at(dir)?;
        if is_chat_file_name(&entry.file_name().to_string_lossy()) {
            paths.push(entry.path());
        }
    }
    paths.sort_unstable();
    Ok(paths)
}

/// Points the folders a chat names to where they are now.
fn rewrite_folders(chat: &mut Map<String, Value>, folders: &[FolderMove]) {
    rewrite(chat, "cwd", folders);
    if let Some(Value::Object(target)) = chat.get_mut("target") {
        rewrite(target, "location", folders);
    }
}

fn rewrite(fields: &mut Map<String, Value>, key: &str, folders: &[FolderMove]) {
    let path = fields.get(key).and_then(Value::as_str).map(Path::new);
    let next = path.and_then(|path| folders.iter().find_map(|moved| moved.rebase(path)));
    // A path that is no text was saved as something this version does not know.
    if let Some(next) = next.as_deref().and_then(Path::to_str) {
        fields.insert(key.to_owned(), next.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_respelled_once_the_disk_has_the_new_name() {
        let cases = [
            ("/code/app", "/code/APP", "/code/APP", true),
            ("/code/app", "/code/APP", "/code/app", false),
            // What stays may be written differently on the disk, for example behind a link.
            ("/var/app/x", "/var/App/x", "/private/var/App/x", true),
            ("/code/app/x", "/code/App/x", "/code/app/x", false),
            ("/code/app", "/code/app", "/code/app", false),
        ];
        for (from, to, there, expected) in cases {
            let respelled = is_respelled(Path::new(from), Path::new(to), Path::new(there));
            assert_eq!(respelled, expected, "{from} to {to}, on the disk {there}");
        }
    }
}
