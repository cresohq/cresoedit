//! Keeps settings that name project folders when such a folder is renamed.

use super::AppConfig;
use crate::FolderMove;

impl AppConfig {
    /// Rewrites every setting stored per project folder for `moved`. Returns whether any changed.
    pub fn follow_folder_move(&mut self, moved: &FolderMove) -> bool {
        let mut changed = false;
        for pinned in &mut self.remote.pinned_projects {
            changed |= moved.apply(pinned);
        }
        changed |= moved.apply(&mut self.remote.live_projects_folder);
        changed |= moved.apply_to_keys(&mut self.git_profile_bindings);
        changed |= moved.apply_to_keys(&mut self.git_panel_workspaces);
        changed |= moved.apply_to_keys(&mut self.extension_settings.projects);
        changed |= moved.apply_to_keys(&mut self.local_formatters);
        changed |= moved.apply_to_keys(&mut self.extension_status_hidden);
        changed
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    use super::AppConfig;
    use crate::formatter::LocalFormatterChoice;
    use crate::{FolderMove, WorkspaceGitPanelState};

    #[test]
    fn settings_of_the_project_follow_its_folder() {
        let old = String::from("/code/app");
        let mut config = AppConfig::default();
        config.remote.pinned_projects = vec![PathBuf::from("/code/app"), PathBuf::from("/other")];
        config.remote.live_projects_folder = PathBuf::from("/code/app/new");
        config
            .git_profile_bindings
            .insert(old.clone(), String::from("work"));
        config
            .git_panel_workspaces
            .insert(old.clone(), WorkspaceGitPanelState::default());
        config
            .extension_settings
            .projects
            .insert(old.clone(), BTreeMap::new());
        config
            .local_formatters
            .insert(old.clone(), LocalFormatterChoice::Allow);
        config
            .extension_status_hidden
            .insert(old, BTreeSet::from([String::from("ext/view")]));

        let moved = FolderMove::new("/code/app", "/code/shop");
        assert!(config.follow_folder_move(&moved));
        assert_eq!(
            config.remote.pinned_projects,
            [PathBuf::from("/code/shop"), PathBuf::from("/other")]
        );
        assert_eq!(
            config.remote.live_projects_folder,
            PathBuf::from("/code/shop/new")
        );
        assert_eq!(
            config.git_profile_bindings.get("/code/shop"),
            Some(&String::from("work"))
        );
        assert!(config.git_panel_workspaces.contains_key("/code/shop"));
        assert!(
            config
                .extension_settings
                .projects
                .contains_key("/code/shop")
        );
        // An earlier "Allow" must not apply to another folder that gets the old name.
        assert_eq!(
            config.local_formatters,
            BTreeMap::from([(String::from("/code/shop"), LocalFormatterChoice::Allow)])
        );
        assert!(config.extension_status_hidden.contains_key("/code/shop"));
        assert!(!config.follow_folder_move(&moved));
    }
}
