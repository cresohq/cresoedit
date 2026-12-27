//! Follows a renamed project folder in the project list.

use std::path::{Path, PathBuf};

use creso_core::FolderMove;

use super::ProjectStore;

impl ProjectStore {
    /// Roots of the saved projects at or inside `folder`.
    #[must_use]
    pub fn projects_within(&self, folder: &Path) -> Vec<PathBuf> {
        self.projects
            .iter()
            .filter(|entry| entry.root_path.starts_with(folder))
            .map(|entry| entry.root_path.clone())
            .collect()
    }

    /// Rewrites every stored path for `moved` and names the moved project after its new folder.
    /// An entry already saved for the new path (an earlier folder of that name) is dropped.
    pub fn follow_folder_move(&mut self, moved: &FolderMove) {
        self.projects.retain(|entry| {
            moved.affects(&entry.root_path) || !entry.root_path.starts_with(moved.to())
        });
        for entry in &mut self.projects {
            if entry.root_path == moved.from() {
                entry.name = super::default_project_name(moved.to());
            }
            moved.apply(&mut entry.root_path);
            for path in entry.open_files.iter_mut().chain(&mut entry.expanded_dirs) {
                moved.apply(path);
            }
            entry.editor.follow_folder_move(moved);
        }
        if let Some(active) = &mut self.active_project {
            moved.apply(active);
        }
        self.commit_messages = std::mem::take(&mut self.commit_messages)
            .into_iter()
            .map(|(root, messages)| (moved.rebase(&root).unwrap_or(root), messages))
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use creso_core::FolderMove;

    use super::{PathBuf, ProjectStore};
    use crate::ProjectSession;

    #[test]
    fn a_renamed_project_keeps_its_place_and_session() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let base = dir.path().canonicalize()?;
        let (old, new) = (base.join("old"), base.join("new"));
        let nested = old.join("nested");
        let file = old.join("main.rs");
        fs::create_dir_all(&nested)?;
        let mut store = ProjectStore::load(base.join("projects.toml"))?;
        store.add_or_open(&nested)?;
        store.add_or_open(&old)?;
        store.toggle_pin(&old);
        store.remember_commit_message(&old, "First");
        store.update_session(
            &old,
            ProjectSession {
                open_files: vec![file],
                ..ProjectSession::default()
            },
        );
        assert_eq!(store.projects_within(&old).len(), 2);

        fs::rename(&old, &new)?;
        store.follow_folder_move(&FolderMove::new(&old, &new));

        assert_eq!(store.projects_within(&old), Vec::<PathBuf>::new());
        assert_eq!(store.active_project_path(), Some(new.as_path()));
        assert_eq!(store.commit_messages(&new), ["First"]);
        let entry = store.get(&new).ok_or("renamed project is missing")?;
        assert_eq!(entry.name, "new");
        assert!(entry.pinned);
        assert_eq!(entry.open_files, [new.join("main.rs")]);
        let nested = store.get(&new.join("nested")).ok_or("nested is missing")?;
        assert_eq!(nested.name, "nested");
        Ok(())
    }
}
