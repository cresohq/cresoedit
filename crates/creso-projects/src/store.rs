//! Persistent Project Manager store (`projects.toml`).
//!
//! Inspired by the VS Code Project Manager workflow: users can drag folders into
//! CresoEdit or add them via dialog, pin favorites, rename projects, and restore
//! each project's open tabs and expanded directories when switching back.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use creso_core::clock::unix_secs;
use creso_core::sharing::keep_copy;
use creso_core::{EditorSession, atomic_write};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::ProjectError;

mod folder_move;
mod recovery;

/// Default filename used inside the platform application config directory.
const PROJECTS_FILE_NAME: &str = "projects.toml";

/// Cap on remembered Project Search values per field.
const MAX_SEARCH_HISTORY: usize = 50;
/// Max UTF-8 bytes kept for one Project Search history or field value.
const MAX_SEARCH_HISTORY_ENTRY_BYTES: usize = 512;
/// Number of recent commit messages kept for each repository.
const MAX_COMMIT_HISTORY: usize = 50;

/// Per-project search state: the Project Search sidebar (last fields, toggles, and ↑/↓
/// history) and the ↑/↓ history of Find in File and Find in Terminal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectSearchSession {
    /// Last "Find in Project" query.
    pub query: String,
    /// Last "Files to include" pattern.
    pub include: String,
    /// Last "Files to exclude" pattern.
    pub exclude: String,
    /// "Match case" toggle.
    pub case_sensitive: bool,
    /// "Regex" toggle: the query is a regular expression.
    pub regex: bool,
    /// "Whole word" toggle.
    pub whole_word: bool,
    /// Recent queries (newest last).
    pub query_history: Vec<String>,
    /// Recent include patterns (newest last).
    pub include_history: Vec<String>,
    /// Recent exclude patterns (newest last).
    pub exclude_history: Vec<String>,
    /// Recent Find in File queries, shared by every file of the project (newest last).
    pub find_history: Vec<String>,
    /// Recent Find in File replacements (newest last).
    pub replace_history: Vec<String>,
    /// Recent Find in Terminal queries, shared by every terminal tab (newest last).
    pub terminal_find_history: Vec<String>,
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
        clamp_history_list(&mut self.find_history);
        clamp_history_list(&mut self.replace_history);
        clamp_history_list(&mut self.terminal_find_history);
    }
}

/// The part of a [`ProjectEntry`] that follows the user's work in it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectSession {
    /// File paths open in tabs.
    pub open_files: Vec<PathBuf>,
    /// Directories expanded in the file tree sidebar.
    pub expanded_dirs: Vec<PathBuf>,
    /// Project Search fields and history.
    pub search: ProjectSearchSession,
    /// Split panes and file positions.
    pub editor: EditorSession,
}

/// A single saved project managed by CresoEdit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectEntry {
    /// Display name shown in the Project Manager and sidebar header.
    pub name: String,
    /// Canonical root directory of the project.
    pub root_path: PathBuf,
    /// Whether the project is pinned as a favorite at the top of the list.
    #[serde(default)]
    pub pinned: bool,
    /// Whether the user rarely needs the project, so that lists keep it out of the way.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub set_aside: bool,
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
    /// Split panes and each open file's caret and scroll position.
    #[serde(
        default,
        deserialize_with = "creso_core::lenient::value",
        skip_serializing_if = "EditorSession::is_empty"
    )]
    pub editor: EditorSession,
}

impl ProjectEntry {
    /// Whether the project at `root_path` can be opened: always for SSH projects. Checks the disk,
    /// so call it off the UI thread.
    pub fn root_exists(root_path: &Path) -> bool {
        creso_ssh::is_remote(root_path) || root_path.is_dir()
    }

    /// Whether the project lives on an SSH host.
    pub fn is_remote(&self) -> bool {
        creso_ssh::is_remote(&self.root_path)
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
    /// Set when `projects.toml` exists but could not be read, so saving would erase it.
    saving_disabled: bool,
}

impl ProjectStore {
    /// Resolves the default platform config path (`~/Library/Application Support/cresoedit/projects.toml` on macOS).
    pub fn default_store_path() -> PathBuf {
        creso_core::paths::config_base()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cresoedit")
            .join(PROJECTS_FILE_NAME)
    }

    /// Loads the project catalog from `store_path`, returning an empty store if the file does not exist yet.
    ///
    /// A project, commit history, or active project with an unexpected shape is skipped; the
    /// rest of the file still loads. Nothing is written to disk.
    ///
    /// # Errors
    ///
    /// Returns [`ProjectError`] if reading an existing file fails or it is not valid TOML.
    pub fn load(store_path: PathBuf) -> Result<Self, ProjectError> {
        let Some(raw) = read_store_file(&store_path)? else {
            return Ok(Self::empty(store_path));
        };
        let parsed = recovery::parse_lenient(&raw)?;
        Ok(Self::from_file(store_path, parsed.file))
    }

    /// Loads the default store; see [`Self::load_or_empty`].
    pub fn load_default_or_empty() -> Self {
        Self::load_or_empty(Self::default_store_path())
    }

    /// Loads `store_path` without failing, so a damaged file never costs the user their projects:
    ///
    /// - A file that is not TOML, or that had a value skipped while loading, is copied to a
    ///   `projects-recovery-*.toml` file beside it before the store can save over it.
    /// - When the file exists but cannot be read (for example a permission error), or the copy
    ///   cannot be written, the store starts empty and [`Self::save`] leaves the file alone.
    pub fn load_or_empty(store_path: PathBuf) -> Self {
        let raw = match read_store_file(&store_path) {
            Ok(Some(raw)) => raw,
            Ok(None) => return Self::empty(store_path),
            Err(err) => {
                warn!(
                    path = %store_path.display(),
                    ?err,
                    "Failed to read projects.toml, starting fresh without saving over it"
                );
                let mut store = Self::empty(store_path);
                store.saving_disabled = true;
                return store;
            }
        };
        let (file, damaged) = match recovery::parse_lenient(&raw) {
            Ok(parsed) => (parsed.file, parsed.damaged),
            Err(err) => {
                warn!(path = %store_path.display(), ?err, "Failed to parse projects.toml, starting fresh");
                (StoredProjectsFile::default(), true)
            }
        };
        let mut store = Self::from_file(store_path, file);
        if damaged
            && let Err(err) = keep_copy(&store.store_path, recovery::BACKUP_PREFIX, ".toml", &raw)
        {
            warn!(
                path = %store.store_path.display(),
                ?err,
                "Could not keep a copy of the damaged projects.toml; it will not be saved over"
            );
            store.saving_disabled = true;
        }
        store
    }

    fn empty(store_path: PathBuf) -> Self {
        Self::from_file(store_path, StoredProjectsFile::default())
    }

    fn from_file(store_path: PathBuf, file: StoredProjectsFile) -> Self {
        Self {
            store_path,
            active_project: file.active_project,
            projects: file.projects,
            commit_messages: file.commit_messages,
            saving_disabled: false,
        }
    }

    /// Persists the current catalog atomically to disk.
    ///
    /// Does nothing when [`Self::load_or_empty`] could not read the existing file, so it is
    /// never replaced by an empty catalog.
    ///
    /// # Errors
    ///
    /// Returns [`ProjectError`] if creating parent directories, serializing, or atomic writing fails.
    pub fn save(&self) -> Result<(), ProjectError> {
        if self.saving_disabled {
            warn!(path = %self.store_path.display(), "Not saving projects.toml: it could not be read at launch");
            return Ok(());
        }
        if let Some(parent) = self.store_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let payload = self.writable_payload();
        let toml_text = toml::to_string_pretty(&payload)?;
        atomic_write(&self.store_path, toml_text.as_bytes())?;
        Ok(())
    }

    /// The catalog as it is written to disk: TOML only stores UTF-8 paths, so projects,
    /// commit-message keys, tabs, and expanded directories with a non-UTF-8 path are left out
    /// instead of failing the whole file.
    fn writable_payload(&self) -> StoredProjectsFile {
        let projects = self
            .projects
            .iter()
            .filter(|entry| is_utf8(&entry.root_path))
            .map(|entry| {
                let mut entry = entry.clone();
                entry.open_files.retain(|path| is_utf8(path));
                entry.expanded_dirs.retain(|path| is_utf8(path));
                entry.editor.retain_utf8_paths();
                entry
            })
            .collect();
        let commit_messages = self
            .commit_messages
            .iter()
            .filter(|(root, _)| is_utf8(root))
            .map(|(root, messages)| (root.clone(), messages.clone()))
            .collect();
        StoredProjectsFile {
            active_project: self.active_project.clone().filter(|path| is_utf8(path)),
            projects,
            commit_messages,
        }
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
        self.add_or_open_with_status(dir).map(|(entry, _)| entry)
    }

    /// Like [`Self::add_or_open`], also returning `true` when the project was not known before.
    ///
    /// # Errors
    ///
    /// Returns [`ProjectError::InvalidDirectory`] if `dir` does not exist or is not a folder.
    pub fn add_or_open_with_status(
        &mut self,
        dir: &Path,
    ) -> Result<(ProjectEntry, bool), ProjectError> {
        let (entry, is_new) = self.saved_entry(dir)?;
        entry.last_opened_unix = unix_secs();
        let entry = entry.clone();
        self.active_project = Some(canonicalize_or_owned(dir));
        Ok((entry, is_new))
    }

    /// Registers a directory as a saved project without opening it.
    ///
    /// # Errors
    ///
    /// Returns [`ProjectError::InvalidDirectory`] if `dir` does not exist or is not a folder.
    pub fn add(&mut self, dir: &Path) -> Result<ProjectEntry, ProjectError> {
        self.saved_entry(dir).map(|(entry, _)| entry.clone())
    }

    /// The entry of the project at `dir`, added when it is not saved yet, and whether it was new.
    fn saved_entry(&mut self, dir: &Path) -> Result<(&mut ProjectEntry, bool), ProjectError> {
        if !creso_ssh::is_remote(dir) && !dir.is_dir() {
            return Err(ProjectError::InvalidDirectory(dir.to_path_buf()));
        }
        let canonical = canonicalize_or_owned(dir);
        let known = self
            .projects
            .iter()
            .position(|entry| canonicalize_or_owned(&entry.root_path) == canonical);
        let is_new = known.is_none();
        let index = known.unwrap_or(self.projects.len());
        if is_new {
            self.projects.push(ProjectEntry {
                name: default_project_name(&canonical),
                root_path: canonical,
                pinned: false,
                set_aside: false,
                tags: Vec::new(),
                last_opened_unix: unix_secs(),
                open_files: Vec::new(),
                expanded_dirs: Vec::new(),
                search: ProjectSearchSession::default(),
                editor: EditorSession::default(),
            });
        }
        let entry = self
            .projects
            .get_mut(index)
            .ok_or_else(|| ProjectError::InvalidDirectory(dir.to_path_buf()))?;
        Ok((entry, is_new))
    }

    /// Toggles the pinned/favorite status of the project at `root_path`. A pinned project is not
    /// set aside any more.
    pub fn toggle_pin(&mut self, root_path: &Path) -> bool {
        self.change(root_path, |entry| {
            entry.pinned = !entry.pinned;
            entry.set_aside &= !entry.pinned;
        })
    }

    /// Sets the project at `root_path` aside, or brings it back. Set aside, it is not pinned any
    /// more.
    pub fn toggle_set_aside(&mut self, root_path: &Path) -> bool {
        self.change(root_path, |entry| {
            entry.set_aside = !entry.set_aside;
            entry.pinned &= !entry.set_aside;
        })
    }

    /// Changes the saved project at `root_path`, returning `true` if there is one.
    fn change(&mut self, root_path: &Path, change: impl FnOnce(&mut ProjectEntry)) -> bool {
        let normalized = canonicalize_or_owned(root_path);
        if let Some(entry) = self
            .projects
            .iter_mut()
            .find(|entry| canonicalize_or_owned(&entry.root_path) == normalized)
        {
            change(entry);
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

    /// Persists open tabs, split layout, expanded directories, and Project Search state for a
    /// saved project.
    ///
    /// Returns `true` if any stored field changed, so callers can skip redundant disk writes.
    pub fn update_session(&mut self, root_path: &Path, session: ProjectSession) -> bool {
        let ProjectSession {
            open_files,
            expanded_dirs,
            mut search,
            editor,
        } = session;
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
                && entry.editor == editor
            {
                return false;
            }
            entry.open_files = open_files;
            entry.expanded_dirs = expanded_dirs;
            entry.search = search;
            entry.editor = editor;
            return true;
        }
        false
    }
}

fn clip_search_entry(value: &str) -> String {
    let trimmed = value.trim();
    let end = trimmed.floor_char_boundary(MAX_SEARCH_HISTORY_ENTRY_BYTES);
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

/// Whether `path` can be written to `projects.toml`.
fn is_utf8(path: &Path) -> bool {
    path.to_str().is_some()
}

fn canonicalize_or_owned(path: &Path) -> PathBuf {
    if creso_ssh::is_remote(path) {
        // Remote roots are resolved on the host when the project is added.
        return path.to_path_buf();
    }
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// The name a new project gets: the folder name, plus the host for remote projects.
fn default_project_name(root: &Path) -> String {
    let folder = root
        .file_name()
        .and_then(|name| name.to_str())
        .map_or_else(|| creso_ssh::display(root), ToOwned::to_owned);
    match creso_ssh::host_of(root) {
        Some(host) => format!("{folder} ({host})"),
        None => folder,
    }
}

/// Reads `projects.toml`, or `None` when it does not exist yet.
fn read_store_file(path: &Path) -> Result<Option<Vec<u8>>, ProjectError> {
    match fs::read(path) {
        Ok(raw) => Ok(Some(raw)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests;
