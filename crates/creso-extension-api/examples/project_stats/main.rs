//! Project Statistics: counts the open project's files by type for a status item (`count`) and
//! a sidebar tree (`types`).
//!
//! The counts are recalculated when the project changes, a file is saved or the user changes
//! the `skip-generated` setting (Settings → Extensions). Remote projects live on an SSH host the
//! extension cannot read, so it lists the files saved there instead.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use creso_extension_api::session::{self, Context, Incoming, Notifier, Reply, Service};
use creso_extension_api::settings::Settings;
use creso_extension_api::ui::{
    self, Activation, Event, EventBatch, RenderParams, TreeItem, ViewModel, method,
};
use serde_json::Value;

/// Files counted at most, so a huge folder cannot keep the extension busy.
const MAX_FILES: usize = 50_000;
/// Folders that hold generated or vendored files, skipped while `skip-generated` is on.
const SKIPPED: [&str; 4] = [".git", "target", "node_modules", "dist"];
/// The setting declared in `extension.toml`.
const SKIP_GENERATED: &str = "skip-generated";

#[derive(Debug, Default)]
struct Stats {
    root: Option<String>,
    remote: bool,
    /// Files per extension; `None` until counted.
    counts: Option<BTreeMap<String, usize>>,
    truncated: bool,
    /// Files saved during this session, newest last (remote projects).
    saved: Vec<String>,
    /// The settings changed since the last count.
    stale: bool,
    notifier: Option<Notifier>,
}

impl Stats {
    fn apply(&mut self, context: &mut Context<'_>, batch: EventBatch) -> Reply {
        let mut recount = false;
        for event in batch.events {
            match event {
                Event::Project { root, remote } => {
                    self.root = root;
                    self.remote = remote;
                    self.saved.clear();
                    recount = true;
                }
                Event::Saved { path } => {
                    self.saved.retain(|other| *other != path);
                    self.saved.push(path);
                    recount = true;
                }
                Event::Visibility { .. } | Event::ActiveFile { .. } => {}
            }
        }
        if recount && !self.recount(context) {
            return Reply::Cancelled;
        }
        Reply::Value(Value::Null)
    }

    /// Counts the files again. Returns `false` when the host cancelled.
    fn recount(&mut self, context: &mut Context<'_>) -> bool {
        self.counts = None;
        let skip = context.settings().bool(SKIP_GENERATED).unwrap_or(true);
        if let Some(root) = self.root.clone().filter(|_| !self.remote) {
            let Some((counts, truncated)) = count(Path::new(&root), skip, context) else {
                // Count again on the next request.
                self.stale = true;
                return false;
            };
            self.counts = Some(counts);
            self.truncated = truncated;
        }
        self.stale = false;
        true
    }

    fn total(&self) -> usize {
        self.counts
            .as_ref()
            .map_or(0, |counts| counts.values().sum())
    }

    fn render(&self, view: &str) -> ViewModel {
        if self.root.is_none() {
            return ViewModel::Hidden;
        }
        match view {
            "count" if self.remote => ViewModel::Status {
                label: format!("{} saved", self.saved.len()),
                tooltip: Some("Files saved in this remote project".into()),
            },
            "count" => ViewModel::Status {
                label: format!(
                    "{}{} files",
                    self.total(),
                    if self.truncated { "+" } else { "" }
                ),
                tooltip: Some("Project Statistics: show files by type".into()),
            },
            _ if self.remote => ViewModel::Tree {
                items: self
                    .saved
                    .iter()
                    .rev()
                    .map(|path| leaf(path, path, None))
                    .collect(),
                empty: Some("Remote project: save a file to list it here".into()),
            },
            _ => {
                let mut types: Vec<(&String, &usize)> = self.counts.iter().flatten().collect();
                types.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
                ViewModel::Tree {
                    items: types
                        .into_iter()
                        .take(ui::MAX_ITEMS)
                        .map(|(kind, files)| leaf(kind, kind, Some(files.to_string())))
                        .collect(),
                    empty: Some("No files".into()),
                }
            }
        }
    }
}

fn leaf(id: &str, label: &str, description: Option<String>) -> TreeItem {
    TreeItem {
        id: id.chars().take(ui::MAX_TEXT).collect(),
        label: label.chars().take(ui::MAX_TEXT).collect(),
        description,
        children: Vec::new(),
        expanded: false,
    }
}

/// Counts files by extension below `root`, without generated folders when `skip` is set.
/// Returns `None` when the host cancelled.
fn count(
    root: &Path,
    skip: bool,
    context: &mut Context<'_>,
) -> Option<(BTreeMap<String, usize>, bool)> {
    let mut counts = BTreeMap::new();
    let mut pending: Vec<PathBuf> = vec![root.to_path_buf()];
    let mut files = 0;
    while let Some(folder) = pending.pop() {
        if context.is_cancelled() {
            return None;
        }
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            if kind.is_dir() && !(skip && SKIPPED.iter().any(|skipped| name == *skipped)) {
                pending.push(entry.path());
            } else if kind.is_file() {
                files += 1;
                if files > MAX_FILES {
                    return Some((counts, true));
                }
                let extension = Path::new(&name).extension().map_or_else(
                    || "(none)".to_owned(),
                    |ext| format!(".{}", ext.to_string_lossy()),
                );
                *counts.entry(extension).or_insert(0) += 1;
            }
        }
    }
    Some((counts, false))
}

impl Service for Stats {
    fn start(&mut self, _purpose: &str, _capabilities: &[String], notifier: Notifier) {
        self.notifier = Some(notifier);
    }

    fn settings_changed(&mut self, _settings: &Settings) {
        // Count again before the next answer, and ask the host to show the new numbers.
        self.stale = true;
        if let Some(notifier) = &self.notifier {
            notifier.refresh("count");
            notifier.refresh("types");
        }
    }

    fn call(&mut self, context: &mut Context<'_>, request: Incoming) -> Reply {
        if self.stale && !self.recount(context) {
            return Reply::Cancelled;
        }
        match request.method.as_str() {
            method::EVENTS => match serde_json::from_value(request.params) {
                Ok(batch) => self.apply(context, batch),
                Err(error) => Reply::Error(error.to_string()),
            },
            method::RENDER => match serde_json::from_value::<RenderParams>(request.params) {
                Ok(params) => to_reply(&self.render(&params.view)),
                Err(error) => Reply::Error(error.to_string()),
            },
            method::ACTIVATE => {
                let message = if self.remote {
                    format!("{} files saved in this remote project", self.saved.len())
                } else {
                    format!("{} files in this project", self.total())
                };
                to_reply(&Activation {
                    message: Some(message),
                    refresh: false,
                    ..Activation::default()
                })
            }
            other => Reply::Error(format!("Unknown method {other}")),
        }
    }
}

fn to_reply(value: &impl serde::Serialize) -> Reply {
    serde_json::to_value(value).map_or_else(|error| Reply::Error(error.to_string()), Reply::Value)
}

fn main() -> std::io::Result<()> {
    session::serve(&[ui::CAPABILITY], Stats::default())
}

#[cfg(test)]
mod tests;
