//! Moves what CresoEdit stores for a project on disk. GPUI-free; runs on the background executor.

use std::fmt::Display;
use std::path::PathBuf;

use creso_core::FolderMove;
use creso_history::HistoryStore;
use creso_pilot::PilotStore;
use creso_projects::environments::EnvironmentStore;
use tracing::warn;

/// The folders that hold the data of every project.
pub(super) struct DataDirs {
    history: PathBuf,
    pilot: PathBuf,
    environments: PathBuf,
}

impl Default for DataDirs {
    fn default() -> Self {
        Self {
            history: crate::local_history::LocalHistory::data_root(),
            pilot: creso_core::paths::pilot_dir(),
            environments: EnvironmentStore::default_base(),
        }
    }
}

/// The folders of Creso Pilot, where chats may run, as they move with `projects`.
pub(super) fn pilot_folders(projects: &[FolderMove], dirs: &DataDirs) -> Vec<FolderMove> {
    let dir = |project| {
        PilotStore::in_base(&dirs.pilot, project)
            .dir()
            .to_path_buf()
    };
    let folders = projects
        .iter()
        .map(|project| FolderMove::new(dir(project.from()), dir(project.to())));
    folders.collect()
}

/// Moves the data of `projects` (the renamed project and saved projects inside it) after their
/// common `folder` was renamed. Returns whether everything moved; failures are logged.
pub(super) fn move_project_data(
    folder: &FolderMove,
    projects: &[FolderMove],
    dirs: &DataDirs,
) -> bool {
    let mut complete = true;
    let mut check = |what: &str, result: Result<(), &dyn Display>| {
        if let Err(err) = result {
            warn!(%err, what, "Data of a renamed project stayed behind");
            complete = false;
        }
    };

    // Worktrees and chats of Creso Pilot are in its folder, which is named after the project.
    let mut folders = vec![folder.clone()];
    for project in projects {
        let from = PilotStore::in_base(&dirs.pilot, project.from());
        let to = PilotStore::in_base(&dirs.pilot, project.to());
        match to.take_over(&from) {
            Ok(true) => folders.push(FolderMove::new(from.dir(), to.dir())),
            Ok(false) => {}
            Err(err) => check("pilot", Err(&err)),
        }
    }
    for project in projects {
        let environments = EnvironmentStore::in_base(&dirs.environments, project.to()).take_over(
            &EnvironmentStore::in_base(&dirs.environments, project.from()),
        );
        if let Err(err) = environments {
            check("environments", Err(&err));
        }
        if let Err(err) = HistoryStore::follow_folder_move(&dirs.history, project) {
            check("history", Err(&err));
        }
        if let Err(err) = creso_git::reconnect_moved_worktrees(project, &folders) {
            check("worktrees", Err(&err));
        }
    }
    complete
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use creso_core::FolderMove;
    use creso_pilot::PilotStore;
    use creso_projects::environments::EnvironmentStore;

    use super::{DataDirs, move_project_data};

    #[test]
    fn data_of_the_project_and_of_projects_inside_it_moves() -> Result<(), Box<dyn Error>> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().canonicalize()?;
        let dirs = DataDirs {
            history: base.join("history"),
            pilot: base.join("pilot"),
            environments: base.join("environments"),
        };
        let folder = FolderMove::new(base.join("old"), base.join("new"));
        let nested = FolderMove::new(base.join("old/in"), base.join("new/in"));
        fs::create_dir_all(nested.to())?;

        let pilot = PilotStore::in_base(&dirs.pilot, folder.from());
        fs::create_dir_all(pilot.dir())?;
        fs::write(pilot.workflow_path(), "Do it")?;
        let environments = EnvironmentStore::in_base(&dirs.environments, nested.from());
        fs::create_dir_all(environments.dir())?;
        fs::write(environments.dir().join("environments.json"), "{}")?;

        assert!(move_project_data(
            &folder,
            &[folder.clone(), nested.clone()],
            &dirs
        ));

        let moved = PilotStore::in_base(&dirs.pilot, folder.to());
        assert_eq!(moved.load_workflow()?.as_deref(), Some("Do it"));
        assert!(!pilot.dir().exists());
        assert!(
            EnvironmentStore::in_base(&dirs.environments, nested.to())
                .dir()
                .join("environments.json")
                .is_file()
        );
        // Nothing left to move: that is fine, too.
        assert!(move_project_data(&folder, &[folder.clone(), nested], &dirs));
        Ok(())
    }
}
