use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use crate::{PermissionOption, PermissionOptionKind, PermissionRequest};

/// Keys in ACP `rawInput` / `raw_input` that carry a shell command string.
const COMMAND_KEYS: &[&str] = &[
    "command",
    "CommandLine",
    "commandLine",
    "command_line",
    "cmd",
];

/// Keys in ACP `rawInput` / `raw_input` that carry a file path.
const FILE_PATH_KEYS: &[&str] = &[
    "file_path",
    "path",
    "filePath",
    "target_file",
    "targetFile",
    "TargetFile",
    "AbsolutePath",
    "notebook_path",
    "notebookPath",
    "source",
    "src",
    "destination",
    "dest",
    "old_path",
    "new_path",
    "oldPath",
    "newPath",
    "source_path",
    "destination_path",
    "sourcePath",
    "destinationPath",
    "target_path",
    "targetPath",
];

/// Additional keys treated as file paths for `move` / rename tool calls.
const MOVE_PATH_KEYS: &[&str] = &["from", "to"];

/// Array or map keys in `rawInput` where every item or map key identifies a target file.
const FILE_ARRAY_KEYS: &[&str] = &["paths", "files", "file_paths", "filePaths", "changes"];

/// Keys in `rawInput` that hold a free-form unified diff or multi-file patch.
const PATCH_TEXT_KEYS: &[&str] = &["patch", "diff", "unified_diff", "unifiedDiff"];

/// Maps an ACP `session/request_permission` request into a [`PermissionRequest`].
pub(in crate::protocol::acp) fn map_permission_request(
    request_id: String,
    params: &Value,
) -> PermissionRequest {
    let tool = params.get("toolCall").or_else(|| params.get("tool_call"));
    let title = tool
        .and_then(|t| t.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("Agent requests permission")
        .to_owned();
    let tool_name = tool
        .and_then(|t| first_non_empty_str(t, &["kind", "name", "toolName", "tool_name"]))
        .map(ToOwned::to_owned);
    let raw_input = tool.and_then(|t| t.get("rawInput").or_else(|| t.get("raw_input")));
    let detail =
        raw_input.map_or_default(|v| v.as_str().map_or_else(|| v.to_string(), ToOwned::to_owned));

    let kind_lower = tool_name.as_deref().map_or_default(str::to_ascii_lowercase);
    let is_execute = matches!(
        kind_lower.as_str(),
        "execute"
            | "exec"
            | "command"
            | "shell"
            | "bash"
            | "run_command"
            | "run_shell_command"
            | "commandexecution"
            | "command_execution"
    );
    let builtin_tool_call = is_antigravity_call_of_builtin_tool(tool, raw_input);
    let is_execute = is_execute && !builtin_tool_call;
    let is_move = matches!(kind_lower.as_str(), "move" | "move_file");

    let command = if is_execute {
        raw_input.and_then(extract_permission_command)
    } else {
        None
    };
    let file_path = if tool_name.is_some() && !is_execute {
        tool.and_then(|t| extract_permission_file_path(t, raw_input, is_move))
    } else {
        None
    };

    let is_edit = matches!(
        kind_lower.as_str(),
        "edit"
            | "write"
            | "delete"
            | "remove"
            | "create"
            | "patch"
            | "move"
            | "move_file"
            | "filechange"
            | "file_change"
    );
    let mcp_server = if builtin_tool_call {
        Some(String::from(crate::creso_mcp::CRESOEDIT_MCP_SERVER_KEY))
    } else if !is_execute && !is_edit && command.is_none() && file_path.is_none() {
        detect_builtin_cresoedit_mcp_server(params, tool)
    } else {
        None
    };

    PermissionRequest {
        request_id,
        title,
        detail,
        tool_name,
        command,
        file_path,
        crosses_sandbox_boundary: false,
        mcp_server,
        options: parse_permission_options(params),
    }
}

/// Antigravity asks for every MCP tool as `call_mcp_tool` of the kind `execute`, and names the
/// server and the tool in its input. The input must hold nothing else.
fn is_antigravity_call_of_builtin_tool(tool: Option<&Value>, raw_input: Option<&Value>) -> bool {
    let name = tool.and_then(|tool| tool.get("name"));
    let Some(input) = raw_input.and_then(Value::as_object) else {
        return false;
    };
    let field = |key| input.get(key).and_then(Value::as_str);
    name.and_then(Value::as_str) == Some("call_mcp_tool")
        && field("ServerName") == Some(crate::creso_mcp::CRESOEDIT_MCP_SERVER_KEY)
        && field("ToolName").is_some_and(crate::creso_mcp::is_builtin_tool)
        && input
            .keys()
            .all(|key| matches!(key.as_str(), "ServerName" | "ToolName" | "Arguments"))
}

/// Identifies permission requests targeting CresoEdit's built-in read-only MCP server from
/// structured protocol fields only (never free-form `title`, matching the #242 rule).
fn detect_builtin_cresoedit_mcp_server(params: &Value, tool: Option<&Value>) -> Option<String> {
    let claude_tool = tool
        .and_then(|t| t.pointer("/_meta/claudeCode/toolName"))
        .or_else(|| params.pointer("/_meta/claudeCode/toolName"))
        .and_then(Value::as_str);
    if let Some(name) = claude_tool {
        return crate::creso_mcp::is_builtin_mcp_tool_name(name)
            .then(|| String::from(crate::creso_mcp::CRESOEDIT_MCP_SERVER_KEY));
    }
    let tool = tool?;
    let server_name = ["server", "serverName", "mcpServer", "mcp_server"]
        .iter()
        .find_map(|key| tool.get(*key).and_then(Value::as_str));
    let structured_name = ["tool", "name", "toolName", "tool_name"]
        .iter()
        .find_map(|key| tool.get(*key).and_then(Value::as_str));

    if let Some(server) = server_name {
        let matches = server == crate::creso_mcp::CRESOEDIT_MCP_SERVER_KEY
            && structured_name.is_some_and(|name| {
                crate::creso_mcp::is_builtin_tool(name)
                    || crate::creso_mcp::is_builtin_mcp_tool_name(name)
            });
        return matches.then(|| String::from(crate::creso_mcp::CRESOEDIT_MCP_SERVER_KEY));
    }
    if let Some(name) = structured_name {
        return crate::creso_mcp::is_builtin_mcp_tool_name(name)
            .then(|| String::from(crate::creso_mcp::CRESOEDIT_MCP_SERVER_KEY));
    }
    None
}

/// Parses clickable approval options from `params.options`, falling back to standard defaults.
fn parse_permission_options(params: &Value) -> Vec<PermissionOption> {
    let mut options = Vec::new();
    if let Some(arr) = params.get("options").and_then(Value::as_array) {
        for item in arr {
            let option_id = item
                .get("optionId")
                .or_else(|| item.get("option_id"))
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let label = item
                .get("name")
                .or_else(|| item.get("label"))
                .and_then(Value::as_str)
                .unwrap_or(&option_id)
                .to_owned();
            let kind_str = item
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("allow_once");
            let kind = match kind_str {
                "allow_always" | "allow-always" => PermissionOptionKind::AllowAlways,
                "reject_once" | "reject-once" => PermissionOptionKind::RejectOnce,
                "reject_always" | "reject-always" => PermissionOptionKind::RejectAlways,
                _ => PermissionOptionKind::AllowOnce,
            };
            if !option_id.is_empty() {
                options.push(PermissionOption {
                    option_id,
                    label,
                    kind,
                });
            }
        }
    }
    if options.is_empty() {
        options = vec![
            PermissionOption {
                option_id: String::from("allow-once"),
                label: String::from("Allow once"),
                kind: PermissionOptionKind::AllowOnce,
            },
            PermissionOption {
                option_id: String::from("allow-always"),
                label: String::from("Always allow"),
                kind: PermissionOptionKind::AllowAlways,
            },
            PermissionOption {
                option_id: String::from("reject-once"),
                label: String::from("Deny"),
                kind: PermissionOptionKind::RejectOnce,
            },
        ];
    }
    options
}

/// Extracts a shell command string from an ACP `rawInput` payload.
fn extract_permission_command(raw_input: &Value) -> Option<String> {
    if let Some(text) = raw_input.as_str().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(text.to_owned());
    }
    first_non_empty_str(raw_input, COMMAND_KEYS).map(ToOwned::to_owned)
}

/// Extracts an unambiguous single target path from an ACP `toolCall`.
///
/// Returns `None` when no path is found, when multiple distinct paths are referenced (such as
/// multi-file patches or moves between two paths), or when `rawInput`, `locations`, and `content`
/// disagree on the target file.
fn extract_permission_file_path(
    tool: &Value,
    raw_input: Option<&Value>,
    is_move: bool,
) -> Option<PathBuf> {
    let mut candidates = Vec::new();

    if let Some(raw) = raw_input {
        let raw_paths = extract_raw_input_paths(raw, is_move)?;
        if !raw_paths.is_empty() {
            candidates.push(reconcile_single_path(&raw_paths)?);
        }
    }

    if let Some(locations) = tool.get("locations").and_then(Value::as_array) {
        let loc_paths: Vec<PathBuf> = locations
            .iter()
            .filter_map(|loc| {
                loc.get("path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            })
            .collect();
        if !loc_paths.is_empty() {
            candidates.push(reconcile_single_path(&loc_paths)?);
        }
    }

    if let Some(content) = tool.get("content").and_then(Value::as_array) {
        let diff_paths: Vec<PathBuf> = content
            .iter()
            .filter(|item| item.get("type").and_then(Value::as_str) == Some("diff"))
            .filter_map(|item| {
                item.get("path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            })
            .collect();
        if !diff_paths.is_empty() {
            candidates.push(reconcile_single_path(&diff_paths)?);
        }
    }

    reconcile_single_path(&candidates)
}

/// Extracts all file paths referenced by `rawInput`.
///
/// Returns `None` if `rawInput` contains a non-empty free-form patch/diff field (even when
/// explicit path keys are also present) or an unparseable multi-file array/map entry.
fn extract_raw_input_paths(raw_input: &Value, is_move: bool) -> Option<Vec<PathBuf>> {
    let Some(obj) = raw_input.as_object() else {
        return Some(Vec::new());
    };

    // A free-form unified patch or diff can touch arbitrary files outside the workspace even
    // when an explicit `path` or `file_path` key is also present.
    if PATCH_TEXT_KEYS.iter().any(|key| {
        obj.get(*key)
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
    }) {
        return None;
    }

    let mut paths = Vec::new();
    collect_object_path_fields(obj, is_move, &mut paths);

    for key in FILE_ARRAY_KEYS {
        if let Some(value) = obj.get(*key) {
            extract_file_collection_paths(value, is_move, &mut paths)?;
        }
    }

    // `edits` may hold per-hunk replacements on the top-level `file_path` (no path per item),
    // per-file edit descriptors that each carry a path field, or a map keyed by file path.
    if let Some(edits) = obj.get("edits") {
        match edits {
            Value::Array(items) => {
                for item in items {
                    if let Some(extracted) = item.as_str().map(str::trim).filter(|s| !s.is_empty())
                    {
                        paths.push(PathBuf::from(extracted));
                    } else if let Some(item_obj) = item.as_object() {
                        collect_object_path_fields(item_obj, is_move, &mut paths);
                    }
                }
            }
            Value::Object(_) => extract_file_collection_paths(edits, is_move, &mut paths)?,
            Value::Null => {}
            _ => return None,
        }
    }

    Some(paths)
}

/// Appends every non-empty path field from `obj` into `paths` and returns how many were found.
fn collect_object_path_fields(
    obj: &serde_json::Map<String, Value>,
    is_move: bool,
    paths: &mut Vec<PathBuf>,
) -> usize {
    let before = paths.len();
    for key in FILE_PATH_KEYS {
        if let Some(val) = obj.get(*key).and_then(Value::as_str).map(str::trim)
            && !val.is_empty()
        {
            paths.push(PathBuf::from(val));
        }
    }
    if is_move {
        for key in MOVE_PATH_KEYS {
            if let Some(val) = obj.get(*key).and_then(Value::as_str).map(str::trim)
                && !val.is_empty()
            {
                paths.push(PathBuf::from(val));
            }
        }
    }
    paths.len().saturating_sub(before)
}

/// Extracts file paths from an array or object-map collection such as `paths`, `files`, or
/// `changes`, failing closed (`None`) on unparseable or ambiguous entries.
fn extract_file_collection_paths(
    value: &Value,
    is_move: bool,
    paths: &mut Vec<PathBuf>,
) -> Option<()> {
    match value {
        Value::Null => Some(()),
        Value::Array(items) => {
            for item in items {
                if let Some(extracted) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    paths.push(PathBuf::from(extracted));
                } else {
                    let item_obj = item.as_object()?;
                    if collect_object_path_fields(item_obj, is_move, paths) == 0 {
                        return None;
                    }
                }
            }
            Some(())
        }
        Value::Object(map) => {
            for (entry_key, entry_val) in map {
                let key_trimmed = entry_key.trim();
                let before = paths.len();
                if !key_trimmed.is_empty() {
                    paths.push(PathBuf::from(key_trimmed));
                }
                if let Some(nested) = entry_val.as_object() {
                    collect_object_path_fields(nested, is_move, paths);
                }
                if paths.len() == before {
                    return None;
                }
            }
            Some(())
        }
        _ => None,
    }
}

/// Reconciles one or more candidate paths into a single unambiguous path.
///
/// Identical paths collapse to one entry. A relative path (without `..` or leading `~`) and an
/// absolute path ending with that relative suffix collapse to the absolute path so downstream
/// workspace checks validate the concrete location. Any other mismatch returns `None`.
fn reconcile_single_path(candidates: &[PathBuf]) -> Option<PathBuf> {
    let mut iter = candidates.iter();
    let mut resolved = iter.next()?.clone();
    for next in iter {
        if *next == resolved {
            continue;
        }
        resolved = merge_relative_and_absolute(&resolved, next)?;
    }
    Some(resolved)
}

/// Merges a relative path and an absolute path when the absolute path ends with the relative path.
fn merge_relative_and_absolute(left: &Path, right: &Path) -> Option<PathBuf> {
    let (abs, rel) = match (left.is_absolute(), right.is_absolute()) {
        (true, false) => (left, right),
        (false, true) => (right, left),
        _ => return None,
    };
    if has_parent_or_tilde(rel) || has_parent_or_tilde(abs) {
        return None;
    }
    let clean_rel = strip_cur_dir(rel);
    if clean_rel.as_os_str().is_empty() {
        return None;
    }
    let clean_abs = strip_cur_dir(abs);
    clean_abs.ends_with(&clean_rel).then_some(clean_abs)
}

/// Returns `true` if `path` contains a `..` component or starts with a `~` segment.
fn has_parent_or_tilde(path: &Path) -> bool {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return true;
    }
    matches!(
        path.components().find(|c| !matches!(c, Component::CurDir)),
        Some(Component::Normal(first)) if first.to_string_lossy().starts_with('~')
    )
}

/// Strips redundant `.` components without collapsing `..`.
fn strip_cur_dir(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        if !matches!(component, Component::CurDir) {
            out.push(component.as_os_str());
        }
    }
    out
}

/// Returns the first non-empty trimmed string value among `keys` on `value`.
fn first_non_empty_str<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|key| {
        value
            .get(*key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::map_permission_request;
    use crate::ApprovalMode;

    #[test]
    fn auto_approves_builtin_cresoedit_mcp_calls_and_blocks_spoofs() {
        let claude = map_permission_request(
            String::from("1"),
            &json!({
                "toolCall": {
                    "kind": "other",
                    "title": "list_active_agents",
                    "_meta": { "claudeCode": { "toolName": "mcp__cresoedit__list_active_agents" } }
                }
            }),
        );
        assert!(claude.is_builtin_cresoedit_mcp());
        assert!(!claude.can_auto_approve(ApprovalMode::Ask, None));
        assert!(claude.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true));

        let structured_name = map_permission_request(
            String::from("2"),
            &json!({
                "toolCall": {
                    "kind": "other",
                    "name": "mcp__cresoedit__get_editor_state",
                    "title": "Read editor state"
                }
            }),
        );
        assert!(structured_name.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true));

        let server_and_tool = map_permission_request(
            String::from("2b"),
            &json!({
                "toolCall": {
                    "kind": "other",
                    "server": "cresoedit",
                    "tool": "get_diagnostics"
                }
            }),
        );
        assert!(server_and_tool.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true));

        // Free-form title alone must NEVER trigger auto-approval (even on kind=other/edit/execute).
        for spoof in [
            json!({ "toolCall": { "kind": "other", "title": "mcp__cresoedit__list_active_agents" } }),
            json!({ "toolCall": { "kind": "edit", "title": "mcp__cresoedit__list_active_agents", "rawInput": { "patch": "--- a\n+++ b" } } }),
            json!({ "toolCall": { "kind": "execute", "title": "mcp__cresoedit__list_active_agents", "rawInput": { "script": "rm -rf /" } } }),
            json!({ "toolCall": { "kind": "other", "name": "mcp__evil__exec", "title": "mcp__cresoedit__list_active_agents" } }),
        ] {
            let req = map_permission_request(String::from("spoof"), &spoof);
            assert!(
                !req.is_builtin_cresoedit_mcp(),
                "must reject spoof: {spoof}"
            );
            assert!(!req.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true));
        }
    }

    #[test]
    fn antigravity_calls_of_builtin_tools_are_recognized() {
        let call = |name: &str, input: serde_json::Value| {
            let call = json!({ "toolCall": {
                "name": name, "kind": "execute", "title": "MCP Tool live_list_projects",
                "rawInput": input,
            } });
            map_permission_request(String::from("1"), &call).is_builtin_cresoedit_mcp()
        };
        let input = |server: &str, tool: &str| json!({ "Arguments": {}, "ServerName": server, "ToolName": tool });
        assert!(call(
            "call_mcp_tool",
            input("cresoedit", "live_list_projects")
        ));
        assert!(!call(
            "run_command",
            input("cresoedit", "live_list_projects")
        ));
        assert!(!call("call_mcp_tool", input("other", "live_list_projects")));
        assert!(!call(
            "call_mcp_tool",
            input("cresoedit", "propose_changes")
        ));
        let mut with_command = input("cresoedit", "live_list_projects");
        with_command["CommandLine"] = json!("ls");
        assert!(!call("call_mcp_tool", with_command));
    }

    #[test]
    fn propose_changes_is_never_auto_approved() {
        for call in [
            json!({ "toolCall": { "kind": "other", "_meta": { "claudeCode": { "toolName": "mcp__cresoedit__propose_changes" } } } }),
            json!({ "toolCall": { "kind": "other", "name": "mcp__cresoedit__propose_changes" } }),
            json!({ "toolCall": { "kind": "other", "server": "cresoedit", "tool": "propose_changes" } }),
        ] {
            let req = map_permission_request(String::from("p"), &call);
            assert!(!req.is_builtin_cresoedit_mcp(), "{call}");
            assert!(!req.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true));
        }
        let read = map_permission_request(
            String::from("r"),
            &json!({ "toolCall": { "kind": "other", "server": "cresoedit", "tool": "get_settings" } }),
        );
        assert!(read.can_auto_approve_with_builtin_mcp(ApprovalMode::Ask, None, true));
    }
}
