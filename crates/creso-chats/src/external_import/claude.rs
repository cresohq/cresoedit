//! Read-only reader for Claude Code chats (`~/.claude/projects/*/*.jsonl`).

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
    BoundedLine, extract_json_timestamp_secs, file_mtime_secs, normalize_project_path,
    parse_timestamp_secs, paths_match, read_bounded_line, summarize_tool_args,
    title_from_first_message, truncate_tool_output,
};
use super::{
    ExternalLocations, ExternalReader, ImportedTranscript, ReaderScan, ScannedChat, SourceLocation,
};

pub(super) struct ClaudeReader;

impl ExternalReader for ClaudeReader {
    fn scan(&self, locations: &ExternalLocations, target_project: Option<&Path>) -> ReaderScan {
        let mut out = ReaderScan::default();
        let projects_dir = locations.claude_dir.join("projects");
        let project_dirs = match fs::read_dir(&projects_dir) {
            Ok(dirs) => dirs,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return out,
            Err(err) => {
                warn!(path = %projects_dir.display(), %err, "Could not list Claude Code projects");
                return out;
            }
        };

        for dir_entry in project_dirs.flatten() {
            let dir_path = dir_entry.path();
            if !dir_path.is_dir() {
                continue;
            }
            let files = match fs::read_dir(&dir_path) {
                Ok(files) => files,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => {
                    warn!(path = %dir_path.display(), %err, "Could not list Claude Code project folder");
                    continue;
                }
            };
            // Only direct `*.jsonl` children — nested `*/subagents/*.jsonl` are skipped.
            for file_entry in files.flatten() {
                let path = file_entry.path();
                if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                    continue;
                }
                match scan_claude_file(&path, target_project) {
                    ScanOutcome::Matched(chat) => out.chats.push(chat),
                    ScanOutcome::Skipped => {}
                    ScanOutcome::Unreadable => out.unreadable = out.unreadable.saturating_add(1),
                }
            }
        }
        out
    }

    fn read_chat(&self, source: &SourceLocation) -> Result<ImportedTranscript, String> {
        read_claude_transcript(source)
    }
}

enum ScanOutcome {
    Matched(ScannedChat),
    Skipped,
    Unreadable,
}

#[derive(Default)]
struct ClaudeScanState {
    session_id: Option<String>,
    cwd: Option<PathBuf>,
    ai_title: Option<String>,
    custom_title: Option<String>,
    first_user_text: Option<String>,
    last_ts: u64,
    is_sidechain_file: bool,
}

impl ClaudeScanState {
    /// Applies one parsed JSONL entry; returns `false` if `target_project` mismatches.
    fn apply(&mut self, entry: &Value, target_project: Option<&Path>) -> bool {
        if entry.get("isSidechain").and_then(Value::as_bool) == Some(true)
            && self.first_user_text.is_none()
        {
            self.is_sidechain_file = true;
        }
        if self.session_id.is_none()
            && let Some(id) = entry.get("sessionId").and_then(Value::as_str)
            && !id.is_empty()
        {
            self.session_id = Some(id.to_owned());
        }
        if self.cwd.is_none()
            && let Some(raw_cwd) = entry.get("cwd").and_then(Value::as_str)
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
        if let Some(ts) = entry
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_timestamp_secs)
        {
            self.last_ts = self.last_ts.max(ts);
        }
        match entry.get("type").and_then(Value::as_str) {
            Some("ai-title") => {
                if let Some(title) = entry.get("aiTitle").and_then(Value::as_str)
                    && !title.trim().is_empty()
                {
                    self.ai_title = Some(title.trim().to_owned());
                }
            }
            Some("custom-title") => {
                if let Some(title) = entry.get("customTitle").and_then(Value::as_str)
                    && !title.trim().is_empty()
                {
                    self.custom_title = Some(title.trim().to_owned());
                }
            }
            Some("user") if self.first_user_text.is_none() => {
                if entry.get("isSidechain").and_then(Value::as_bool) != Some(true)
                    && entry.get("isMeta").and_then(Value::as_bool) != Some(true)
                    && let Some(text) = extract_claude_user_text(entry)
                {
                    self.first_user_text = Some(text);
                }
            }
            _ => {}
        }
        true
    }
}

fn damaged_file(path: &Path, target: Option<&Path>) -> ScanOutcome {
    if let Some(target) = target
        && let Some(dir) = path
            .parent()
            .and_then(Path::file_name)
            .and_then(|d| d.to_str())
        && (dir.starts_with('-') || dir.get(1..).is_some_and(|s| s.starts_with("--")))
    {
        let encoded = target
            .to_string_lossy()
            .replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        if dir != encoded {
            return ScanOutcome::Skipped;
        }
    }
    ScanOutcome::Unreadable
}

fn scan_claude_file(path: &Path, target_project: Option<&Path>) -> ScanOutcome {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) => {
            warn!(path = %path.display(), %err, "Could not open Claude Code chat file");
            return damaged_file(path, target_project);
        }
    };
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    let mut state = ClaudeScanState::default();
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
                warn!(path = %path.display(), %err, "Failed reading Claude Code chat file");
                return damaged_file(path, target_project);
            }
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        saw_any_line = true;

        if let Some(ts) = extract_json_timestamp_secs(trimmed) {
            state.last_ts = state.last_ts.max(ts);
        }

        let interesting = state.cwd.is_none()
            || state.first_user_text.is_none()
            || trimmed.contains("\"ai-title\"")
            || trimmed.contains("\"custom-title\"");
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
        if target_project.is_none() && state.first_user_text.is_some() && state.cwd.is_some() {
            state.last_ts = state
                .last_ts
                .max(super::paths::latest_timestamp(path).unwrap_or_default());
            break;
        }
    }

    if saw_any_line && !saw_valid_json {
        warn!(path = %path.display(), "Skipping damaged Claude Code chat file");
        return damaged_file(path, target_project);
    }
    finish_claude_scan(path, state, target_project)
}

fn finish_claude_scan(
    path: &Path,
    state: ClaudeScanState,
    target_project: Option<&Path>,
) -> ScanOutcome {
    if state.is_sidechain_file && state.first_user_text.is_none() {
        return ScanOutcome::Skipped;
    }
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
    let title = state
        .custom_title
        .or(state.ai_title)
        .unwrap_or_else(|| title_from_first_message(&first_user));
    let updated_at_secs = if state.last_ts > 0 {
        state.last_ts
    } else {
        file_mtime_secs(path)
    };

    ScanOutcome::Matched(ScannedChat {
        tool: ExternalTool::ClaudeCode,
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

#[derive(Default)]
struct ClaudeTranscriptState {
    messages: Vec<ChatMessage>,
    call_positions: HashMap<String, (usize, usize)>,
    next_id: u64,
    ai_title: Option<String>,
    custom_title: Option<String>,
    model_id: Option<String>,
    last_ts: u64,
}

impl ClaudeTranscriptState {
    fn apply(&mut self, entry: &Value) {
        if entry.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            return;
        }
        let ts = entry
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_timestamp_secs);
        if let Some(secs) = ts {
            self.last_ts = self.last_ts.max(secs);
        }
        match entry.get("type").and_then(Value::as_str) {
            Some("ai-title") => {
                if let Some(t) = entry.get("aiTitle").and_then(Value::as_str)
                    && !t.trim().is_empty()
                {
                    self.ai_title = Some(t.trim().to_owned());
                }
            }
            Some("custom-title") => {
                if let Some(t) = entry.get("customTitle").and_then(Value::as_str)
                    && !t.trim().is_empty()
                {
                    self.custom_title = Some(t.trim().to_owned());
                }
            }
            Some("user") => {
                apply_claude_tool_results(entry, &mut self.messages, &self.call_positions);
                if entry.get("isMeta").and_then(Value::as_bool) != Some(true)
                    && let Some(text) = extract_claude_user_text(entry)
                {
                    self.messages.push(ChatMessage {
                        id: self.next_id,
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
                    self.next_id = self.next_id.saturating_add(1);
                }
            }
            Some("assistant") => {
                if let Some(model) = entry
                    .get("message")
                    .and_then(|m| m.get("model"))
                    .and_then(Value::as_str)
                    .filter(|m| !m.is_empty() && !m.starts_with('<'))
                {
                    self.model_id = Some(model.to_owned());
                }
                append_claude_assistant_entry(
                    entry,
                    ts,
                    &mut self.next_id,
                    &mut self.messages,
                    &mut self.call_positions,
                );
            }
            _ => {}
        }
    }
}

fn read_claude_transcript(source: &SourceLocation) -> Result<ImportedTranscript, String> {
    let file = File::open(&source.path).map_err(|err| err.to_string())?;
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    let mut state = ClaudeTranscriptState {
        next_id: 1,
        ..ClaudeTranscriptState::default()
    };
    let mut saw_valid_json = false;
    let mut saw_any_line = false;

    loop {
        match read_bounded_line(&mut reader, &mut line).map_err(|err| err.to_string())? {
            BoundedLine::Eof => break,
            BoundedLine::TooLong => {
                saw_any_line = true;
                warn!(path = %source.path.display(), "Skipping oversized JSON line in Claude Code chat");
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
            warn!(path = %source.path.display(), "Skipping damaged JSON line in Claude Code chat");
            continue;
        };
        saw_valid_json = true;
        state.apply(&entry);
    }

    if saw_any_line && !saw_valid_json {
        return Err(String::from("no valid JSON lines in Claude Code chat"));
    }

    let first_user = state
        .messages
        .iter()
        .find(|m| m.role == ChatMessageRole::User && !m.text.trim().is_empty())
        .map(|m| m.text.as_str())
        .ok_or_else(|| String::from("chat has no user messages"))?;

    let title = state
        .custom_title
        .or(state.ai_title)
        .or_else(|| {
            (!source.fallback_title.trim().is_empty()).then(|| source.fallback_title.clone())
        })
        .unwrap_or_else(|| title_from_first_message(first_user));

    let updated_at_secs = if state.last_ts > 0 {
        state.last_ts
    } else if source.fallback_time_secs > 0 {
        source.fallback_time_secs
    } else {
        file_mtime_secs(&source.path)
    };

    Ok(ImportedTranscript {
        title,
        updated_at_secs,
        model_id: state.model_id,
        messages: state.messages.into_iter().map(Arc::new).collect(),
    })
}

fn extract_claude_user_text(entry: &Value) -> Option<String> {
    let content = entry.get("message")?.get("content")?;
    let raw = match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => {
            let mut parts = Vec::new();
            for block in blocks {
                if block.get("type").and_then(Value::as_str) == Some("text")
                    && let Some(text) = block.get("text").and_then(Value::as_str)
                    && !text.trim().is_empty()
                {
                    parts.push(text);
                }
            }
            parts.join("\n\n")
        }
        _ => return None,
    };
    let trimmed = raw.trim();
    if let Some(command) = trimmed.strip_prefix("<command-name>") {
        let (name, rest) = command.split_once("</command-name>")?;
        let name = name.trim().trim_start_matches('/');
        if matches!(
            name,
            "" | "clear"
                | "exit"
                | "help"
                | "login"
                | "logout"
                | "config"
                | "model"
                | "cost"
                | "status"
                | "theme"
                | "resume"
        ) {
            return None;
        }
        let args = rest
            .split_once("<command-args>")
            .and_then(|(_, s)| s.split_once("</command-args>"))
            .map_or("", |(s, _)| s.trim());
        return Some(format!("/{name} {args}").trim_end().to_owned());
    }
    if trimmed.is_empty() || is_claude_local_command_noise(trimmed) {
        return None;
    }
    Some(trimmed.to_owned())
}

fn is_claude_local_command_noise(text: &str) -> bool {
    text.starts_with("<local-command-caveat>")
        || text.starts_with("<local-command-stdout>")
        || text.starts_with("<local-command-stderr>")
}

fn apply_claude_tool_results(
    entry: &Value,
    messages: &mut [ChatMessage],
    call_positions: &HashMap<String, (usize, usize)>,
) {
    let Some(blocks) = entry
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
    else {
        return;
    };
    for block in blocks {
        if block.get("type").and_then(Value::as_str) != Some("tool_result") {
            continue;
        }
        let Some(id) = block.get("tool_use_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(&(msg_idx, call_idx)) = call_positions.get(id) else {
            continue;
        };
        let Some(call) = messages
            .get_mut(msg_idx)
            .and_then(|m| m.tool_calls.get_mut(call_idx))
        else {
            continue;
        };
        let is_error = block
            .get("is_error")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        call.status = if is_error {
            ToolCallStatus::Failed
        } else {
            ToolCallStatus::Completed
        };
        if let Some(output) = extract_tool_result_text(block.get("content")) {
            call.output = Some(truncate_tool_output(&output));
        }
    }
}

fn extract_tool_result_text(content: Option<&Value>) -> Option<String> {
    match content? {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Array(blocks) => {
            let parts: Vec<&str> = blocks
                .iter()
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .filter(|t| !t.is_empty())
                .collect();
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
        _ => None,
    }
}

fn parse_claude_assistant_blocks(content: &Value) -> (Vec<String>, Vec<String>, Vec<ToolCallInfo>) {
    let mut text_parts = Vec::new();
    let mut thinking_parts = Vec::new();
    let mut new_calls = Vec::new();
    match content {
        Value::String(text) if !text.trim().is_empty() => text_parts.push(text.clone()),
        Value::Array(blocks) => {
            for block in blocks {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(t) = block.get("text").and_then(Value::as_str)
                            && !t.trim().is_empty()
                        {
                            text_parts.push(t.to_owned());
                        }
                    }
                    Some("thinking") => {
                        if let Some(t) = block.get("thinking").and_then(Value::as_str)
                            && !t.trim().is_empty()
                        {
                            thinking_parts.push(t.to_owned());
                        }
                    }
                    Some("tool_use") => {
                        let call_id = block
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        let name = block
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("tool")
                            .to_owned();
                        let input = block.get("input").unwrap_or(&Value::Null);
                        let (summary, touched_files) = summarize_tool_args(input);
                        new_calls.push(ToolCallInfo {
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
                    _ => {}
                }
            }
        }
        _ => {}
    }
    (text_parts, thinking_parts, new_calls)
}

fn append_claude_assistant_entry(
    entry: &Value,
    ts: Option<u64>,
    next_id: &mut u64,
    messages: &mut Vec<ChatMessage>,
    call_positions: &mut HashMap<String, (usize, usize)>,
) {
    let Some(content) = entry.get("message").and_then(|m| m.get("content")) else {
        return;
    };
    let (text_parts, thinking_parts, new_calls) = parse_claude_assistant_blocks(content);
    if text_parts.is_empty() && thinking_parts.is_empty() && new_calls.is_empty() {
        return;
    }

    let append_to_existing = messages
        .last()
        .is_some_and(|last| last.role == ChatMessageRole::Assistant);
    if !append_to_existing {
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
            provider: Some(ProviderId::Claude),
            answer_start: None,
        });
        *next_id = next_id.saturating_add(1);
    }

    let msg_idx = messages.len().saturating_sub(1);
    let Some(msg) = messages.get_mut(msg_idx) else {
        return;
    };
    for part in text_parts {
        if !msg.text.is_empty() {
            msg.text.push_str("\n\n");
        }
        msg.text.push_str(&part);
    }
    for thought in thinking_parts {
        if !msg.thinking.is_empty() {
            msg.thinking.push_str("\n\n");
        }
        msg.thinking.push_str(&thought);
    }
    for call in new_calls {
        let call_idx = msg.tool_calls.len();
        if !call.call_id.is_empty() {
            call_positions.insert(call.call_id.clone(), (msg_idx, call_idx));
        }
        msg.tool_calls.push(call);
    }
}
