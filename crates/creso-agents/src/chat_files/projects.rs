//! Which projects have saved chats. The name of a project's folder is a hash of its path, so the
//! path comes from the folders its agents worked in.

use std::path::{Path, PathBuf};

use super::{ChatFiles, ChatFilesError, disk, file, is_chat_file_name, project_key};

impl ChatFiles {
    /// The projects with chats in the chat folder `dir`, in no order. Only reads, so another
    /// program may have the folder open. A project whose chats all worked elsewhere is missing.
    ///
    /// # Errors
    ///
    /// Returns an error when the folder cannot be read.
    pub fn projects(dir: &Path) -> Result<Vec<PathBuf>, ChatFilesError> {
        let projects = disk::entries(&dir.join("projects"))?;
        Ok(projects
            .iter()
            .filter_map(|folder| project_of(folder))
            .collect())
    }
}

fn project_of(folder: &Path) -> Option<PathBuf> {
    let key = folder.file_name()?.to_str()?;
    let chats = disk::entries(folder)
        .inspect_err(|err| tracing::warn!(%err, "Could not read the chats of a project"))
        .ok()?;
    chats.iter().find_map(|chat| {
        if !is_chat_file_name(chat.file_name()?.to_str()?) {
            return None;
        }
        // A damaged file is up to the program that writes here.
        let header = file::read_header(chat).ok()?;
        let worked_in = Path::new(header.chat.get("cwd")?.as_str()?);
        let project = worked_in
            .ancestors()
            .find(|path| project_key(path) == key)?;
        Some(project.to_path_buf())
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::tests::{TestResult, chat};
    use super::*;

    #[test]
    fn a_project_is_found_by_the_folder_of_a_chat() -> TestResult {
        let dir = tempfile::tempdir()?;
        assert_eq!(ChatFiles::projects(dir.path())?, [] as [PathBuf; 0]);
        let mut files = ChatFiles::open(dir.path())?;
        for (project, folder) in [
            ("/work/shop", "/work/shop/src/api"),
            ("/work/blog", "/work/blog"),
            // Nothing tells the path of this one.
            ("/work/lost", "/elsewhere/tree"),
        ] {
            let mut chat = chat(project, &["hello"]);
            chat.cwd = folder.into();
            files.save(Path::new(project), &chat)?;
        }
        files.save(Path::new("/work/gone"), &chat("gone", &["hello"]))?;
        files.delete(Path::new("/work/gone"), "gone")?;
        fs::create_dir(dir.path().join("projects/other"))?;
        let mut found = ChatFiles::projects(dir.path())?;
        found.sort();
        assert_eq!(found, ["/work/blog", "/work/shop"].map(PathBuf::from));
        Ok(())
    }
}
