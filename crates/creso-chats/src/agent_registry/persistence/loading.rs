//! Loading the chats of a project, for the worker that saves them.

use std::path::{Path, PathBuf};

use creso_agents::ArchivedChat;
use creso_agents::chat_files::{ChatFiles, ChatFilesError, SavedChat};
use creso_chats_client::store::{StoreError, StoreProblem};
use tracing::warn;

use super::{Job, Shared};

/// Where the chats are.
#[derive(Debug, Clone)]
pub struct ChatFolders {
    /// The folder they are saved in.
    pub chats: PathBuf,
    /// The folder of earlier versions, which is only read.
    pub earlier: PathBuf,
}

impl ChatFolders {
    /// The chats of the user.
    #[must_use]
    pub fn of_user() -> Self {
        Self {
            chats: ChatFiles::default_dir(),
            earlier: creso_agents::WorkspaceChatStore::default_store_dir(),
        }
    }

    /// Both folders inside `folder`, for tests.
    #[must_use]
    pub fn inside(folder: &Path) -> Self {
        Self {
            chats: folder.join("chats"),
            earlier: folder.join("agent-chats"),
        }
    }
}

/// The chats of a project as they were saved.
#[derive(Debug, Default)]
pub(in crate::agent_registry) struct LoadedChats {
    /// The active chats, last changed first.
    pub chats: Vec<SavedChat>,
    /// When each of them changed is in the chat itself. Last changed first.
    pub archive: Vec<ArchivedChat>,
    /// The last number used in a title.
    pub last_number: u64,
    pub problems: Vec<StoreProblem>,
    /// The chats among them that are newer than on the disk, and why they are not saved.
    pub unsaved: Vec<(String, StoreError)>,
    /// Why nothing could be loaded.
    pub error: Option<StoreError>,
    /// Whether the project folder is there.
    pub folder_exists: bool,
}

impl Shared {
    pub(super) fn load(&self, project: &Path, files: &mut Option<ChatFiles>) -> LoadedChats {
        let folder_exists = workspace_dir_exists(project);
        let read = self.open(files).and_then(|files| self.read(project, files));
        match read {
            Ok(loaded) => LoadedChats {
                folder_exists,
                ..loaded
            },
            Err(error) => {
                warn!(project = %project.display(), %error, "Could not load the chats");
                LoadedChats {
                    error: Some(StoreError::from(&error)),
                    folder_exists,
                    ..LoadedChats::default()
                }
            }
        }
    }

    fn read(&self, project: &Path, files: &mut ChatFiles) -> Result<LoadedChats, ChatFilesError> {
        let mut problems = Vec::new();
        // The chats that are here already are shown nevertheless.
        if let Err(error) = files.take_over(&self.folders.earlier, project) {
            warn!(project = %project.display(), %error, "Could not take over earlier chats");
            problems.push(StoreProblem::NotTakenOver(StoreError::from(&error)));
        }
        let list = files.list(project)?;
        for chat in list.unknown_provider {
            problems.push(StoreProblem::Newer {
                file: ChatFiles::file_of(&self.folders.chats, project, &chat.id),
                chat: Some(chat.id),
            });
        }
        let (archived, active): (Vec<_>, Vec<_>) =
            list.chats.into_iter().partition(|chat| chat.archived);
        let mut chats = Vec::new();
        for chat in active {
            match files.load(project, &chat.id) {
                Ok(saved) => chats.push(saved),
                // It is among the problems of the folder.
                Err(ChatFilesError::Damaged(_)) => {}
                Err(error) => problems.push(StoreProblem::Unreadable {
                    file: chat.file,
                    reason: error.to_string(),
                }),
            }
        }
        let mut archive: Vec<_> = archived.into_iter().map(ArchivedChat::from).collect();
        let unsaved = self.put_unsaved(project, &mut chats, &mut archive);
        let last_number = files.last_chat_number(project)?;
        problems.extend(files.take_problems().into_iter().map(StoreProblem::from));
        Ok(LoadedChats {
            chats,
            archive,
            last_number,
            problems,
            unsaved,
            error: None,
            folder_exists: true,
        })
    }

    /// Puts the chats that could not be saved in the place of their older versions on the disk,
    /// and takes out the deleted ones that are still there. Returns the former.
    fn put_unsaved(
        &self,
        project: &Path,
        chats: &mut Vec<SavedChat>,
        archive: &mut Vec<ArchivedChat>,
    ) -> Vec<(String, StoreError)> {
        let queue = self.queue();
        let is_deleted = |id: &str| {
            let mut undone = queue.undone.iter();
            undone.any(|job| matches!(job, Job::Delete { .. }) && job.is_for(project, id))
        };
        chats.retain(|saved| !is_deleted(&saved.chat.id));
        archive.retain(|chat| !is_deleted(&chat.id));
        let unsaved = queue.unsaved.iter();
        let unsaved = unsaved.filter(|(save, _)| save.project == project);
        let put = unsaved.map(|(save, error)| {
            let mut chat = (*save.chat).clone();
            // The archive reads the disk, so a chat that did not get there stays open.
            chat.archived = false;
            archive.retain(|other| other.id != chat.id);
            let id = chat.id.clone();
            match chats.iter_mut().find(|saved| saved.chat.id == id) {
                Some(saved) => {
                    chat.queue.resume &= !saved.queue_paused;
                    saved
                        .being_sent
                        .retain(|message| !save.settled.contains(message));
                    saved.chat = chat;
                }
                None => chats.push(SavedChat {
                    chat,
                    being_sent: Vec::new(),
                    queue_paused: false,
                    copy_of: None,
                }),
            }
            (id, error.clone())
        });
        put.collect()
    }
}

/// Whether the project folder `cwd` is there. Blocks.
///
/// The chats of an SSH project are stored on this computer, so they are there whether or not its
/// host is connected.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(in crate::agent_registry) fn workspace_dir_exists(cwd: &Path) -> bool {
    creso_ssh::is_remote(cwd) || cwd.is_dir()
}
