//! Keeps the choices of a project when its folder is renamed.

use creso_core::FolderMove;

use super::AgentProfilesConfig;

impl AgentProfilesConfig {
    /// Moves the per-project approval mode, models, and options along with a renamed folder.
    /// Returns whether any changed.
    pub fn follow_folder_move(&mut self, moved: &FolderMove) -> bool {
        moved.apply_to_keys(&mut self.workspace_prefs)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use creso_core::FolderMove;

    use crate::{AgentProfilesConfig, ApprovalMode};

    #[test]
    fn the_approval_mode_follows_the_folder() {
        let mut config = AgentProfilesConfig {
            approval_mode: ApprovalMode::AutoApprove,
            ..AgentProfilesConfig::default()
        };
        let (old, new) = (Path::new("/creso-test/app"), Path::new("/creso-test/shop"));
        config.set_approval_mode_for_workspace(old, ApprovalMode::Ask);

        let moved = FolderMove::new(old, new);
        assert!(config.follow_folder_move(&moved));
        assert!(!config.follow_folder_move(&moved));
        assert_eq!(config.approval_mode_for_workspace(new), ApprovalMode::Ask);
        // A later folder with the old name starts with the default again.
        assert_eq!(
            config.approval_mode_for_workspace(old),
            ApprovalMode::AutoApprove
        );
    }
}
