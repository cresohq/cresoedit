//! Read-only reader for Codex chats (`~/.codex/sessions/**/*.jsonl` + `session_index.jsonl`).

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use creso_agents::{
    ChatMessage, ChatMessageRole, ExternalTool, ProviderId, ToolCallInfo, ToolCallStatus,
};
use serde_json::Value;
use tracing::warn;

use super::paths::{
    BoundedLine, file_mtime_secs, normalize_project_path, parse_timestamp_secs, paths_match,
    read_bounded_line, summarize_tool_args, title_from_first_message, truncate_tool_output,
};
use super::{
    ExternalLocations, ExternalReader, ImportedTranscript, ReaderScan, ScannedChat, SourceLocation,
};

pub(super) struct CodexReader;

#[derive(Default)]
struct IndexEntry {
    title: String,
    updated_at_secs: u64,
}

impl ExternalReader for CodexReader {
    fn scan(&self, locations: &ExternalLocations, target_project: Option<&Path>) -> ReaderScan {
        let mut out = ReaderScan::default();
        let sessions_dir = locations.codex_dir.join("sessions");
        if !sessions_dir.is_dir() {
            return out;
        }
        let index = read_session_index(&locations.codex_dir.join("session_index.jsonl"));
        let mut files = Vec::new();
        collect_jsonl_files(&sessions_dir, &mut files);

        for path in files {
            match scan_codex_file(&path, &index, target_project) {
                ScanOutcome::Matched(chat) => out.chats.push(chat),
                ScanOutcome::Skipped => {}
                ScanOutcome::Unreadable => out.unreadable = out.unreadable.saturating_add(1),
            }
        }
        out
    }

    fn read_chat(&self, source: &SourceLocation) -> Result<ImportedTranscript, String> {
        read_codex_transcript(source)
    }
}

enum ScanOutcome {
    Matched(ScannedChat),
    Skipped,
    Unreadable,
}

fn collect_jsonl_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
        Err(err) => {
            warn!(path = %dir.display(), %err, "Could not read Codex sessions directory");
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_jsonl_files(&path, out);
        } else if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            out.push(path);
        }
    }
}

fn read_session_index(path: &Path) -> HashMap<String, IndexEntry> {
    let mut map = HashMap::new();
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return map,
        Err(err) => {
            warn!(path = %path.display(), %err, "Could not read Codex session index");
            return map;
        }
    };
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    while let Ok(state) = read_bounded_line(&mut reader, &mut line) {
        match state {
            BoundedLine::Eof => break,
            BoundedLine::TooLong => continue,
            BoundedLine::Line => {}
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let Some(id) = entry
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let title = entry
            .get("thread_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned();
        let updated_at_secs = entry
            .get("updated_at")
            .and_then(Value::as_str)
            .and_then(parse_timestamp_secs)
            .unwrap_or(0);
        map.insert(
            id.to_owned(),
            IndexEntry {
                title,
                updated_at_secs,
            },
        );
    }
    map
}

#[derive(Default)]
struct CodexScanState {
    session_id: Option<String>,
    cwd: Option<PathBuf>,
    meta_ts: u64,
    first_user_text: Option<String>,
}

impl CodexScanState {
    fn apply(&mut self, entry: &Value, target_project: Option<&Path>) -> bool {
        match entry.get("type").and_then(Value::as_str) {
            Some("session_meta") => {
                let Some(payload) = entry.get("payload") else {
                    return true;
                };
                if is_codex_subagent_meta(payload) {
                    return false;
                }
                if let Some(id) = payload
                    .get("id")
                    .or_else(|| payload.get("session_id"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    self.session_id = Some(id.to_owned());
                }
                if let Some(ts) = payload
                    .get("timestamp")
                    .or_else(|| entry.get("timestamp"))
                    .and_then(Value::as_str)
                    .and_then(parse_timestamp_secs)
                {
                    self.meta_ts = self.meta_ts.max(ts);
                }
                if let Some(raw_cwd) = payload.get("cwd").and_then(Value::as_str)
                    && !raw_cwd.is_empty()
                {
                    let path_cwd = PathBuf::from(raw_cwd);
                    if let Some(target) = target_project
                        && !paths_match(&path_cwd, target)
                    {
                        return false;
                    }
                    self.cwd = Some(normalize_project_path(&path_cwd));
                }
            }
            Some("response_item") if self.first_user_text.is_none() => {
                if let Some(payload) = entry.get("payload")
                    && let Some(text) = extract_codex_user_text(payload)
                {
                    self.first_user_text = Some(text);
                }
            }
            _ => {}
        }
        true
    }
}

fn scan_codex_file(
    path: &Path,
    index: &HashMap<String, IndexEntry>,
    target_project: Option<&Path>,
) -> ScanOutcome {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) => {
            warn!(path = %path.display(), %err, "Could not open Codex session file");
            return if target_project.is_none() {
                ScanOutcome::Unreadable
            } else {
                ScanOutcome::Skipped
            };
        }
    };
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    let mut state = CodexScanState::default();
    let mut saw_valid_json = false;
    let mut saw_any_line = false;

    loop {
        match read_bounded_line(&mut reader, &mut line) {
            Ok(BoundedLine::Eof) => break,
            Ok(BoundedLine::TooLong) => {
                saw_any_line = true;
                continue;
            }
            Ok(BoundedLine::Line) => {}
            Err(err) => {
                warn!(path = %path.display(), %err, "Failed reading Codex session file");
                return if target_project.is_none() || state.cwd.is_some() {
                    ScanOutcome::Unreadable
                } else {
                    ScanOutcome::Skipped
                };
            }
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        saw_any_line = true;

        if state.cwd.is_some() && state.first_user_text.is_some() {
            break;
        }

        let interesting = state.cwd.is_none()
            || trimmed.contains("\"session_meta\"")
            || (trimmed.contains("\"response_item\"") && trimmed.contains("\"user\""));
        if !interesting {
            continue;
        }

        let Ok(entry) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        saw_valid_json = true;
        if !state.apply(&entry, target_project) {
            return ScanOutcome::Skipped;
        }
    }

    if saw_any_line && !saw_valid_json {
        warn!(path = %path.display(), "Skipping damaged Codex session file");
        return if target_project.is_none() {
            ScanOutcome::Unreadable
        } else {
            ScanOutcome::Skipped
        };
    }

    finish_codex_scan(path, state, index, target_project)
}

fn finish_codex_scan(
    path: &Path,
    state: CodexScanState,
    index: &HashMap<String, IndexEntry>,
    target_project: Option<&Path>,
) -> ScanOutcome {
    let Some(project_path) = state.cwd else {
        return ScanOutcome::Skipped;
    };
    if let Some(target) = target_project
        && !paths_match(&project_path, target)
    {
        return ScanOutcome::Skipped;
    }
    let Some(first_user) = state.first_user_text else {
        return ScanOutcome::Skipped;
    };

    let external_id = state.session_id.unwrap_or_else(|| {
        path.file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
    });
    if external_id.is_empty() {
        return ScanOutcome::Skipped;
    }

    let indexed = index.get(&external_id);
    let title = indexed.filter(|entry| !entry.title.is_empty()).map_or_else(
        || title_from_first_message(&first_user),
        |e| e.title.clone(),
    );

    let known_ts = indexed
        .map_or(0, |entry| entry.updated_at_secs)
        .max(state.meta_ts);
    let updated_at_secs = if known_ts > 0 {
        known_ts
    } else {
        file_mtime_secs(path)
    };

    ScanOutcome::Matched(ScannedChat {
        tool: ExternalTool::Codex,
        external_id,
        project_path,
        title: title.clone(),
        updated_at_secs,
        source: SourceLocation {
            path: path.to_path_buf(),
            fallback_title: title,
            fallback_time_secs: updated_at_secs,
        },
    })
}

fn is_codex_subagent_meta(payload: &Value) -> bool {
    if payload
        .get("parent_thread_id")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty())
    {
        return true;
    }
    match payload.get("source") {
        Some(Value::Object(map)) => map.contains_key("subagent"),
        Some(Value::String(s)) => s.eq_ignore_ascii_case("subagent"),
        _ => false,
    }
}

fn read_codex_transcript(source: &SourceLocation) -> Result<ImportedTranscript, String> {
    let file = File::open(&source.path).map_err(|err| err.to_string())?;
    let mut reader = BufReader::new(file);
    let mut line = String::new();

    let mut messages: Vec<ChatMessage> = Vec::new();
    let mut call_positions: HashMap<String, (usize, usize)> = HashMap::new();
    let mut next_id: u64 = 1;
    let mut model_id: Option<String> = None;
    let mut last_ts: u64 = 0;
    let mut saw_valid_json = false;
    let mut saw_any_line = false;

    loop {
        match read_bounded_line(&mut reader, &mut line).map_err(|err| err.to_string())? {
            BoundedLine::Eof => break,
            BoundedLine::TooLong => {
                saw_any_line = true;
                warn!(path = %source.path.display(), "Skipping oversized JSON line in Codex chat");
                continue;
            }
            BoundedLine::Line => {}
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        saw_any_line = true;
        let Ok(entry) = serde_json::from_str::<Value>(trimmed) else {
            warn!(path = %source.path.display(), "Skipping damaged JSON line in Codex chat");
            continue;
        };
        saw_valid_json = true;

        let ts = entry
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_timestamp_secs);
        if let Some(secs) = ts {
            last_ts = last_ts.max(secs);
        }

        match entry.get("type").and_then(Value::as_str) {
            Some("turn_context") => {
                if let Some(model) = entry
                    .get("payload")
                    .and_then(|p| p.get("model"))
                    .and_then(Value::as_str)
                    .filter(|m| !m.is_empty())
                {
                    model_id = Some(model.to_owned());
                }
            }
            Some("response_item") => {
                let Some(payload) = entry.get("payload") else {
                    continue;
                };
                process_codex_response_item(
                    payload,
                    ts,
                    &mut next_id,
                    &mut messages,
                    &mut call_positions,
                );
            }
            _ => {}
        }
    }

    if saw_any_line && !saw_valid_json {
        return Err(String::from("no valid JSON lines in Codex session"));
    }

    let first_user = messages
        .iter()
        .find(|m| m.role == ChatMessageRole::User && !m.text.trim().is_empty())
        .map(|m| m.text.as_str())
        .ok_or_else(|| String::from("chat has no user messages"))?;

    let title = if source.fallback_title.trim().is_empty() {
        title_from_first_message(first_user)
    } else {
        source.fallback_title.clone()
    };

    let known_ts = last_ts.max(source.fallback_time_secs);
    let updated_at_secs = if known_ts > 0 {
        known_ts
    } else {
        file_mtime_secs(&source.path)
    };

    Ok(ImportedTranscript {
        title,
        updated_at_secs,
        model_id,
        messages: messages.into_iter().map(Arc::new).collect(),
    })
}

fn process_codex_response_item(
    payload: &Value,
    ts: Option<u64>,
    next_id: &mut u64,
    messages: &mut Vec<ChatMessage>,
    call_positions: &mut HashMap<String, (usize, usize)>,
) {
    match payload.get("type").and_then(Value::as_str) {
        Some("message") => match payload.get("role").and_then(Value::as_str) {
            Some("user") => {
                if let Some(text) = extract_codex_user_text(payload) {
                    messages.push(ChatMessage {
                        id: *next_id,
                        role: ChatMessageRole::User,
                        text,
                        thinking: String::new(),
                        tool_calls: Vec::new(),
                        context_chips: Vec::new(),
                        checkpoint: None,
                        plan: None,
                        is_streaming: false,
                        created_at_secs: ts,
                        provider: None,
                        answer_start: None,
                    });
                    *next_id = next_id.saturating_add(1);
                }
            }
            Some("assistant") => {
                if let Some(text) = extract_codex_assistant_text(payload)
                    && let Some(msg) = ensure_codex_assistant_message(messages, next_id, ts)
                {
                    if !msg.text.is_empty() {
                        msg.text.push_str("\n\n");
                    }
                    msg.text.push_str(&text);
                }
            }
            _ => {}
        },
        Some("reasoning") => {
            let summary = extract_codex_reasoning(payload);
            if !summary.is_empty()
                && let Some(msg) = ensure_codex_assistant_message(messages, next_id, ts)
            {
                if !msg.thinking.is_empty() {
                    msg.thinking.push_str("\n\n");
                }
                msg.thinking.push_str(&summary);
            }
        }
        Some("function_call" | "custom_tool_call") => {
            append_codex_tool_call(payload, ts, next_id, messages, call_positions);
        }
        Some("function_call_output" | "custom_tool_call_output") => {
            apply_codex_tool_output(payload, messages, call_positions);
        }
        _ => {}
    }
}

fn append_codex_tool_call(
    payload: &Value,
    ts: Option<u64>,
    next_id: &mut u64,
    messages: &mut Vec<ChatMessage>,
    call_positions: &mut HashMap<String, (usize, usize)>,
) {
    let call_id = payload
        .get("call_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let name = payload
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("tool")
        .to_owned();
    let raw_args = payload
        .get("arguments")
        .or_else(|| payload.get("input"))
        .cloned()
        .unwrap_or(Value::Null);
    let parsed_args = match &raw_args {
        Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or(raw_args),
        other => other.clone(),
    };
    let (summary, touched_files) = summarize_tool_args(&parsed_args);
    let _ = ensure_codex_assistant_message(messages, next_id, ts);
    let msg_idx = messages.len().saturating_sub(1);
    let Some(msg) = messages.get_mut(msg_idx) else {
        return;
    };
    let call_idx = msg.tool_calls.len();
    if !call_id.is_empty() {
        call_positions.insert(call_id.clone(), (msg_idx, call_idx));
    }
    msg.tool_calls.push(ToolCallInfo {
        call_id,
        name,
        summary,
        output: None,
        status: ToolCallStatus::Completed,
        touched_files,
        subagent: None,
        parent_call_id: None,
        mcp: None,
    });
}

fn apply_codex_tool_output(
    payload: &Value,
    messages: &mut [ChatMessage],
    call_positions: &HashMap<String, (usize, usize)>,
) {
    let Some(call_id) = payload.get("call_id").and_then(Value::as_str) else {
        return;
    };
    let Some(&(msg_idx, call_idx)) = call_positions.get(call_id) else {
        return;
    };
    let Some(call) = messages
        .get_mut(msg_idx)
        .and_then(|m| m.tool_calls.get_mut(call_idx))
    else {
        return;
    };
    if let Some(output) = extract_codex_output_text(payload.get("output")) {
        call.output = Some(truncate_tool_output(&output));
    }
}

fn ensure_codex_assistant_message<'a>(
    messages: &'a mut Vec<ChatMessage>,
    next_id: &mut u64,
    ts: Option<u64>,
) -> Option<&'a mut ChatMessage> {
    let needs_new = !messages
        .last()
        .is_some_and(|m| m.role == ChatMessageRole::Assistant);
    if needs_new {
        messages.push(ChatMessage {
            id: *next_id,
            role: ChatMessageRole::Assistant,
            text: String::new(),
            thinking: String::new(),
            tool_calls: Vec::new(),
            context_chips: Vec::new(),
            checkpoint: None,
            plan: None,
            is_streaming: false,
            created_at_secs: ts,
            provider: Some(ProviderId::Codex),
            answer_start: None,
        });
        *next_id = next_id.saturating_add(1);
    }
    messages.last_mut()
}

fn extract_codex_user_text(payload: &Value) -> Option<String> {
    if payload.get("type").and_then(Value::as_str) != Some("message")
        || payload.get("role").and_then(Value::as_str) != Some("user")
    {
        return None;
    }
    let blocks = payload.get("content")?.as_array()?;
    let mut parts = Vec::new();
    for block in blocks {
        let kind = block.get("type").and_then(Value::as_str);
        if !matches!(kind, Some("input_text" | "text")) {
            continue;
        }
        let Some(text) = block.get("text").and_then(Value::as_str) else {
            continue;
        };
        let trimmed = text.trim();
        if trimmed.is_empty() || is_codex_injected_context(trimmed) {
            continue;
        }
        parts.push(trimmed);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n\n"))
    }
}

fn is_codex_injected_context(text: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "# AGENTS.md instructions",
        "<environment_context>",
        "<INSTRUCTIONS>",
        "<permissions instructions>",
        "<collaboration_mode>",
        "<user_instructions>",
        "<turn_aborted>",
    ];
    PREFIXES.iter().any(|prefix| text.starts_with(prefix))
}

fn extract_codex_assistant_text(payload: &Value) -> Option<String> {
    let blocks = payload.get("content")?.as_array()?;
    let parts: Vec<&str> = blocks
        .iter()
        .filter(|b| {
            matches!(
                b.get("type").and_then(Value::as_str),
                Some("output_text" | "text")
            )
        })
        .filter_map(|b| b.get("text").and_then(Value::as_str))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

fn extract_codex_reasoning(payload: &Value) -> String {
    let Some(summary) = payload.get("summary").and_then(Value::as_array) else {
        return String::new();
    };
    let parts: Vec<&str> = summary
        .iter()
        .filter_map(|item| item.get("text").and_then(Value::as_str))
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    parts.join("\n")
}

fn extract_codex_output_text(output: Option<&Value>) -> Option<String> {
    match output? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Array(items) => {
            let parts: Vec<&str> = items
                .iter()
                .filter_map(|i| i.get("text").and_then(Value::as_str))
                .filter(|t| !t.is_empty())
                .collect();
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
        Value::Object(_) => serde_json::to_string(output?)
            .inspect_err(|err| warn!(%err, "Could not serialize Codex tool output"))
            .ok(),
        _ => None,
    }
}
