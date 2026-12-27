//! Per-project saved tasks (`<project>/.cresoedit/tasks.toml`).
//!
//! A task is a named shell command line with an optional working directory and extra
//! environment variables. This module owns the task model, (de)serialisation, validation, and
//! the conversion between the on-disk model and the editable form used by the UI.

mod io_lock;

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use creso_core::{CoreError, atomic_write};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use io_lock::{TaskSaveOutcome, TaskWriteTicket, reserve_task_save};

/// Directory (relative to the project root) holding project-local CresoEdit files.
pub const TASKS_DIR: &str = ".cresoedit";
/// File name of the per-project task list inside [`TASKS_DIR`].
pub const TASKS_FILE: &str = "tasks.toml";

/// Header written above the task list so hand-editing users know the format.
const FILE_HEADER: &str = "# CresoEdit tasks for this project. Run them with Run Task.\n\
# Each [[task]] has a name, a command (run through your shell), an optional\n\
# cwd (relative to the project root) and an optional [task.env] table.\n\n";

/// One saved, runnable command of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectTask {
    /// Display name, unique within the project (case-insensitive).
    pub name: String,
    /// Command line passed to the user's shell (`$SHELL -c`), so `&&`, pipes and `$VAR` work.
    pub command: String,
    /// Working directory; relative paths are resolved against the project root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Extra environment variables for the task process.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

impl ProjectTask {
    /// Resolves the task's working directory against `project_root`.
    ///
    /// Without a `cwd` the task runs in the project root. A leading `~/` expands to the home
    /// directory when it is known.
    pub fn resolved_cwd(&self, project_root: &Path) -> PathBuf {
        let Some(raw) = self
            .cwd
            .as_deref()
            .map(str::trim)
            .filter(|raw| !raw.is_empty())
        else {
            return project_root.to_path_buf();
        };
        if let Some(remote) = creso_ssh::RemotePath::parse(project_root) {
            return remote_cwd(remote.host(), remote.path(), raw);
        }
        if let Some(rest) = raw.strip_prefix("~/")
            && let Some(home) = dirs::home_dir()
        {
            return home.join(rest);
        }
        let path = Path::new(raw);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            project_root.join(path)
        }
    }
}

/// A task folder on the host of a remote project: `~/` is the remote home folder (known once
/// connected) and absolute paths are paths on the host.
fn remote_cwd(host: &str, path: &str, raw: &str) -> PathBuf {
    let project = creso_ssh::encode(host, path);
    if let Some(rest) = raw.strip_prefix("~/") {
        let home = creso_ssh::registry::get(host).map(|c| c.info().home);
        return home
            .filter(|home| home.starts_with('/'))
            .map_or(project, |home| creso_ssh::encode(host, &home).join(rest));
    }
    if raw.starts_with('/') {
        creso_ssh::encode(host, raw)
    } else {
        project.join(raw)
    }
}

/// Errors from loading, saving, or validating tasks.
#[derive(Debug, Error)]
pub enum TaskError {
    /// Task name is empty after trimming.
    #[error("task name must not be empty")]
    EmptyName,
    /// Command line is empty after trimming.
    #[error("command must not be empty")]
    EmptyCommand,
    /// Another task already uses this name.
    #[error("a task named \"{0}\" already exists")]
    DuplicateName(String),
    /// An environment entry is malformed (`KEY=value` expected).
    #[error("invalid environment entry \"{0}\" (expected KEY=value)")]
    InvalidEnv(String),
    /// The tasks file could not be read or written.
    #[error("tasks file I/O error: {0}")]
    Io(#[from] io::Error),
    /// The tasks file could not be written atomically.
    #[error(transparent)]
    Core(#[from] CoreError),
    /// The tasks file is not valid TOML in the expected shape.
    #[error("invalid tasks file: {0}")]
    Parse(#[from] toml::de::Error),
    /// The task list could not be serialised.
    #[error("could not serialise tasks: {0}")]
    Serialize(#[from] toml::ser::Error),
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TasksFile {
    #[serde(default, rename = "task")]
    tasks: Vec<ProjectTask>,
}

/// Absolute path of the tasks file for `project_root`.
pub fn tasks_file_path(project_root: &Path) -> PathBuf {
    project_root.join(TASKS_DIR).join(TASKS_FILE)
}

/// Parses the contents of a tasks file.
///
/// # Errors
///
/// Returns [`TaskError::Parse`] for invalid TOML or [`TaskError`] validation errors (empty
/// name/command, duplicate names, invalid env keys) for the first offending task.
pub fn parse_tasks(text: &str) -> Result<Vec<ProjectTask>, TaskError> {
    let file: TasksFile = toml::from_str(text)?;
    validate_tasks(&file.tasks)?;
    Ok(file.tasks)
}

/// Serialises `tasks` into the tasks-file format (with a short explanatory header).
///
/// # Errors
///
/// Returns [`TaskError::Serialize`] if TOML serialisation fails.
pub fn serialize_tasks(tasks: &[ProjectTask]) -> Result<String, TaskError> {
    let file = TasksFile {
        tasks: tasks.to_vec(),
    };
    let body = toml::to_string_pretty(&file)?;
    Ok(format!("{FILE_HEADER}{body}"))
}

/// Text of a new tasks file that does not define any task yet.
pub fn empty_tasks_file() -> String {
    FILE_HEADER.to_owned()
}

/// Loads the tasks of `project_root`. A missing tasks file means "no tasks".
///
/// Serialised per project against [`save_tasks`] and [`ensure_tasks_file`].
///
/// # Errors
///
/// Returns [`TaskError`] if the file exists but cannot be read or parsed.
pub fn load_tasks(project_root: &Path) -> Result<Vec<ProjectTask>, TaskError> {
    io_lock::with_project_io_lock(project_root, || {
        if creso_ssh::is_remote(project_root) {
            return match creso_ssh::ops::read(&tasks_file_path(project_root)) {
                Ok(bytes) => parse_tasks(&String::from_utf8_lossy(&bytes)),
                Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
                Err(err) => Err(err.into()),
            };
        }
        match fs::read_to_string(tasks_file_path(project_root)) {
            Ok(text) => parse_tasks(&text),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(err) => Err(err.into()),
        }
    })
}

/// Atomically writes `tasks` to the tasks file of `project_root`, creating `.cresoedit/`.
///
/// Serialised per project so overlapping writes never race to replace the same file.
///
/// # Errors
///
/// Returns [`TaskError`] if validation, serialisation, or writing fails.
pub fn save_tasks(project_root: &Path, tasks: &[ProjectTask]) -> Result<(), TaskError> {
    validate_tasks(tasks)?;
    let ticket = reserve_task_save(project_root);
    let _ = ticket.save(tasks)?;
    Ok(())
}

/// Creates the folder of the tasks file, but not the project's: that one was renamed or deleted
/// when it is missing.
fn create_tasks_dir(dir: &Path) -> io::Result<()> {
    match fs::create_dir(dir) {
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        result => result,
    }
}

/// Writes `tasks` assuming the caller already holds the per-project I/O lock.
pub(super) fn write_tasks_unlocked(
    project_root: &Path,
    tasks: &[ProjectTask],
) -> Result<(), TaskError> {
    validate_tasks(tasks)?;
    let path = tasks_file_path(project_root);
    if creso_ssh::is_remote(&path) {
        create_remote_parent(&path)?;
        creso_ssh::ops::write(&path, serialize_tasks(tasks)?.as_bytes())?;
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        create_tasks_dir(parent)?;
    }
    atomic_write(&path, serialize_tasks(tasks)?.as_bytes())?;
    Ok(())
}

/// Creates the tasks file with only the explanatory header when it does not exist yet, and
/// returns its path. Existing files are left untouched.
///
/// Serialised per project against [`load_tasks`] and [`save_tasks`].
///
/// # Errors
///
/// Returns [`TaskError::Io`] if the directory or file cannot be created.
pub fn ensure_tasks_file(project_root: &Path) -> Result<PathBuf, TaskError> {
    io_lock::with_project_io_lock(project_root, || {
        let path = tasks_file_path(project_root);
        if creso_ssh::is_remote(&path) {
            if !creso_ssh::ops::exists(&path)? {
                create_remote_parent(&path)?;
                creso_ssh::ops::write(&path, empty_tasks_file().as_bytes())?;
            }
            return Ok(path);
        }
        if let Some(parent) = path.parent() {
            create_tasks_dir(parent)?;
        }
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                io::Write::write_all(&mut file, empty_tasks_file().as_bytes())?;
                Ok(path)
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(path),
            Err(err) => Err(err.into()),
        }
    })
}

/// Creates the `.cresoedit` folder of a remote tasks file on its host.
fn create_remote_parent(path: &Path) -> Result<(), TaskError> {
    if let Some(parent) = path.parent() {
        creso_ssh::ops::apply_entry_op(creso_ssh::ops::RemoteEntryOp::CreateDirAll(parent))?;
    }
    Ok(())
}

/// Validates a whole task list (each task and name uniqueness).
///
/// # Errors
///
/// Returns the first [`TaskError`] found.
pub fn validate_tasks(tasks: &[ProjectTask]) -> Result<(), TaskError> {
    for (index, task) in tasks.iter().enumerate() {
        validate_task(task)?;
        let clash = tasks
            .iter()
            .take(index)
            .any(|other| same_name(&other.name, &task.name));
        if clash {
            return Err(TaskError::DuplicateName(task.name.trim().to_owned()));
        }
    }
    Ok(())
}

fn validate_task(task: &ProjectTask) -> Result<(), TaskError> {
    if task.name.trim().is_empty() {
        return Err(TaskError::EmptyName);
    }
    if task.command.trim().is_empty() {
        return Err(TaskError::EmptyCommand);
    }
    if let Some(key) = task.env.keys().find(|key| !is_valid_env_key(key)) {
        return Err(TaskError::InvalidEnv(key.clone()));
    }
    Ok(())
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// `true` for portable environment variable names (`[A-Za-z_][A-Za-z0-9_]*`).
pub fn is_valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Splits the env field into entries at unescaped `;` and newlines, resolving `\;` and `\\`.
fn split_env_entries(text: &str) -> Vec<String> {
    let mut entries = vec![String::new()];
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(next @ (';' | '\\')) => push_char(&mut entries, next),
                Some(other) => {
                    push_char(&mut entries, '\\');
                    push_char(&mut entries, other);
                }
                None => push_char(&mut entries, '\\'),
            },
            ';' | '\n' => entries.push(String::new()),
            other => push_char(&mut entries, other),
        }
    }
    entries
}

fn push_char(entries: &mut Vec<String>, c: char) {
    match entries.last_mut() {
        Some(last) => last.push(c),
        None => entries.push(c.to_string()),
    }
}

/// Parses the env field of the task form: `KEY=value` entries separated by `;` or newlines.
///
/// Whitespace around keys and entries is ignored; values keep inner spaces. A literal `;` in a
/// value is written `\;` (and a literal backslash before `;` as `\\`).
///
/// # Errors
///
/// Returns [`TaskError::InvalidEnv`] for an entry without `=` or with an invalid key.
pub fn parse_env_assignments(text: &str) -> Result<BTreeMap<String, String>, TaskError> {
    let mut env = BTreeMap::new();
    for entry in split_env_entries(text) {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let Some((key, value)) = entry.split_once('=') else {
            return Err(TaskError::InvalidEnv(entry.to_owned()));
        };
        let key = key.trim();
        if !is_valid_env_key(key) {
            return Err(TaskError::InvalidEnv(entry.to_owned()));
        }
        env.insert(key.to_owned(), value.trim().to_owned());
    }
    Ok(env)
}

/// Formats env vars for the task form (inverse of [`parse_env_assignments`]).
pub fn format_env_assignments(env: &BTreeMap<String, String>) -> String {
    env.iter()
        .map(|(key, value)| {
            let escaped = value.replace('\\', "\\\\").replace(';', "\\;");
            format!("{key}={escaped}")
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Raw, unvalidated contents of the task editor form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskDraft {
    /// Task name field.
    pub name: String,
    /// Command line field.
    pub command: String,
    /// Working directory field (empty = project root).
    pub cwd: String,
    /// Env field (`KEY=value; KEY2=value`).
    pub env: String,
}

impl TaskDraft {
    /// Fills the form from an existing task.
    pub fn from_task(task: &ProjectTask) -> Self {
        Self {
            name: task.name.clone(),
            command: task.command.clone(),
            cwd: task.cwd.clone().unwrap_or_default(),
            env: format_env_assignments(&task.env),
        }
    }

    /// Validates the form and builds the task.
    ///
    /// `existing` is the current task list and `editing` the index of the task being edited
    /// (`None` when adding), so renaming a task to its own name is allowed.
    ///
    /// # Errors
    ///
    /// Returns [`TaskError`] for empty fields, invalid env entries, or a name clash.
    pub fn to_task(
        &self,
        existing: &[ProjectTask],
        editing: Option<usize>,
    ) -> Result<ProjectTask, TaskError> {
        let cwd = self.cwd.trim();
        let task = ProjectTask {
            name: self.name.trim().to_owned(),
            command: self.command.trim().to_owned(),
            cwd: (!cwd.is_empty()).then(|| cwd.to_owned()),
            env: parse_env_assignments(&self.env)?,
        };
        validate_task(&task)?;
        let clash = existing
            .iter()
            .enumerate()
            .any(|(index, other)| Some(index) != editing && same_name(&other.name, &task.name));
        if clash {
            return Err(TaskError::DuplicateName(task.name));
        }
        Ok(task)
    }
}

/// Returns `tasks` with the task at `editing` replaced by `task` (or `task` appended).
pub fn upsert_task(
    tasks: &[ProjectTask],
    editing: Option<usize>,
    task: ProjectTask,
) -> Vec<ProjectTask> {
    let mut next = tasks.to_vec();
    match editing.and_then(|index| next.get_mut(index)) {
        Some(slot) => *slot = task,
        None => next.push(task),
    }
    next
}

/// Returns `tasks` without the task at `index` (unchanged when out of range).
pub fn remove_task(tasks: &[ProjectTask], index: usize) -> Vec<ProjectTask> {
    tasks
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != index)
        .map(|(_, task)| task.clone())
        .collect()
}

/// Indices of tasks whose name or command contains every whitespace-separated word of `query`
/// (case-insensitive), in their saved order.
pub fn filter_tasks(tasks: &[ProjectTask], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    tasks
        .iter()
        .enumerate()
        .filter(|(_, task)| {
            let name = task.name.to_lowercase();
            let command = task.command.to_lowercase();
            words
                .iter()
                .all(|word| name.contains(word) || command.contains(word))
        })
        .map(|(index, _)| index)
        .collect()
}

#[cfg(test)]
mod tests;
