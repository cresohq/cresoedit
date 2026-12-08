//! Codex background terminals: commands that still run when their turn ends.
//!
//! The App-Server starts every shell command as a `commandExecution` item. A command that has
//! not completed when `turn/completed` arrives may keep running in the background; the
//! experimental `thread/backgroundTerminals/list` says which ones do (when it cannot answer,
//! none are shown rather than guessed). Its output keeps
//! arriving as `item/commandExecution/outputDelta`, and `item/completed` ends it.
//! `thread/backgroundTerminals/terminate` stops it.
//!
//! Codex names no output file, so CresoEdit writes the output of a background command to one
//! in a per-session temp folder, for the terminal panel to follow. Output that arrived while the
//! command still ran in the foreground is kept (up to [`MAX_FOREGROUND_OUTPUT`]) and written
//! first.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;
use tracing::warn;

use crate::{BackgroundTask, BackgroundTaskState};

/// Lists the thread's background terminals (experimental API).
pub(super) const LIST_METHOD: &str = "thread/backgroundTerminals/list";
/// Stops one background terminal (experimental API).
pub(super) const TERMINATE_METHOD: &str = "thread/backgroundTerminals/terminate";

/// Most output kept per command before it is known to run in the background.
const MAX_FOREGROUND_OUTPUT: usize = 64 * 1024;

/// Most attempts to find an unused name for the output folder.
const MAX_DIR_ATTEMPTS: u32 = 16;

/// Marker written when output from before the command went to the background was cut.
const CUT_NOTICE: &str = "\n[… earlier output was cut …]\n";

/// A command item that started and has not completed.
#[derive(Debug, Default)]
struct OpenCommand {
    command: String,
    process_id: Option<String>,
    output: String,
    output_cut: bool,
}

/// A command that outlived its turn.
#[derive(Debug)]
struct Terminal {
    task: BackgroundTask,
    process_id: Option<String>,
    output: Option<File>,
}

/// Background terminals of one Codex thread.
#[derive(Debug)]
pub(super) struct BackgroundTerminals {
    /// Where the output folder goes; a suffix is added when the name is taken.
    output_base: PathBuf,
    /// The output folder, once created. Removed on drop.
    output_dir: Option<PathBuf>,
    /// Output files created so far, which numbers the next one.
    files_created: u64,
    open: HashMap<String, OpenCommand>,
    running: HashMap<String, Terminal>,
}

impl BackgroundTerminals {
    /// Tracks a thread whose output files go to a new folder at `output_base`, created on first
    /// use and removed on drop.
    pub(super) fn new(output_base: PathBuf) -> Self {
        Self {
            output_base,
            output_dir: None,
            files_created: 0,
            open: HashMap::new(),
            running: HashMap::new(),
        }
    }

    /// Whether commands are still open, so the end of the turn needs a look at them.
    pub(super) fn has_open_commands(&self) -> bool {
        !self.open.is_empty()
    }

    /// Applies one notification; returns background tasks that ended with it.
    pub(super) fn observe(&mut self, method: &str, params: &Value) -> Option<BackgroundTask> {
        match method {
            "item/started" => {
                let item = command_item(params)?;
                let id = text(item, "id")?;
                if text(item, "status") == Some("inProgress") && !self.running.contains_key(id) {
                    self.open
                        .insert(id.to_owned(), OpenCommand::from_item(item));
                }
                None
            }
            "item/commandExecution/outputDelta" => {
                let id = text(params, "itemId")?;
                let delta = params.get("delta").and_then(Value::as_str)?;
                if let Some(terminal) = self.running.get_mut(id) {
                    terminal.append(delta);
                } else if let Some(open) = self.open.get_mut(id) {
                    open.buffer(delta);
                }
                None
            }
            "item/completed" => {
                let item = command_item(params)?;
                let id = text(item, "id")?;
                self.open.remove(id);
                let state = match text(item, "status") {
                    Some("failed") => BackgroundTaskState::Failed,
                    Some("declined") => BackgroundTaskState::Stopped,
                    _ => BackgroundTaskState::Completed,
                };
                self.end(id, state)
            }
            _ => None,
        }
    }

    /// The turn ended: the open commands that `listed` (the response of [`LIST_METHOD`], `None`
    /// when Codex could not answer) names run in the background. The others are forgotten.
    /// Returns the tasks that started.
    pub(super) fn turn_ended(&mut self, listed: Option<&Value>) -> Vec<BackgroundTask> {
        let open = std::mem::take(&mut self.open);
        let Some(listed) = listed else {
            return Vec::new();
        };
        let listed: HashMap<&str, &Value> = listed
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|entry| Some((text(entry, "itemId")?, entry)))
            .collect();
        let mut started = Vec::new();
        for (id, open) in open {
            let Some(entry) = listed.get(id.as_str()) else {
                continue;
            };
            let command = text(entry, "command").map_or(open.command, ToOwned::to_owned);
            let process_id = text(entry, "processId")
                .map(ToOwned::to_owned)
                .or(open.process_id);
            let output = self.create_output_file(&id, &open.output, open.output_cut);
            let task = BackgroundTask {
                id: id.clone(),
                name: command.clone(),
                kind: String::from(BackgroundTask::SHELL_KIND),
                description: command,
                can_stop: process_id.is_some(),
                state: BackgroundTaskState::Running,
                output_file: output.as_ref().map(|(path, _)| path.clone()),
            };
            started.push(task.clone());
            self.running.insert(
                id,
                Terminal {
                    task,
                    process_id,
                    output: output.map(|(_, file)| file),
                },
            );
        }
        started
    }

    /// The process ID that [`TERMINATE_METHOD`] needs to stop task `id`.
    pub(super) fn process_id(&self, id: &str) -> Option<&str> {
        self.running.get(id)?.process_id.as_deref()
    }

    /// Codex confirmed it stopped task `id`.
    pub(super) fn stopped(&mut self, id: &str) -> Option<BackgroundTask> {
        self.end(id, BackgroundTaskState::Stopped)
    }

    fn end(&mut self, id: &str, state: BackgroundTaskState) -> Option<BackgroundTask> {
        let mut terminal = self.running.remove(id)?;
        terminal.task.state = state;
        Some(terminal.task)
    }

    /// Creates the output file of a command with what it printed so far.
    fn create_output_file(&mut self, id: &str, so_far: &str, cut: bool) -> Option<(PathBuf, File)> {
        self.files_created += 1;
        let name = format!("{}-{}.output", self.files_created, file_stem(id));
        let result = self.output_dir().and_then(|dir| {
            let path = dir.join(name);
            let mut file = File::create_new(&path)?;
            file.write_all(so_far.as_bytes())?;
            if cut {
                file.write_all(CUT_NOTICE.as_bytes())?;
            }
            Ok((path, file))
        });
        result
            .inspect_err(|err| warn!(%err, "Could not create background command output file"))
            .ok()
    }

    /// The output folder, created on first use.
    fn output_dir(&mut self) -> std::io::Result<&Path> {
        if self.output_dir.is_none() {
            self.output_dir = Some(create_private_dir(&self.output_base)?);
        }
        self.output_dir
            .as_deref()
            .ok_or_else(|| std::io::Error::other("no output folder"))
    }
}

impl Drop for BackgroundTerminals {
    fn drop(&mut self) {
        self.running.clear();
        if let Some(dir) = &self.output_dir {
            remove_output_dir(dir);
        }
    }
}

impl OpenCommand {
    fn from_item(item: &Value) -> Self {
        Self {
            command: display_command(item),
            process_id: text(item, "processId").map(ToOwned::to_owned),
            ..Self::default()
        }
    }

    fn buffer(&mut self, delta: &str) {
        let room = MAX_FOREGROUND_OUTPUT.saturating_sub(self.output.len());
        if delta.len() <= room {
            self.output.push_str(delta);
            return;
        }
        let mut end = room;
        while !delta.is_char_boundary(end) {
            end -= 1;
        }
        self.output.push_str(delta.get(..end).unwrap_or_default());
        self.output_cut = true;
    }
}

impl Terminal {
    fn append(&mut self, delta: &str) {
        let Some(file) = self.output.as_mut() else {
            return;
        };
        if let Err(err) = file.write_all(delta.as_bytes()) {
            warn!(task = %self.task.id, %err, "Could not write background command output");
            self.output = None;
        }
    }
}

/// The `commandExecution` item of an `item/*` notification.
fn command_item(params: &Value) -> Option<&Value> {
    params
        .get("item")
        .filter(|item| text(item, "type") == Some("commandExecution"))
}

/// The command as the agent wrote it: the parsed command of a single action, otherwise the
/// full command line (which wraps it in the user's shell).
fn display_command(item: &Value) -> String {
    let actions = item.get("commandActions").and_then(Value::as_array);
    if let Some([action]) = actions.map(Vec::as_slice)
        && let Some(command) = text(action, "command")
    {
        return command.to_owned();
    }
    text(item, "command").unwrap_or_default().to_owned()
}

/// A file name from an item ID: letters, digits, `-`, and `_` are kept, the rest becomes `_`.
fn file_stem(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn remove_output_dir(dir: &Path) {
    match fs::remove_dir_all(dir) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => warn!(dir = %dir.display(), %err, "Could not remove background output folder"),
    }
}

/// Per-session folder for the output files of Codex background commands.
pub(super) fn output_dir_for(local_id: crate::LocalSessionId) -> PathBuf {
    std::env::temp_dir().join(format!(
        "cresoedit-codex-output-{}-{local_id}",
        std::process::id()
    ))
}

/// Creates a new folder at `base` (or `base-1`, `base-2`, … when the name is taken) that only
/// this user can read. The temp folder may be shared, so a folder or link someone else put
/// there is never used.
fn create_private_dir(base: &Path) -> std::io::Result<PathBuf> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    let mut last_err = None;
    for attempt in 0..MAX_DIR_ATTEMPTS {
        let mut name = base.as_os_str().to_owned();
        if attempt > 0 {
            name.push(format!("-{attempt}"));
        }
        let dir = PathBuf::from(name);
        match builder.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => last_err = Some(err),
            Err(err) => return Err(err),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("no free output folder name")))
}

/// Whether a notification belongs to `thread_id` (or names no thread). Codex may also report
/// on other threads, such as the one that writes the chat title.
pub(super) fn is_for_thread(params: &Value, thread_id: &str) -> bool {
    params
        .get("threadId")
        .and_then(Value::as_str)
        .is_none_or(|id| id == thread_id)
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests;
