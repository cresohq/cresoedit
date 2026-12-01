//! Persistent Git behavior settings aligned with VS Code / Cursor's built-in Git extension.

use serde::{Deserialize, Serialize};

/// Action automatically executed right after a successful local commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostCommitCommand {
    /// Leave the commit local (default).
    #[default]
    None,
    /// Automatically push after committing.
    Push,
    /// Automatically sync (pull + push) after committing.
    Sync,
}

impl PostCommitCommand {
    /// Short label for UI buttons and settings controls.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "Commit",
            Self::Push => "Commit & Push",
            Self::Sync => "Commit & Sync",
        }
    }
}

/// User preferences controlling Git pull, push, sync, commit, and status-bar behavior.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Direct 1:1 mapping of VS Code / Cursor boolean Git settings in config.toml"
)]
pub struct GitSettings {
    /// Use `git pull --rebase` when running Sync.
    pub rebase_when_sync: bool,
    /// Automatically stash local modifications before pull/sync (`--autostash`).
    pub auto_stash: bool,
    /// Fetch all remotes before running pull or sync.
    pub fetch_on_pull: bool,
    /// Prune deleted remote-tracking branches on manual fetch (`--prune`).
    pub prune_on_fetch: bool,
    /// Fetch tags when pulling (`--tags`).
    pub pull_tags: bool,
    /// Push reachable annotated tags when syncing (`--follow-tags`).
    pub follow_tags_when_sync: bool,
    /// Ask for confirmation before synchronizing commits with the upstream remote.
    pub confirm_sync: bool,
    /// Stage all changes automatically when committing with nothing staged (Smart Commit).
    pub enable_smart_commit: bool,
    /// Prompt to stage all changes when committing with nothing staged.
    pub suggest_smart_commit: bool,
    /// Optional command automatically run after a successful commit.
    pub post_commit_command: PostCommitCommand,
    /// Suppress the warning shown when a branch appears to have been rebased before pull/sync.
    pub ignore_rebase_warning: bool,
    /// Allow Force Push actions in the overflow menu.
    pub allow_force_push: bool,
    /// Prefer `--force-with-lease` over unconditional `--force` when force-pushing.
    pub use_force_push_with_lease: bool,
    /// Show the clickable Sync / Publish button next to the branch in the bottom status bar.
    pub enable_status_bar_sync: bool,
    /// Show inline Git blame metadata (author, relative time, commit summary) at the end of the
    /// active cursor line in the editor.
    pub inline_blame: bool,
}

impl Default for GitSettings {
    fn default() -> Self {
        Self {
            rebase_when_sync: false,
            auto_stash: false,
            fetch_on_pull: false,
            prune_on_fetch: false,
            pull_tags: true,
            follow_tags_when_sync: false,
            confirm_sync: true,
            enable_smart_commit: false,
            suggest_smart_commit: true,
            post_commit_command: PostCommitCommand::None,
            ignore_rebase_warning: false,
            allow_force_push: false,
            use_force_push_with_lease: true,
            enable_status_bar_sync: true,
            inline_blame: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GitSettings, PostCommitCommand};

    #[test]
    fn defaults_match_vscode_cursor_conventions() {
        let settings = GitSettings::default();
        assert!(!settings.rebase_when_sync);
        assert!(!settings.auto_stash);
        assert!(settings.pull_tags);
        assert!(settings.confirm_sync);
        assert!(!settings.enable_smart_commit);
        assert!(settings.suggest_smart_commit);
        assert_eq!(settings.post_commit_command, PostCommitCommand::None);
        assert!(settings.use_force_push_with_lease);
        assert!(settings.enable_status_bar_sync);
        assert!(settings.inline_blame);
    }

    #[test]
    fn partial_toml_deserializes_with_defaults() -> Result<(), toml::de::Error> {
        let parsed: GitSettings = toml::from_str(
            r#"
            auto_stash = true
            confirm_sync = false
            post_commit_command = "sync"
            "#,
        )?;
        assert!(parsed.auto_stash);
        assert!(!parsed.confirm_sync);
        assert_eq!(parsed.post_commit_command, PostCommitCommand::Sync);
        assert!(parsed.pull_tags);
        assert!(parsed.suggest_smart_commit);
        assert!(parsed.enable_status_bar_sync);
        assert!(parsed.inline_blame);
        Ok(())
    }

    #[test]
    fn inline_blame_can_be_disabled_in_toml() -> Result<(), toml::de::Error> {
        let parsed: GitSettings = toml::from_str("inline_blame = false\n")?;
        assert!(!parsed.inline_blame);
        Ok(())
    }
}
