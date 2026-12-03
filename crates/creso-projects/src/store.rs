//! Persistent Project Manager store (`projects.toml`).
//!
//! Inspired by the VS Code Project Manager workflow: users can drag folders into
//! CresoEdit or add them via dialog, pin favorites, rename projects, and restore
//! each project's open tabs and expanded directories when switching back.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use creso_core::atomic_write;
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::ProjectError;

/// Default filename used inside the platform application config directory.
const PROJECTS_FILE_NAME: &str = "projects.toml";

/// Cap on remembered Project Search values per field.
const MAX_SEARCH_HISTORY: usize = 50;
/// Max UTF-8 bytes kept for one Project Search history or field value.
const MAX_SEARCH_HISTORY_ENTRY_BYTES: usize = 512;
/// Number of recent commit messages kept for each repository.
const MAX_COMMIT_HISTORY: usize = 50;

/// Per-project Project Search sidebar state (last fields + ↑/↓ history).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSearchSession {
    /// Last "Find in Project" query.
    pub query: String,
    /// Last "Files to include" pattern.
    pub include: String,
    /// Last "Files to exclude" pattern.
    pub exclude: String,
    /// Recent queries (newest last).
    pub query_history: Vec<String>,
    /// Recent include patterns (newest last).
    pub include_history: Vec<String>,
    /// Recent exclude patterns (newest last).
    pub exclude_history: Vec<String>,
}

impl ProjectSearchSession {
    /// Clips field values and history lists to safe sizes.
    pub fn clamp(&mut self) {
        self.query = clip_search_entry(&self.query);
        self.include = clip_search_entry(&self.include);
        self.exclude = clip_search_entry(&self.exclude);
        clamp_history_list(&mut self.query_history);
        clamp_history_list(&mut self.include_history);
        clamp_history_list(&mut self.exclude_history);
    }
}

/// A single saved project managed by CresoEdit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectEntry {
    /// Display name shown in the Project Manager and sidebar header.
    pub name: String,
    /// Canonical root directory of the project.
    pub root_path: PathBuf,
    /// Whether the project is pinned as a favorite at the top of the list.
    #[serde(default)]
    pub pinned: bool,
    /// Optional user-defined tags for filtering.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Unix timestamp (seconds) when the project was last opened.
    #[serde(default)]
    pub last_opened_unix: u64,
    /// File paths that were open in tabs when the user last left this project.
    #[serde(default)]
    pub open_files: Vec<PathBuf>,
    /// Directories that were expanded in the file tree sidebar.
    #[serde(default)]
    pub expanded_dirs: Vec<PathBuf>,
    /// Last Project Search fields and ↑/↓ history for this workspace.
    #[serde(default)]
    pub search: ProjectSearchSession,
}

impl ProjectEntry {
    /// Returns `true` if the project root directory still exists on disk.
    pub fn exists_on_disk(&self) -> bool {
        self.root_path.is_dir()
    }
}

/// On-disk schema wrapper for `projects.toml`.
#[derive(Debug, Default, Serialize, Deserialize)]
struct StoredProjectsFile {
    #[serde(default)]
    active_project: Option<PathBuf>,
    #[serde(default)]
    projects: Vec<ProjectEntry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    commit_messages: BTreeMap<PathBuf, Vec<String>>,
}

/// In-memory and persisted catalog of saved projects.
#[derive(Debug, Clone)]
pub struct ProjectStore {
    store_path: PathBuf,
    active_project: Option<PathBuf>,
    projects: Vec<ProjectEntry>,
    commit_messages: BTreeMap<PathBuf, Vec<String>>,
}

impl ProjectStore {
    /// Resolves the default platform config path (`~/Library/Application Support/cresoedit/projects.toml` on macOS).
    pub fn default_store_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cresoedit")
            .join(PROJECTS_FILE_NAME)
    }

    /// Loads the project catalog from `store_path`, returning an empty store if the file does not exist yet.
    ///
    /// # Errors
    ///
    /// Returns [`ProjectError`] if reading or parsing an existing file fails.
    pub fn load(store_path: PathBuf) -> Result<Self, ProjectError> {
        if !store_path.exists() {
            return Ok(Self {
                store_path,
                active_project: None,
                projects: Vec::new(),
                commit_messages: BTreeMap::new(),
            });
        }

        let raw = fs::read_to_string(&store_path)?;
        let parsed: StoredProjectsFile = toml::from_str(&raw)?;
        Ok(Self {
            store_path,
            active_project: parsed.active_project,
            projects: parsed.projects,
            commit_messages: parsed.commit_messages,
        })
    }

    /// Loads the default store, falling back to an empty store if parsing fails (logging a warning).
    pub fn load_default_or_empty() -> Self {
        let path = Self::default_store_path();
        match Self::load(path.clone()) {
            Ok(store) => store,
            Err(err) => {
                warn!(path = %path.display(), ?err, "Failed to load projects.toml, starting fresh");
                Self {
                    store_path: path,
                    active_project: None,
                    projects: Vec::new(),
                    commit_messages: BTreeMap::new(),
                }
            }
        }
    }

    /// Persists the current catalog atomically to disk.
    ///
    /// # Errors
    ///
    /// Returns [`ProjectError`] if creating parent directories, serializing, or atomic writing fails.
    pub fn save(&self) -> Result<(), ProjectError> {
        if let Some(parent) = self.store_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let payload = StoredProjectsFile {
            active_project: self.active_project.clone(),
            projects: self.projects.clone(),
            commit_messages: self.commit_messages.clone(),
        };
        let toml_text = toml::to_string_pretty(&payload)?;
        atomic_write(&self.store_path, toml_text.as_bytes())?;
        Ok(())
    }

    /// Returns the path of the backing `projects.toml` file.
    pub fn store_path(&self) -> &Path {
        &self.store_path
    }

    /// Returns the currently active project path, if any.
    pub fn active_project_path(&self) -> Option<&Path> {
        self.active_project.as_deref()
    }

    /// Returns remembered messages (newest last) for a Git repository root.
    ///
    /// Lookup accepts either the canonical path or the raw path used when the
    /// message was stored (symlink / non-canonical roots).
    #[must_use]
    pub fn commit_messages(&self, repo_root: &Path) -> &[String] {
        let canonical = canonicalize_or_owned(repo_root);
        self.commit_messages
            .get(&canonical)
            .or_else(|| {
                if canonical == repo_root {
                    None
                } else {
                    self.commit_messages.get(repo_root)
                }
            })
            .map_or(&[], Vec::as_slice)
    }

    /// Records a successful commit message for a Git repository root.
    ///
    /// Keys are canonicalized so later ↑/↓ lookup matches after project reopen.
    /// Returns whether history changed. Reusing an older message moves it to the end.
    pub fn remember_commit_message(&mut self, repo_root: &Path, message: &str) -> bool {
        let message = message.trim_end();
        if message.is_empty() {
            return false;
        }
        let key = canonicalize_or_owned(repo_root);
        // Migrate any non-canonical duplicate key into the canonical slot.
        if key != repo_root
            && let Some(previous) = self.commit_messages.remove(repo_root)
        {
            let entries = self.commit_messages.entry(key.clone()).or_default();
            for entry in previous {
                if entries.last().is_some_and(|last| last == &entry) {
                    continue;
                }
                entries.retain(|existing| existing != &entry);
                entries.push(entry);
            }
        }
        let entries = self.commit_messages.entry(key).or_default();
        if entries.last().is_some_and(|last| last == message) {
            return false;
        }
        entries.retain(|entry| entry != message);
        entries.push(message.to_owned());
        let excess = entries.len().saturating_sub(MAX_COMMIT_HISTORY);
        entries.drain(..excess);
        true
    }

    /// Looks up a saved project by root path.
    pub fn get(&self, root_path: &Path) -> Option<&ProjectEntry> {
        let normalized = canonicalize_or_owned(root_path);
        self.projects
            .iter()
            .find(|entry| canonicalize_or_owned(&entry.root_path) == normalized)
    }

    /// Returns all saved projects sorted by: pinned first, then most recently opened, then name.
    pub fn sorted_projects(&self) -> Vec<&ProjectEntry> {
        let mut refs: Vec<&ProjectEntry> = self.projects.iter().collect();
        refs.sort_by(|left, right| {
            right
                .pinned
                .cmp(&left.pinned)
                .then_with(|| Reverse(left.last_opened_unix).cmp(&Reverse(right.last_opened_unix)))
                .then_with(|| {
                    left.name
                        .to_ascii_lowercase()
                        .cmp(&right.name.to_ascii_lowercase())
                })
        });
        refs
    }

    /// Filters saved projects by a case-insensitive substring match against name, path, or tags.
    pub fn filter_projects(&self, query: &str) -> Vec<&ProjectEntry> {
        let trimmed = query.trim().to_ascii_lowercase();
        let sorted = self.sorted_projects();
        if trimmed.is_empty() {
            return sorted;
        }
        sorted
            .into_iter()
            .filter(|entry| {
                entry.name.to_ascii_lowercase().contains(&trimmed)
                    || entry
                        .root_path
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .contains(&trimmed)
                    || entry
                        .tags
                        .iter()
                        .any(|tag| tag.to_ascii_lowercase().contains(&trimmed))
            })
            .collect()
    }

    /// Registers a directory as a saved project (or updates its timestamp if already saved)
    /// and sets it as the active project.
    ///
    /// # Errors
    ///
    /// Returns [`ProjectError::InvalidDirectory`] if `dir` does not exist or is not a folder.
    pub fn add_or_open(&mut self, dir: &Path) -> Result<ProjectEntry, ProjectError> {
        if !dir.is_dir() {
            return Err(ProjectError::InvalidDirectory(dir.to_path_buf()));
        }

        let canonical = canonicalize_or_owned(dir);
        let now = current_unix_seconds();

        if let Some(existing) = self
            .projects
            .iter_mut()
            .find(|entry| canonicalize_or_owned(&entry.root_path) == canonical)
        {
            existing.last_opened_unix = now;
            let cloned = existing.clone();
            self.active_project = Some(canonical);
            return Ok(cloned);
        }

        let default_name = canonical
            .file_name()
            .and_then(|name| name.to_str())
            .map_or_else(|| canonical.display().to_string(), ToOwned::to_owned);

        let entry = ProjectEntry {
            name: default_name,
            root_path: canonical.clone(),
            pinned: false,
            tags: Vec::new(),
            last_opened_unix: now,
            open_files: Vec::new(),
            expanded_dirs: Vec::new(),
            search: ProjectSearchSession::default(),
        };
        self.projects.push(entry.clone());
        self.active_project = Some(canonical);
        Ok(entry)
    }

    /// Toggles the pinned/favorite status of the project at `root_path`.
    pub fn toggle_pin(&mut self, root_path: &Path) -> bool {
        let normalized = canonicalize_or_owned(root_path);
        if let Some(entry) = self
            .projects
            .iter_mut()
            .find(|entry| canonicalize_or_owned(&entry.root_path) == normalized)
        {
            entry.pinned = !entry.pinned;
            return true;
        }
        false
    }

    /// Renames a saved project, returning `true` if updated.
    pub fn rename(&mut self, root_path: &Path, new_name: &str) -> bool {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return false;
        }
        let normalized = canonicalize_or_owned(root_path);
        if let Some(entry) = self
            .projects
            .iter_mut()
            .find(|entry| canonicalize_or_owned(&entry.root_path) == normalized)
        {
            trimmed.clone_into(&mut entry.name);
            return true;
        }
        false
    }

    /// Removes a project from the saved catalog (does NOT delete files on disk).
    pub fn remove(&mut self, root_path: &Path) -> bool {
        let normalized = canonicalize_or_owned(root_path);
        let before = self.projects.len();
        self.projects
            .retain(|entry| canonicalize_or_owned(&entry.root_path) != normalized);
        if self
            .active_project
            .as_deref()
            .is_some_and(|active| canonicalize_or_owned(active) == normalized)
        {
            self.active_project = None;
        }
        self.projects.len() < before
    }

    /// Persists open tabs, expanded directories, and Project Search state for a saved project.
    ///
    /// Returns `true` if any stored field changed, so callers can skip redundant disk writes.
    pub fn update_session(
        &mut self,
        root_path: &Path,
        open_files: Vec<PathBuf>,
        expanded_dirs: Vec<PathBuf>,
        mut search: ProjectSearchSession,
    ) -> bool {
        search.clamp();
        let normalized = canonicalize_or_owned(root_path);
        if let Some(entry) = self
            .projects
            .iter_mut()
            .find(|entry| canonicalize_or_owned(&entry.root_path) == normalized)
        {
            if entry.open_files == open_files
                && entry.expanded_dirs == expanded_dirs
                && entry.search == search
            {
                return false;
            }
            entry.open_files = open_files;
            entry.expanded_dirs = expanded_dirs;
            entry.search = search;
            return true;
        }
        false
    }
}

fn clip_search_entry(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.len() <= MAX_SEARCH_HISTORY_ENTRY_BYTES {
        return trimmed.to_owned();
    }
    let mut end = MAX_SEARCH_HISTORY_ENTRY_BYTES;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed.get(..end).unwrap_or("").to_owned()
}

fn clamp_history_list(entries: &mut Vec<String>) {
    for entry in entries.iter_mut() {
        *entry = clip_search_entry(entry);
    }
    entries.retain(|entry| !entry.is_empty());
    if entries.len() > MAX_SEARCH_HISTORY {
        let drop_count = entries.len() - MAX_SEARCH_HISTORY;
        entries.drain(..drop_count);
    }
}

fn canonicalize_or_owned(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn current_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use tempfile::tempdir;

    use super::{MAX_COMMIT_HISTORY, ProjectStore};

    #[test]
    fn commit_messages_survive_reload_and_are_separate_for_each_repo() -> Result<(), Box<dyn Error>>
    {
        let temp = tempdir()?;
        let store_path = temp.path().join("projects.toml");
        let repo = temp.path().join("repo");
        let submodule = repo.join("vendor/library");
        fs::write(&store_path, "projects = []\n")?;
        let mut store = ProjectStore::load(store_path.clone())?;
        assert_eq!(store.commit_messages(&repo), &[] as &[String]);
        assert!(!store.remember_commit_message(&repo, "  "));
        let message = "Add feature\n\nExplain why it matters.";
        assert!(store.remember_commit_message(&repo, message));
        assert!(store.remember_commit_message(&repo, "Fix bug"));
        assert!(store.remember_commit_message(&repo, message));
        assert!(!store.remember_commit_message(&repo, message));
        assert!(store.remember_commit_message(&submodule, "Update library"));
        store.save()?;

        let store = ProjectStore::load(store_path)?;
        assert_eq!(store.commit_messages(&repo), ["Fix bug", message]);
        assert_eq!(store.commit_messages(&submodule), ["Update library"]);
        Ok(())
    }

    #[test]
    fn commit_message_history_merges_legacy_path_in_order() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;
        let repo = temp.path().join("repo");
        fs::create_dir(&repo)?;
        let repo = repo.canonicalize()?;
        let legacy_path = repo.join("..").join("repo");
        store.commit_messages.insert(
            repo.clone(),
            ["Existing message", "Repeated message"]
                .map(String::from)
                .to_vec(),
        );
        store.commit_messages.insert(
            legacy_path.clone(),
            ["Legacy message", "Repeated message"]
                .map(String::from)
                .to_vec(),
        );

        assert!(store.remember_commit_message(&legacy_path, "New message"));
        assert!(!store.commit_messages.contains_key(&legacy_path));
        assert_eq!(
            store.commit_messages(&repo),
            [
                "Existing message",
                "Legacy message",
                "Repeated message",
                "New message"
            ]
        );
        Ok(())
    }

    #[test]
    fn commit_message_history_keeps_the_most_recent_entries() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;
        let repo = temp.path();
        for i in 0..=MAX_COMMIT_HISTORY {
            assert!(store.remember_commit_message(repo, &format!("Message {i}")));
        }
        let messages = store.commit_messages(repo);
        assert_eq!(messages.len(), MAX_COMMIT_HISTORY);
        assert_eq!(messages.first().map(String::as_str), Some("Message 1"));
        Ok(())
    }

    #[test]
    fn add_pin_persist_and_reload_projects() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let store_path = temp.path().join("config").join("projects.toml");
        let proj_a = temp.path().join("alpha");
        let proj_b = temp.path().join("beta");
        fs::create_dir_all(&proj_a)?;
        fs::create_dir_all(&proj_b)?;

        let mut store = ProjectStore::load(store_path.clone())?;
        store.add_or_open(&proj_a)?;
        store.add_or_open(&proj_b)?;
        assert!(store.toggle_pin(&proj_a));
        assert!(store.rename(&proj_a, "Alpha Core"));
        store.update_session(
            &proj_a,
            vec![proj_a.join("main.rs")],
            vec![proj_a.join("src")],
            super::ProjectSearchSession {
                query: String::from("TODO"),
                include: String::from("*.rs"),
                exclude: String::from("target"),
                query_history: vec![String::from("FIXME"), String::from("TODO")],
                include_history: vec![String::from("*.rs")],
                exclude_history: Vec::new(),
            },
        );
        store.save()?;

        let reloaded = ProjectStore::load(store_path)?;
        let sorted = reloaded.sorted_projects();
        assert_eq!(sorted.len(), 2);
        let first = sorted.first().ok_or("expected first project")?;
        assert_eq!(first.name, "Alpha Core");
        assert!(first.pinned);
        assert_eq!(first.open_files.len(), 1);
        assert_eq!(first.expanded_dirs.len(), 1);
        assert_eq!(first.search.query, "TODO");
        assert_eq!(first.search.query_history, vec!["FIXME", "TODO"]);

        let filtered = reloaded.filter_projects("alpha");
        assert_eq!(filtered.len(), 1);
        Ok(())
    }

    #[test]
    fn adding_file_instead_of_directory_fails() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let file = temp.path().join("notes.txt");
        fs::write(&file, "hello")?;

        let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;
        assert!(store.add_or_open(&file).is_err());
        Ok(())
    }

    #[test]
    fn removing_active_project_clears_active_pointer() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let proj = temp.path().join("demo");
        fs::create_dir_all(&proj)?;

        let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;
        store.add_or_open(&proj)?;
        assert!(store.active_project_path().is_some());

        assert!(store.remove(&proj));
        assert!(store.active_project_path().is_none());
        assert_eq!(store.sorted_projects().len(), 0);
        Ok(())
    }

    #[test]
    fn update_session_reports_false_when_nothing_changed() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let proj = temp.path().join("demo");
        fs::create_dir_all(&proj)?;
        let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;
        store.add_or_open(&proj)?;

        let files = vec![proj.join("src/main.rs")];
        let dirs = vec![proj.join("src")];
        let search = super::ProjectSearchSession {
            query: String::from("needle"),
            ..super::ProjectSearchSession::default()
        };
        assert!(store.update_session(&proj, files.clone(), dirs.clone(), search.clone()));
        assert!(!store.update_session(&proj, files, dirs, search));
        Ok(())
    }
}
