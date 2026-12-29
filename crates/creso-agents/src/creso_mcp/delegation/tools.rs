//! Arguments and MCP descriptors for delegation.

use creso_core::agent_delegation::AgentDelegationSettings;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{DELEGATION_INSTRUCTIONS, MAX_TASK_BYTES, MAX_TITLE_CHARS, first_line, truncate_chars};

/// List allowed agents and roles.
pub const TOOL_LIST_DELEGATION_TARGETS: &str = "list_delegation_targets";
/// Start a new delegated task.
pub const TOOL_DELEGATE_TASK: &str = "delegate_task";
const WAIT: &str = "wait_for_tasks";
const STATUS: &str = "get_task_status";
const CANCEL: &str = "cancel_task";
const CONTINUE: &str = "continue_task";

/// Every delegation tool.
pub const DELEGATION_TOOLS: &[&str] = &[
    TOOL_LIST_DELEGATION_TARGETS,
    TOOL_DELEGATE_TASK,
    WAIT,
    STATUS,
    CANCEL,
    CONTINUE,
];

/// Keep a batch of full answers within the bridge's response budget.
const MAX_WAIT_IDS: usize = 16;
const MAX_WAIT_SECONDS: u64 = 3600;

/// Whether any one or all requested runs must finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitMode {
    /// Return as soon as one finishes.
    Any,
    /// Wait for every run.
    All,
}

/// A call operating on the delegating chat's own runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DelegationRequest {
    /// Start a new session.
    Start(DelegateRequest),
    /// Wait for results, returning partial progress on timeout.
    Wait {
        /// Distinct handles to wait on.
        run_ids: Vec<u64>,
        /// Completion condition.
        mode: WaitMode,
        /// Maximum wait in seconds. Zero polls.
        timeout_seconds: u64,
    },
    /// Read a snapshot without waiting.
    Status(u64),
    /// Stop a running task.
    Cancel(u64),
    /// Send a new message to a retained session.
    Continue {
        /// Previous run of the same session.
        run_id: u64,
        /// Follow-up prompt.
        message: String,
        /// Return immediately with the new run id.
        background: bool,
    },
}

impl DelegationRequest {
    /// Parses a call after the MCP access check.
    ///
    /// # Errors
    /// Returns an actionable error for an unknown tool or invalid input.
    pub fn parse(tool: &str, arguments: &Value) -> Result<Self, String> {
        let run_id = || parse_id(arguments.get("run_id").unwrap_or(&Value::Null));
        match tool {
            TOOL_DELEGATE_TASK => DelegateRequest::parse(arguments).map(Self::Start),
            WAIT => {
                let ids = arguments
                    .get("run_ids")
                    .and_then(Value::as_array)
                    .filter(|ids| (1..=MAX_WAIT_IDS).contains(&ids.len()))
                    .ok_or_else(|| format!("Provide 1 to {MAX_WAIT_IDS} run_ids."))?;
                let mut run_ids = ids.iter().map(parse_id).collect::<Result<Vec<_>, _>>()?;
                run_ids.sort_unstable();
                run_ids.dedup();
                let mode = match arguments.get("mode").map(Value::as_str) {
                    Some(Some("any")) => WaitMode::Any,
                    None | Some(Some("all")) => WaitMode::All,
                    _ => return Err(String::from("mode must be any or all.")),
                };
                let timeout_seconds = arguments
                    .get("timeout_seconds")
                    .map_or(Some(60), Value::as_u64)
                    .filter(|seconds| *seconds <= MAX_WAIT_SECONDS)
                    .ok_or_else(|| format!("timeout_seconds must be 0 to {MAX_WAIT_SECONDS}."))?;
                Ok(Self::Wait {
                    run_ids,
                    mode,
                    timeout_seconds,
                })
            }
            STATUS => Ok(Self::Status(run_id()?)),
            CANCEL => Ok(Self::Cancel(run_id()?)),
            CONTINUE => Ok(Self::Continue {
                run_id: run_id()?,
                message: message(arguments, "message")?.to_owned(),
                background: flag(arguments, "background")?,
            }),
            _ => Err(format!("Unknown tool: {tool}")),
        }
    }
}

fn parse_id(value: &Value) -> Result<u64, String> {
    value
        .as_u64()
        .filter(|id| *id != 0)
        .ok_or_else(|| String::from("run_id must be a positive integer."))
}

fn message<'a>(arguments: &'a Value, key: &str) -> Result<&'a str, String> {
    arguments
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty() && text.len() <= MAX_TASK_BYTES)
        .ok_or_else(|| format!("{key} must contain 1 to {MAX_TASK_BYTES} bytes."))
}

fn flag(arguments: &Value, key: &str) -> Result<bool, String> {
    arguments
        .get(key)
        .map_or(Some(false), Value::as_bool)
        .ok_or_else(|| format!("{key} must be a boolean."))
}

/// One validated `delegate_task` call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegateRequest {
    /// Self-contained task.
    pub task: String,
    /// Short title shown on the subagent block.
    pub title: String,
    /// Allowed target id.
    pub target: Option<String>,
    /// Optional role tag.
    pub role: Option<String>,
    /// Whether to reply with a run id immediately.
    pub background: bool,
    /// Explicit or role-implied restriction.
    pub read_only: bool,
    /// Paths to inspect first.
    pub files: Vec<String>,
}

impl DelegateRequest {
    /// Validates task and optional arguments.
    ///
    /// # Errors
    /// Returns an error when the task is missing or options are malformed.
    pub fn parse(arguments: &Value) -> Result<Self, String> {
        let task = message(arguments, "task")?;
        let text = |key: &str| -> Result<Option<String>, String> {
            arguments
                .get(key)
                .map(|v| v.as_str().ok_or_else(|| format!("{key} must be a string.")))
                .transpose()
                .map(|v| {
                    v.map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                })
        };
        let title = text("title")?.unwrap_or_else(|| first_line(task));
        let files = match arguments.get("files") {
            Some(Value::Array(paths)) => paths
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::trim)
                        .filter(|path| !path.is_empty() && !path.contains(['\n', '\r']))
                        .map(str::to_owned)
                        .ok_or_else(|| {
                            String::from("Each file must be a non-empty, single-line path.")
                        })
                })
                .collect::<Result<Vec<_>, _>>()?,
            None => Vec::new(),
            _ => return Err(String::from("files must be a list of paths.")),
        };
        if files.iter().map(String::len).sum::<usize>() > MAX_TASK_BYTES {
            return Err(String::from("The file list is too long."));
        }
        Ok(Self {
            task: task.to_owned(),
            title: truncate_chars(&title, MAX_TITLE_CHARS),
            target: text("target")?,
            role: text("role")?.map(|role| role.to_lowercase()),
            background: flag(arguments, "background")?,
            read_only: flag(arguments, "read_only")?,
            files,
        })
    }

    /// Enforce current role settings even when a caller gives an explicit target or false flag.
    pub fn apply_role(&mut self, settings: &AgentDelegationSettings) {
        if let Some(role) = &self.role {
            self.read_only |= settings.role(role).read_only;
        }
    }
}

fn tool(
    name: &str,
    description: &str,
    properties: &Value,
    required: &[&str],
    read_only: bool,
) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
        "annotations": {
            "readOnlyHint": read_only,
            "destructiveHint": false,
            "idempotentHint": read_only,
            "openWorldHint": false,
        },
    })
}

/// Tool descriptors for `tools/list`, including guidance for chats enabled after initialization.
#[must_use]
pub fn tool_definitions() -> Vec<Value> {
    let run_id = json!({"type": "integer", "minimum": 1});
    let background = json!({
        "type": "boolean",
        "description": "Return a run_id immediately. Otherwise wait for the full result.",
        "default": false,
    });
    vec![
        tool(
            TOOL_LIST_DELEGATION_TARGETS,
            &format!(
                "List allowed agents with readiness, read-only support, roles and limits. {DELEGATION_INSTRUCTIONS}"
            ),
            &json!({}),
            &[],
            true,
        ),
        tool(
            TOOL_DELEGATE_TASK,
            &format!("Start a focused task. {DELEGATION_INSTRUCTIONS}"),
            &json!({
                "task": {"type": "string", "description": "Full instructions. The subagent cannot see this conversation."},
                "title": {"type": "string", "maxLength": MAX_TITLE_CHARS},
                "target": {"type": "string", "description": "Target id from list_delegation_targets."},
                "role": {"type": "string", "description": "Role tag to select an agent. Read-only roles always prohibit writes."},
                "read_only": {"type": "boolean", "description": "Require a provider with read-only mode."},
                "background": background,
                "files": {"type": "array", "items": {"type": "string"}, "description": "Paths to inspect first, without contents."},
            }),
            &["task"],
            false,
        ),
        tool(
            WAIT,
            "Wait for any or all tasks. Returns finished results and the status of unfinished runs on timeout.",
            &json!({
                "run_ids": {"type": "array", "items": run_id, "minItems": 1, "maxItems": MAX_WAIT_IDS},
                "mode": {"type": "string", "enum": ["any", "all"], "default": "all"},
                "timeout_seconds": {"type": "integer", "minimum": 0, "maximum": MAX_WAIT_SECONDS, "default": 60},
            }),
            &["run_ids"],
            true,
        ),
        tool(
            STATUS,
            "Check a task's status, elapsed time and tool calls without waiting.",
            &json!({"run_id": run_id}),
            &["run_id"],
            true,
        ),
        tool(
            CANCEL,
            "Stop a running subagent.",
            &json!({"run_id": run_id}),
            &["run_id"],
            false,
        ),
        tool(
            CONTINUE,
            "Send a follow-up to a finished subagent in the same session within ten minutes. Use delegate_task if the session has ended.",
            &json!({"run_id": run_id, "message": {"type": "string"}, "background": background}),
            &["run_id", "message"],
            false,
        ),
    ]
}
