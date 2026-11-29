use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::CodexSessionState;
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::rewind::{ChangeKind, FileChange};
use crate::{AgentError, CodexCheckpoint, RewindPlan};

#[derive(Default)]
pub(super) struct TurnEdits {
    changes: Vec<FileChange>,
    seen_items: HashSet<String>,
    diff: String,
    untracked_tools: bool,
}

impl TurnEdits {
    pub(super) fn observe(
        &mut self,
        method: &str,
        params: &Value,
        thread_id: &str,
        turn_id: &str,
        cwd: &Path,
    ) -> Option<CodexCheckpoint> {
        if params.get("threadId").and_then(Value::as_str) != Some(thread_id) {
            return None;
        }
        let observed_turn = params
            .get("turnId")
            .or_else(|| params.get("turn")?.get("id"))
            .and_then(Value::as_str);
        if observed_turn != Some(turn_id) {
            return None;
        }
        match method {
            "item/completed" => self.record_item(&params["item"]),
            "turn/diff/updated" => {
                self.diff = params
                    .get("diff")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into();
            }
            "turn/completed" => return Some(self.finish(thread_id, turn_id, cwd)),
            _ => {}
        }
        None
    }

    fn record_item(&mut self, item: &Value) {
        let kind = item.get("type").and_then(Value::as_str);
        if kind != Some("fileChange") {
            self.untracked_tools |= !matches!(
                kind,
                Some("userMessage" | "agentMessage" | "reasoning" | "plan" | "contextCompaction")
            );
            return;
        }
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            self.untracked_tools = true;
            return;
        };
        if !self.seen_items.insert(id.to_owned()) {
            return;
        }
        let mut recorded = false;
        if let Some(changes) = item.get("changes").and_then(Value::as_array) {
            for change in changes {
                if let Some(edit) =
                    Self::parse_change(change, item.get("status").and_then(Value::as_str))
                {
                    if let Some(dest) = change.get("kind").and_then(move_destination) {
                        self.changes.push(FileChange {
                            path: PathBuf::from(dest),
                            kind: ChangeKind::Unsupported,
                            diff: String::new(),
                        });
                    }
                    self.changes.push(edit);
                    recorded = true;
                } else {
                    self.untracked_tools = true;
                }
            }
        }
        self.untracked_tools |= !recorded;
    }

    fn parse_change(value: &Value, status: Option<&str>) -> Option<FileChange> {
        let path = PathBuf::from(value.get("path")?.as_str()?);
        let kind = value.get("kind")?;
        let diff = value.get("diff").and_then(Value::as_str);
        let kind = match (
            status,
            kind.get("type").and_then(Value::as_str),
            move_destination(kind),
            diff,
        ) {
            (Some("completed"), Some("update"), None, Some(_)) => ChangeKind::Update,
            (Some("completed"), Some("add"), None, Some(_)) => ChangeKind::Create,
            (Some("completed"), Some("delete"), None, Some(_)) => ChangeKind::Delete,
            _ => ChangeKind::Unsupported,
        };
        Some(FileChange {
            path,
            kind,
            diff: diff.unwrap_or_default().to_owned(),
        })
    }

    fn finish(&mut self, thread_id: &str, turn_id: &str, cwd: &Path) -> CodexCheckpoint {
        let mut turn = std::mem::take(self);
        let mut counts = std::collections::HashMap::new();
        for change in &turn.changes {
            *counts
                .entry(relative_path(&change.path, cwd).to_path_buf())
                .or_insert(0usize) += 1;
        }
        for change in &mut turn.changes {
            let mode = match change.kind {
                ChangeKind::Create => "new file mode 100644",
                ChangeKind::Delete => "deleted file mode 100644",
                _ => continue,
            };
            let path = relative_path(&change.path, cwd);
            if counts.get(path) != Some(&1) || !diff_proves_mode(&turn.diff, path, mode) {
                change.kind = ChangeKind::Unsupported;
            }
        }
        CodexCheckpoint {
            thread_id: thread_id.to_owned(),
            turn_id: turn_id.to_owned(),
            changes: turn.changes,
            untracked_tools: turn.untracked_tools,
        }
    }
}

fn relative_path<'a>(path: &'a Path, cwd: &Path) -> &'a Path {
    path.strip_prefix(cwd).unwrap_or(path)
}

fn move_destination(kind: &Value) -> Option<&str> {
    kind.get("move_path")
        .or_else(|| kind.get("movePath"))
        .and_then(Value::as_str)
}

fn diff_proves_mode(diff: &str, path: &Path, mode: &str) -> bool {
    let Some(path) = path.to_str() else {
        return false;
    };
    if path.contains(['\n', '\r', '\\']) {
        return false;
    }
    let header = format!("diff --git a/{path} b/{path}");
    let mut lines = diff.lines();
    while let Some(line) = lines.next() {
        if line == header {
            return lines.next() == Some(mode);
        }
    }
    false
}

pub(super) fn rewind(
    rpc: &JsonRpcProcess,
    state: &CodexSessionState,
    plan: RewindPlan,
) -> Result<RewindPlan, AgentError> {
    if state.active_turn_id.is_some() || state.thread_id != plan.thread_id {
        return Err(AgentError::Protocol(String::from(
            "The Codex thread changed or is busy",
        )));
    }
    let latest = rpc.call(
        "thread/turns/list",
        &json!({ "threadId": plan.thread_id, "sortDirection": "desc", "limit": 1 }),
        Duration::from_secs(10),
    )?;
    if latest.pointer("/data/0/id").and_then(Value::as_str) != Some(plan.latest_turn_id.as_str()) {
        return Err(AgentError::Protocol(String::from(
            "Codex history changed since the checkpoint",
        )));
    }
    rpc.call(
        "thread/revert",
        &json!({ "threadId": plan.thread_id, "beforeTurnId": plan.before_turn_id }),
        Duration::from_secs(20),
    )?;
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_only_the_matching_turn_and_proves_file_creation()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut edits = TurnEdits::default();
        let cwd = Path::new("/project");
        let completed = json!({
            "threadId": "thread",
            "turnId": "turn",
            "item": {
                "type": "fileChange", "status": "completed", "id": "apply",
                "changes": [
                    { "path": "/project/new.txt", "diff": "new\n", "kind": { "type": "add" } },
                    { "path": "/project/existing.txt", "diff": "replaced\n", "kind": { "type": "add" } }
                ]
            }
        });
        edits.observe("item/completed", &completed, "thread", "older-turn", cwd);
        edits.observe("item/completed", &completed, "thread", "turn", cwd);
        edits.observe("item/completed", &completed, "thread", "turn", cwd);
        edits.observe(
            "item/completed",
            &json!({
                "threadId":"thread", "turnId":"turn", "item": { "type":"commandExecution" }
            }),
            "thread",
            "turn",
            cwd,
        );
        edits.observe("turn/diff/updated", &json!({
            "threadId":"thread", "turnId":"turn",
            "diff":"diff --git a/new.txt b/new.txt\nnew file mode 100644\ndiff --git a/existing.txt b/existing.txt\nindex 0123..4567\n"
        }), "thread", "turn", cwd);
        let turn = edits
            .observe(
                "turn/completed",
                &json!({
                    "threadId":"thread", "turn":{"id":"turn"}
                }),
                "thread",
                "turn",
                cwd,
            )
            .ok_or("Checkpoint missing")?;
        assert_eq!(
            turn.changes
                .iter()
                .map(|change| change.kind)
                .collect::<Vec<_>>(),
            [ChangeKind::Create, ChangeKind::Unsupported]
        );
        assert!(turn.untracked_tools);
        Ok(())
    }
}
