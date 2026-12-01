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

/// Key representing the workspace's primary (root) Git repository inside
/// [`WorkspaceGitPanelState`]. Submodules are keyed by their forward-slash path relative to the
/// root repository (e.g. `"packages/shared"`).
pub const ROOT_REPO_KEY: &str = "";

/// Persisted per-workspace Git sidebar layout: collapsed repositories, collapsed drawers
/// (`STASHES` / `SUBMODULES`), and custom section display order.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceGitPanelState {
    /// Custom display order of repository sections (`""` for root, relative path for submodules).
    /// Repositories not listed here appear after listed ones in their default order.
    pub repo_order: Vec<String>,
    /// Repository keys whose section is collapsed in the multi-repo Source Control view.
    pub collapsed_repos: Vec<String>,
    /// Repository keys whose `STASHES (n)` drawer is collapsed.
    pub collapsed_stashes: Vec<String>,
    /// Repository keys whose inline `SUBMODULES (n)` group is collapsed.
    pub collapsed_submodules: Vec<String>,
}

impl WorkspaceGitPanelState {
    /// Returns `true` when every saved preference is empty (no custom order or collapsed state).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.repo_order.is_empty()
            && self.collapsed_repos.is_empty()
            && self.collapsed_stashes.is_empty()
            && self.collapsed_submodules.is_empty()
    }

    /// Returns whether the repository section `key` is collapsed.
    #[must_use]
    pub fn is_repo_collapsed(&self, key: &str) -> bool {
        self.collapsed_repos.iter().any(|entry| entry == key)
    }

    /// Sets the collapsed state for repository section `key`.
    pub fn set_repo_collapsed(&mut self, key: &str, collapsed: bool) {
        set_key_membership(&mut self.collapsed_repos, key, collapsed);
    }

    /// Returns whether the `STASHES` drawer inside repository `key` is collapsed.
    #[must_use]
    pub fn is_stashes_collapsed(&self, key: &str) -> bool {
        self.collapsed_stashes.iter().any(|entry| entry == key)
    }

    /// Sets the collapsed state for the `STASHES` drawer inside repository `key`.
    pub fn set_stashes_collapsed(&mut self, key: &str, collapsed: bool) {
        set_key_membership(&mut self.collapsed_stashes, key, collapsed);
    }

    /// Returns whether the inline `SUBMODULES` group inside repository `key` is collapsed.
    #[must_use]
    pub fn is_submodules_collapsed(&self, key: &str) -> bool {
        self.collapsed_submodules.iter().any(|entry| entry == key)
    }

    /// Sets the collapsed state for the inline `SUBMODULES` group inside repository `key`.
    pub fn set_submodules_collapsed(&mut self, key: &str, collapsed: bool) {
        set_key_membership(&mut self.collapsed_submodules, key, collapsed);
    }

    /// Stably orders `items` so keys recorded in [`Self::repo_order`] appear first in their saved
    /// sequence, followed by any unlisted items in their original default order.
    pub fn sort_by_order<T>(&self, items: &mut [T], key_of: impl Fn(&T) -> &str) {
        if self.repo_order.is_empty() {
            return;
        }
        items.sort_by_key(|item| {
            let key = key_of(item);
            self.repo_order
                .iter()
                .position(|saved| saved == key)
                .unwrap_or(usize::MAX)
        });
    }

    /// Moves `source_key` to the slot currently occupied by `target_key` among `visible_keys`,
    /// preserving any hidden repositories' relative positions in [`Self::repo_order`].
    ///
    /// Returns `true` when the order actually changed.
    pub fn move_repo_to_target(
        &mut self,
        visible_keys: &[String],
        source_key: &str,
        target_key: &str,
    ) -> bool {
        if source_key == target_key {
            return false;
        }
        let Some(from_idx) = visible_keys.iter().position(|k| k == source_key) else {
            return false;
        };
        let Some(to_idx) = visible_keys.iter().position(|k| k == target_key) else {
            return false;
        };
        let mut reordered = visible_keys.to_vec();
        let moved = reordered.remove(from_idx);
        reordered.insert(to_idx, moved);
        self.apply_visible_order(&reordered);
        true
    }

    /// Moves `key` up (`delta = -1`) or down (`delta = 1`) among `visible_keys`.
    ///
    /// Returns `true` when the order actually changed.
    pub fn move_repo_by_delta(&mut self, visible_keys: &[String], key: &str, delta: isize) -> bool {
        let Some(from_idx) = visible_keys.iter().position(|k| k == key) else {
            return false;
        };
        let Some(to_idx) = from_idx.checked_add_signed(delta) else {
            return false;
        };
        if to_idx >= visible_keys.len() || to_idx == from_idx {
            return false;
        }
        let mut reordered = visible_keys.to_vec();
        let moved = reordered.remove(from_idx);
        reordered.insert(to_idx, moved);
        self.apply_visible_order(&reordered);
        true
    }

    /// Merges the newly ordered `visible_keys` into [`Self::repo_order`] while retaining any
    /// previously saved hidden repository keys afterward.
    fn apply_visible_order(&mut self, visible_keys: &[String]) {
        let mut merged = Vec::with_capacity(visible_keys.len() + self.repo_order.len());
        for key in visible_keys {
            if !merged.iter().any(|existing| existing == key) {
                merged.push(key.clone());
            }
        }
        for old_key in &self.repo_order {
            if !merged.iter().any(|existing| existing == old_key) {
                merged.push(old_key.clone());
            }
        }
        self.repo_order = merged;
    }
}

fn set_key_membership(list: &mut Vec<String>, key: &str, present: bool) {
    if present {
        if !list.iter().any(|entry| entry == key) {
            list.push(key.to_owned());
        }
    } else {
        list.retain(|entry| entry != key);
    }
}

#[cfg(test)]
mod tests {
    use super::{GitSettings, PostCommitCommand, ROOT_REPO_KEY, WorkspaceGitPanelState};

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

    #[test]
    fn workspace_git_panel_state_persists_collapse_flags_and_custom_order()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut state = WorkspaceGitPanelState::default();
        assert!(state.is_empty());

        state.set_repo_collapsed("packages/ui", true);
        state.set_stashes_collapsed(ROOT_REPO_KEY, true);
        state.set_submodules_collapsed(ROOT_REPO_KEY, true);
        assert!(!state.is_empty());
        assert!(state.is_repo_collapsed("packages/ui"));
        assert!(!state.is_repo_collapsed(ROOT_REPO_KEY));
        assert!(state.is_stashes_collapsed(ROOT_REPO_KEY));
        assert!(state.is_submodules_collapsed(ROOT_REPO_KEY));

        // Dragging `packages/ui` onto root moves it to index 0; hidden keys stay remembered.
        state.repo_order = vec![
            ROOT_REPO_KEY.to_owned(),
            String::from("packages/hidden"),
            String::from("packages/ui"),
        ];
        let visible = vec![
            ROOT_REPO_KEY.to_owned(),
            String::from("packages/ui"),
            String::from("packages/api"),
        ];
        assert!(state.move_repo_to_target(&visible, "packages/ui", ROOT_REPO_KEY));
        assert_eq!(
            state.repo_order,
            vec!["packages/ui", "", "packages/api", "packages/hidden"]
        );

        let mut items = vec!["", "packages/api", "packages/new", "packages/ui"];
        state.sort_by_order(&mut items, |item| item);
        assert_eq!(
            items,
            vec!["packages/ui", "", "packages/api", "packages/new"]
        );

        // Delta move shifts `packages/api` up by one slot.
        let visible_after = vec![
            String::from("packages/ui"),
            ROOT_REPO_KEY.to_owned(),
            String::from("packages/api"),
        ];
        assert!(state.move_repo_by_delta(&visible_after, "packages/api", -1));
        assert_eq!(
            state.repo_order,
            vec!["packages/ui", "packages/api", "", "packages/hidden"]
        );
        assert!(!state.move_repo_by_delta(&visible_after, "packages/ui", -1));

        // TOML roundtrip preserves everything cleanly.
        let encoded = toml::to_string(&state)?;
        let decoded: WorkspaceGitPanelState = toml::from_str(&encoded)?;
        assert_eq!(decoded, state);

        // Clearing flags removes them cleanly.
        state.set_repo_collapsed("packages/ui", false);
        assert!(!state.is_repo_collapsed("packages/ui"));
        Ok(())
    }
}
