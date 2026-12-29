//! Paths of projects on another computer that runs `CresoEdit`.
//!
//! Such a project has the path `computer://<id>/<path there>` here, where the id names the
//! computer in this program. So it is never mistaken for a folder of this computer, and two
//! computers never share a project. Only the connection turns such a path into the one the other
//! computer knows, and back.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::chat::InfoChange;
use crate::protocol::{Batch, Change, ChatChange, Command, ToLogic};

const SCHEME: &str = "computer://";

/// The path a project of the computer `id` has here.
#[must_use]
pub fn path_here(id: &str, there: &Path) -> PathBuf {
    let mut path = std::ffi::OsString::from(format!("{SCHEME}{id}/"));
    path.push(there);
    PathBuf::from(path)
}

/// The computer and the path there of a project that is on another computer.
#[must_use]
pub fn split(path: &Path) -> Option<(&str, PathBuf)> {
    let (id, there) = path.to_str()?.strip_prefix(SCHEME)?.split_once('/')?;
    Some((id, PathBuf::from(there)))
}

/// Whether the project at `path` is on another computer.
#[must_use]
pub fn is_away(path: &Path) -> bool {
    split(path).is_some()
}

/// The computer of the project at `path`, if that is another one.
#[must_use]
pub fn computer(path: &Path) -> Option<&str> {
    split(path).map(|(id, _)| id)
}

/// Gives the projects of a batch from the computer `id` the paths they have here.
#[must_use]
pub fn batch_here(id: &str, mut batch: Batch) -> Batch {
    let here = |path: &mut PathBuf| *path = path_here(id, path);
    for change in &mut batch.changes {
        match change {
            Change::Project { project, .. } => here(project),
            Change::Chat {
                project, change, ..
            } => {
                here(project);
                match change {
                    ChatChange::New(info) => here(&mut info.cwd),
                    ChatChange::Info(changes) => {
                        for change in changes {
                            if let InfoChange::Cwd(cwd) = change {
                                here(cwd);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Change::Computer(about) => {
                for project in &mut about.projects {
                    here(&mut project.path);
                }
                let prefs = &mut Arc::make_mut(&mut about.profiles).workspace_prefs;
                *prefs = std::mem::take(prefs)
                    .into_iter()
                    .map(|(path, prefs)| (format!("{SCHEME}{id}/{path}"), prefs))
                    .collect();
            }
            _ => {}
        }
    }
    batch
}

/// Gives the project of a request the path it has on its computer.
#[must_use]
pub fn message_there(mut message: ToLogic) -> ToLogic {
    if let ToLogic::Request { command, .. } = &mut message
        && let Some(project) = project_of(command)
        && let Some((_, there)) = split(project)
    {
        *project = there;
    }
    message
}

/// The computer a command goes to, if that is another one.
#[must_use]
pub fn computer_for(command: &mut Command) -> Option<&str> {
    computer(project_of(command)?)
}

/// The project a command is about, for the commands another computer may give.
const fn project_of(command: &mut Command) -> Option<&mut PathBuf> {
    match command {
        Command::OpenProject { project, .. }
        | Command::CloseProject { project, .. }
        | Command::RetryStore { project }
        | Command::ReadChats { project, .. }
        | Command::Transcripts { project, .. }
        | Command::Chat { project, .. }
        | Command::Start { project, .. }
        | Command::Archive { project, .. }
        | Command::Restore { project, .. }
        | Command::CancelRestore { project, .. }
        | Command::DeleteArchived { project, .. }
        | Command::ApprovalMode { project, .. }
        | Command::Pilot { project, .. }
        | Command::Routine { project, .. } => Some(project),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_of_every_system_come_back_as_they_were() {
        for there in ["/home/me/app", r"C:\Users\me\app", "ssh://host/srv/app"] {
            let here = path_here("a1", Path::new(there));
            assert_eq!(split(&here), Some(("a1", PathBuf::from(there))), "{there}");
            assert_ne!(here, path_here("a2", Path::new(there)));
            // The text decides, not only how the parts of a path compare.
            let back = split(&here).map(|(_, path)| path.into_os_string());
            assert_eq!(back, Some(there.into()));
        }
        for local in ["/computer/a1/app", "ssh://a1/app", "app", "computer://a1"] {
            assert!(!is_away(Path::new(local)), "{local}");
        }
    }
}
