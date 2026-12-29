//! The project a chat belongs to: the one `cresocli` was started in, also from a subfolder.

use std::path::{Path, PathBuf};

use creso_agents::chat_files::ChatFiles;
use creso_core::remote_settings::canonicalize_project_path;
use creso_projects::ProjectStore;

/// Where a chat is listed and where its agent works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// The project whose chats are shown.
    pub(crate) project: PathBuf,
    /// The folder the agent works in.
    pub(crate) folder: PathBuf,
}

impl Place {
    /// The place of a chat that is started in `folder`.
    pub(crate) fn of(folder: &Path) -> Self {
        let folder = canonicalize_project_path(folder);
        // Only read: a file that is damaged is up to the editor.
        let opened: Vec<PathBuf> = ProjectStore::load(ProjectStore::default_store_path())
            .map_or_default(|store| {
                let projects = store.sorted_projects().into_iter();
                projects.map(|entry| entry.root_path.clone()).collect()
            });
        let chats = ChatFiles::default_dir();
        let has_chats = |project: &Path| {
            let file = ChatFiles::file_of(&chats, project, "");
            file.parent().is_some_and(Path::is_dir)
        };
        let is_known =
            |project: &Path| opened.iter().any(|known| known == project) || has_chats(project);
        let home = std::env::home_dir().map(|home| canonicalize_project_path(&home));
        Self::in_project(folder, is_known, home.as_deref())
    }

    /// The nearest folder around `folder` that is a known project, or `folder` itself. A chat
    /// that was once started in the home folder does not make everything below it one project.
    fn in_project(folder: PathBuf, is_known: impl Fn(&Path) -> bool, home: Option<&Path>) -> Self {
        let is_wide = |path: &Path| path.parent().is_none() || Some(path) == home;
        let project = folder
            .ancestors()
            .find(|path| (*path == folder || !is_wide(path)) && is_known(path))
            .unwrap_or(&folder)
            .to_path_buf();
        Self { project, folder }
    }

    /// The folder of the agent, when it is not the one of the project.
    pub(crate) fn own_folder(&self) -> Option<PathBuf> {
        (self.folder != self.project).then(|| self.folder.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_belongs_to_the_nearest_known_project() {
        let home = Path::new("/home/me");
        for (folder, known, project) in [
            (
                "/home/me/shop/src/api",
                &["/home/me/shop"][..],
                "/home/me/shop",
            ),
            ("/home/me/shop", &["/home/me/shop"], "/home/me/shop"),
            (
                "/home/me/shop/web/src",
                &["/home/me/shop", "/home/me/shop/web"],
                "/home/me/shop/web",
            ),
            ("/home/me/new/src", &["/home/me/shop"], "/home/me/new/src"),
            // Neither the home folder nor the whole disk contain projects.
            ("/home/me/new", &["/home/me", "/"], "/home/me/new"),
            ("/home/me", &["/home/me"], "/home/me"),
            ("/", &["/"], "/"),
        ] {
            let is_known = |path: &Path| known.iter().any(|known| Path::new(known) == path);
            let place = Place::in_project(PathBuf::from(folder), is_known, Some(home));
            assert_eq!(place.project, Path::new(project), "{folder}");
            assert_eq!(place.folder, Path::new(folder));
            assert_eq!(place.own_folder().is_some(), folder != project, "{folder}");
        }
    }
}
