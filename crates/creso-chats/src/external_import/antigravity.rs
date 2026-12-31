//! Read-only reader for Antigravity app and CLI chats (`~/.gemini/antigravity/` and
//! `~/.gemini/antigravity-cli/`).

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, BufReader};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use creso_agents::{
    ChatMessage, ChatMessageRole, ExternalTool, ProviderId, ToolCallInfo, ToolCallStatus,
};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use tracing::warn;

use super::paths::{
    BoundedLine, file_mtime_secs, normalize_project_path, parse_file_uri, parse_timestamp_secs,
    paths_match, read_bounded_line, summarize_tool_args, title_from_first_message,
    truncate_tool_output,
};
use super::{
    ExternalLocations, ExternalReader, ImportedTranscript, ReaderScan, ScannedChat, SourceLocation,
};

fn user_request(text: &str) -> &str {
    text.trim()
        .strip_prefix("<USER_REQUEST>")
        .and_then(|s| s.split_once("</USER_REQUEST>"))
        .map_or_else(|| text.trim(), |(request, _)| request.trim())
}

pub(super) struct AntigravityReader;

struct SummaryRow {
    conversation_id: String,
    title: String,
    preview: String,
    step_count: i64,
    updated_at_secs: u64,
    workspaces: Vec<PathBuf>,
    transcript_path: PathBuf,
    has_transcript: bool,
}

impl ExternalReader for AntigravityReader {
    fn scan(&self, locations: &ExternalLocations, target_project: Option<&Path>) -> ReaderScan {
        let mut by_id: HashMap<String, SummaryRow> = HashMap::new();
        let mut out = ReaderScan::default();

        for root in &locations.antigravity_dirs {
            let db_path = root.join("conversation_summaries.db");
            if !db_path.is_file() {
                continue;
            }
            match read_summary_rows(root, &db_path) {
                Ok(rows) => {
                    for row in rows {
                        let replace = by_id.get(&row.conversation_id).is_none_or(|existing| {
                            (row.has_transcript && !existing.has_transcript)
                                || (row.has_transcript == existing.has_transcript
                                    && row.updated_at_secs > existing.updated_at_secs)
                        });
                        if replace {
                            by_id.insert(row.conversation_id.clone(), row);
                        }
                    }
                }
                Err(err) => {
                    out.unreadable += 1;
                    warn!(path = %db_path.display(), %err, "Could not read Antigravity summary database");
                }
            }
        }

        for row in by_id.into_values() {
            let matched_workspaces: Vec<PathBuf> = match target_project {
                Some(target) => row
                    .workspaces
                    .iter()
                    .find(|ws| paths_match(ws, target))
                    .cloned()
                    .into_iter()
                    .collect(),
                None => row.workspaces,
            };
            if matched_workspaces.is_empty() {
                continue;
            }

            if !row.has_transcript {
                // Binary-only Antigravity conversation without a readable JSONL transcript.
                if row.step_count > 0
                    || !row.preview.trim().is_empty()
                    || !row.title.trim().is_empty()
                {
                    out.unreadable = out.unreadable.saturating_add(1);
                }
                continue;
            }

            match scan_transcript_first_user(&row.transcript_path) {
                TranscriptScan::HasUser(first_user, last_ts) => {
                    let title = if !row.title.trim().is_empty() {
                        row.title.trim().to_owned()
                    } else if !row.preview.trim().is_empty() {
                        title_from_first_message(user_request(&row.preview))
                    } else {
                        title_from_first_message(&first_user)
                    };
                    let known_ts = row.updated_at_secs.max(last_ts);
                    let updated_at_secs = if known_ts > 0 {
                        known_ts
                    } else {
                        file_mtime_secs(&row.transcript_path)
                    };
                    for project_path in matched_workspaces {
                        out.chats.push(ScannedChat {
                            tool: ExternalTool::Antigravity,
                            external_id: row.conversation_id.clone(),
                            project_path,
                            title: title.clone(),
                            updated_at_secs,
                            source: SourceLocation {
                                path: row.transcript_path.clone(),
                                fallback_title: title.clone(),
                                fallback_time_secs: updated_at_secs,
                            },
                        });
                    }
                }
                TranscriptScan::NoUser => {}
                TranscriptScan::Damaged => {
                    out.unreadable = out.unreadable.saturating_add(1);
                }
            }
        }

        out
    }

    fn read_chat(&self, source: &SourceLocation) -> Result<ImportedTranscript, String> {
        read_antigravity_transcript(source)
    }
}

/// Copies the SQLite database (and its `-wal` file if present) into a private temporary directory
/// via read-only file opens so Antigravity's files are never locked, created, or modified.
/// If the copy or query fails (for example due to a torn WAL page mid-write), falls back to
/// opening the original database with `mode=ro&immutable=1` (zero locks, ignores WAL).
fn read_summary_rows(root: &Path, db_path: &Path) -> Result<Vec<SummaryRow>, String> {
    match read_summary_rows_via_temp_copy(root, db_path) {
        Ok(rows) => return Ok(rows),
        Err(err) => {
            warn!(%err,path=%db_path.display(),"Reading immutable database without WAL after copy failed");
        }
    }
    read_summary_rows_immutable(root, db_path)
}

fn read_summary_rows_via_temp_copy(root: &Path, db_path: &Path) -> Result<Vec<SummaryRow>, String> {
    let temp_dir = tempfile::tempdir().map_err(|err| err.to_string())?;
    let dest_db = temp_dir.path().join("summaries.db");
    copy_readonly(db_path, &dest_db).map_err(|err| err.to_string())?;
    let wal_src = append_suffix(db_path, "-wal");
    if wal_src.is_file()
        && let Err(err) = copy_readonly(&wal_src, &append_suffix(&dest_db, "-wal"))
        && err.kind() != io::ErrorKind::NotFound
    {
        warn!(path = %wal_src.display(), %err, "Could not copy Antigravity WAL file");
    }
    let conn = Connection::open_with_flags(
        &dest_db,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|err| err.to_string())?;
    read_summary_rows_from_conn(root, &conn)
}

fn read_summary_rows_immutable(root: &Path, db_path: &Path) -> Result<Vec<SummaryRow>, String> {
    let uri = sqlite_immutable_uri(db_path);
    let conn = Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|err| err.to_string())?;
    read_summary_rows_from_conn(root, &conn)
}

fn copy_readonly(src: &Path, dst: &Path) -> io::Result<u64> {
    let mut reader = File::open(src)?;
    let mut writer = File::create(dst)?;
    io::copy(&mut reader, &mut writer)
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

pub(super) fn sqlite_immutable_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut encoded = String::with_capacity(raw.len() + 32);
    encoded.push_str("file:");
    if !raw.starts_with('/') {
        encoded.push('/');
    }
    for byte in raw.bytes() {
        match byte {
            b'?' | b'#' | b'%' | b' ' | 0x00..=0x1F | 0x7F..=0xFF => {
                let _ = write!(encoded, "%{byte:02X}");
            }
            _ => encoded.push(char::from(byte)),
        }
    }
    encoded.push_str("?mode=ro&immutable=1");
    encoded
}

fn is_safe_conversation_id(id: &str) -> bool {
    if id.is_empty() || id.contains(['/', '\\', '\0']) {
        return false;
    }
    let mut comps = Path::new(id).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

fn read_summary_rows_from_conn(root: &Path, conn: &Connection) -> Result<Vec<SummaryRow>, String> {
    let cols = table_columns(conn, "conversation_summaries")?;
    if !cols.contains("conversation_id") || !cols.contains("workspace_uris") {
        return Ok(Vec::new());
    }

    let col_or = |name: &str, fallback: &str| {
        if cols.contains(name) {
            name.to_owned()
        } else {
            fallback.to_owned()
        }
    };
    let sql = format!(
        "SELECT conversation_id, {title}, {preview}, {steps}, CAST({mtime} AS TEXT), workspace_uris, {parent}, {spawner}, {non_top} FROM conversation_summaries",
        title = col_or("title", "''"),
        preview = col_or("preview", "''"),
        steps = col_or("step_count", "0"),
        mtime = col_or("last_modified_time", "''"),
        parent = col_or("parent_conversation_id", "''"),
        spawner = col_or("spawner_conversation_id", "''"),
        non_top = col_or("non_top_level", "0"),
    );

    let mut stmt = conn.prepare(&sql).map_err(|err| err.to_string())?;
    let mut rows = stmt.query([]).map_err(|err| err.to_string())?;
    let mut result = Vec::new();

    while let Some(row) = rows.next().map_err(|err| err.to_string())? {
        let conversation_id: String = row.get(0).unwrap_or_default();
        if !is_safe_conversation_id(&conversation_id) {
            continue;
        }
        let parent_id: String = row.get(6).unwrap_or_default();
        let spawner_id: String = row.get(7).unwrap_or_default();
        let non_top: i64 = row.get(8).unwrap_or(0);
        if !parent_id.trim().is_empty() || !spawner_id.trim().is_empty() || non_top != 0 {
            continue;
        }

        let title: String = row.get(1).unwrap_or_default();
        let preview: String = row.get(2).unwrap_or_default();
        let step_count: i64 = row.get(3).unwrap_or(0);
        let raw_mtime: String = row.get(4).unwrap_or_default();
        let raw_uris: String = row.get(5).unwrap_or_default();
        let workspaces = parse_workspace_uris(&raw_uris);
        if workspaces.is_empty() {
            continue;
        }

        let transcript_path = root
            .join("brain")
            .join(&conversation_id)
            .join(".system_generated")
            .join("logs")
            .join("transcript_full.jsonl");
        let has_transcript = transcript_path.is_file();
        let updated_at_secs = parse_timestamp_secs(&raw_mtime).unwrap_or(0);

        result.push(SummaryRow {
            conversation_id,
            title,
            preview,
            step_count,
            updated_at_secs,
            workspaces,
            transcript_path,
            has_transcript,
        });
    }

    Ok(result)
}

fn table_columns(conn: &Connection, table: &str) -> Result<HashSet<String>, String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|err| err.to_string())?;
    let mut rows = stmt.query([]).map_err(|err| err.to_string())?;
    let mut cols = HashSet::new();
    while let Some(row) = rows.next().map_err(|err| err.to_string())? {
        if let Ok(name) = row.get::<_, String>(1) {
            cols.insert(name);
        }
    }
    Ok(cols)
}

fn parse_workspace_uris(raw: &str) -> Vec<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let uris: Vec<String> = match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::Array(items)) => items
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        Ok(Value::String(s)) => vec![s],
        _ => vec![trimmed.to_owned()],
    };
    let mut paths = Vec::new();
    for uri in uris {
        if let Some(path) = parse_file_uri(&uri) {
            let norm = normalize_project_path(&path);
            if !paths.contains(&norm) {
                paths.push(norm);
            }
        }
    }
    paths
}

enum TranscriptScan {
    HasUser(String, u64),
    NoUser,
    Damaged,
}

fn scan_transcript_first_user(path: &Path) -> TranscriptScan {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) => {
            warn!(path = %path.display(), %err, "Could not open Antigravity transcript");
            return TranscriptScan::Damaged;
        }
    };
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    let mut saw_valid_json = false;
    let mut saw_any_line = false;
    let mut first_ts: u64 = 0;

    loop {
        match read_bounded_line(&mut reader, &mut line) {
            Ok(BoundedLine::Eof) => break,
            Ok(BoundedLine::TooLong) => {
                saw_any_line = true;
                continue;
            }
            Ok(BoundedLine::Line) => {}
            Err(err) => {
                warn!(path = %path.display(), %err, "Failed reading Antigravity transcript");
                return TranscriptScan::Damaged;
            }
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        saw_any_line = true;
        let Ok(entry) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        saw_valid_json = true;
        if let Some(ts) = entry
            .get("created_at")
            .and_then(Value::as_str)
            .and_then(parse_timestamp_secs)
        {
            first_ts = first_ts.max(ts);
        }
        if entry.get("type").and_then(Value::as_str) == Some("USER_INPUT")
            && let Some(content) = entry.get("content").and_then(Value::as_str)
            && !content.trim().is_empty()
        {
            return TranscriptScan::HasUser(user_request(content).to_owned(), first_ts);
        }
    }

    if saw_any_line && !saw_valid_json {
        warn!(path = %path.display(), "Skipping damaged Antigravity transcript");
        TranscriptScan::Damaged
    } else {
        TranscriptScan::NoUser
    }
}

#[derive(Default)]
struct AntigravityTranscriptState {
    messages: Vec<ChatMessage>,
    next_id: u64,
    model_id: Option<String>,
    last_ts: u64,
    pending_tool_indices: std::collections::VecDeque<(usize, usize)>,
    tool_seq: u64,
}

impl AntigravityTranscriptState {
    fn new() -> Self {
        Self {
            next_id: 1,
            tool_seq: 1,
            ..Self::default()
        }
    }

    fn apply(&mut self, entry: &Value) {
        let ts = entry
            .get("created_at")
            .and_then(Value::as_str)
            .and_then(parse_timestamp_secs);
        if let Some(secs) = ts {
            self.last_ts = self.last_ts.max(secs);
        }

        match entry.get("type").and_then(Value::as_str) {
            Some("USER_INPUT") => self.apply_user_input(entry, ts),
            Some("PLANNER_RESPONSE") => self.apply_planner_response(entry, ts),
            Some("GENERIC") => self.apply_generic_result(entry),
            _ => {}
        }
    }

    fn apply_user_input(&mut self, entry: &Value, ts: Option<u64>) {
        self.pending_tool_indices.clear();
        if let Some(content) = entry
            .get("content")
            .and_then(Value::as_str)
            .map(user_request)
            && !content.is_empty()
        {
            self.messages.push(ChatMessage {
                id: self.next_id,
                role: ChatMessageRole::User,
                text: content.trim().to_owned(),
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

    fn apply_planner_response(&mut self, entry: &Value, ts: Option<u64>) {
        if let Some(model) = entry
            .get("model")
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty())
        {
            self.model_id = Some(model.to_owned());
        }
        let content = entry
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let thinking = entry
            .get("thinking")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        let calls = entry
            .get("tool_calls")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        if content.is_empty() && thinking.is_empty() && calls.is_empty() {
            return;
        }

        if let Some(msg) = ensure_ag_assistant_message(&mut self.messages, &mut self.next_id, ts) {
            if !content.is_empty() {
                if !msg.text.is_empty() {
                    msg.text.push_str("\n\n");
                }
                msg.text.push_str(content);
            }
            if !thinking.is_empty() {
                if !msg.thinking.is_empty() {
                    msg.thinking.push_str("\n\n");
                }
                msg.thinking.push_str(thinking);
            }
        }
        let msg_idx = self.messages.len().saturating_sub(1);
        if let Some(msg) = self.messages.get_mut(msg_idx) {
            for tc in calls {
                let name = tc
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_owned();
                let args = tc.get("args").unwrap_or(&Value::Null);
                let (summary, touched_files) = summarize_tool_args(args);
                let call_idx = msg.tool_calls.len();
                msg.tool_calls.push(ToolCallInfo {
                    call_id: format!("ag-call-{}", self.tool_seq),
                    name,
                    summary,
                    output: None,
                    status: ToolCallStatus::Completed,
                    touched_files,
                    subagent: None,
                    parent_call_id: None,
                    mcp: None,
                });
                self.tool_seq = self.tool_seq.saturating_add(1);
                self.pending_tool_indices.push_back((msg_idx, call_idx));
            }
        }
    }

    fn apply_generic_result(&mut self, entry: &Value) {
        if let Some((msg_idx, call_idx)) = self.pending_tool_indices.pop_front()
            && let Some(call) = self
                .messages
                .get_mut(msg_idx)
                .and_then(|m| m.tool_calls.get_mut(call_idx))
        {
            let status = entry.get("status").and_then(Value::as_str);
            let error = entry.get("error").and_then(Value::as_str);
            let exit_code = entry.get("exit_code").and_then(Value::as_i64);
            let failed = status == Some("ERROR")
                || error.is_some_and(|e| !e.is_empty())
                || exit_code.is_some_and(|code| code != 0);
            call.status = if failed {
                ToolCallStatus::Failed
            } else {
                ToolCallStatus::Completed
            };
            let output = entry
                .get("content")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| error.filter(|s| !s.is_empty()));
            if let Some(text) = output {
                call.output = Some(truncate_tool_output(text));
            }
        }
    }
}

fn read_antigravity_transcript(source: &SourceLocation) -> Result<ImportedTranscript, String> {
    let file = File::open(&source.path).map_err(|err| err.to_string())?;
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    let mut state = AntigravityTranscriptState::new();
    let mut saw_valid_json = false;
    let mut saw_any_line = false;

    loop {
        match read_bounded_line(&mut reader, &mut line).map_err(|err| err.to_string())? {
            BoundedLine::Eof => break,
            BoundedLine::TooLong => {
                saw_any_line = true;
                warn!(path = %source.path.display(), "Skipping oversized JSON line in Antigravity transcript");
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
            warn!(path = %source.path.display(), "Skipping damaged JSON line in Antigravity transcript");
            continue;
        };
        saw_valid_json = true;
        state.apply(&entry);
    }

    if saw_any_line && !saw_valid_json {
        return Err(String::from(
            "no valid JSON lines in Antigravity transcript",
        ));
    }

    let first_user = state
        .messages
        .iter()
        .find(|m| m.role == ChatMessageRole::User && !m.text.trim().is_empty())
        .map(|m| m.text.as_str())
        .ok_or_else(|| String::from("chat has no user messages"))?;

    let title = if source.fallback_title.trim().is_empty() {
        title_from_first_message(first_user)
    } else {
        source.fallback_title.clone()
    };

    let known_ts = state.last_ts.max(source.fallback_time_secs);
    let updated_at_secs = if known_ts > 0 {
        known_ts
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

fn ensure_ag_assistant_message<'a>(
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
            provider: Some(ProviderId::Antigravity),
            answer_start: None,
        });
        *next_id = next_id.saturating_add(1);
    }
    messages.last_mut()
}
