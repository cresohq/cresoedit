use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use creso_agents::chat_files::{ChatFiles, KnownImportIds, UndoImportOutcome};
use creso_agents::{ChatMessageRole, ExternalTool, ToolCallStatus};

use rusqlite::Connection;

use super::paths::{is_eligible_project_dir, parse_file_uri, parse_timestamp_secs};
use super::{
    ExternalLocations, discover_projects, read_scanned_chat, scan_project_chats, scan_project_raw,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn make_locations(root: &Path) -> ExternalLocations {
    let home = root.join("home");
    let temp = root.join("tmp");
    let _ = fs::create_dir_all(&home);
    let _ = fs::create_dir_all(&temp);
    ExternalLocations {
        claude_dir: root.join("claude"),
        codex_dir: root.join("codex"),
        antigravity_dirs: vec![root.join("ag-app"), root.join("ag-cli")],
        home_dir: Some(home),
        temp_dirs: vec![temp],
    }
}

fn write_file(path: &Path, content: &str) -> TestResult {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)?;
    Ok(())
}

fn file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    if raw.starts_with('/') {
        format!("file://{raw}")
    } else {
        format!("file:///{raw}")
    }
}

fn create_antigravity_db(
    dir: &Path,
    rows: &[(&str, &str, &str, &str, &str, &str, i64)],
) -> TestResult {
    fs::create_dir_all(dir)?;
    let db_path = dir.join("conversation_summaries.db");
    let conn = Connection::open(&db_path)?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE conversation_summaries (
             conversation_id TEXT PRIMARY KEY,
             title TEXT NOT NULL DEFAULT '',
             preview TEXT NOT NULL DEFAULT '',
             step_count INTEGER NOT NULL DEFAULT 0,
             last_modified_time TEXT NOT NULL,
             workspace_uris TEXT NOT NULL,
             parent_conversation_id TEXT NOT NULL DEFAULT '',
             non_top_level INTEGER NOT NULL DEFAULT 0
         );",
    )?;
    for (id, title, preview, mtime, uris, parent, steps) in rows {
        conn.execute(
            "INSERT INTO conversation_summaries
             (conversation_id, title, preview, step_count, last_modified_time, workspace_uris, parent_conversation_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![id, title, preview, steps, mtime, uris, parent],
        )?;
    }
    Ok(())
}

fn write_claude_fixtures(locations: &ExternalLocations, project: &Path) -> TestResult {
    let cwd = project.to_string_lossy();
    let chat1 = format!(
        concat!(
            "{{\"type\":\"unknown-future-event\",\"foo\":1}}\n",
            "not valid json at all\n",
            "{{\"type\":\"user\",\"isMeta\":true,\"cwd\":{cwd:?},\"sessionId\":\"cc-1\",\"timestamp\":\"2026-12-20T10:00:00Z\",\"message\":{{\"content\":\"meta wrapper\"}}}}\n",
            "{{\"type\":\"user\",\"cwd\":{cwd:?},\"sessionId\":\"cc-1\",\"timestamp\":\"2026-12-20T10:00:01Z\",\"message\":{{\"content\":\"Fix the parser bug\"}}}}\n",
            "{{\"type\":\"assistant\",\"cwd\":{cwd:?},\"sessionId\":\"cc-1\",\"timestamp\":\"2026-12-20T10:00:05Z\",\"message\":{{\"model\":\"claude-sonnet\",\"content\":[{{\"type\":\"thinking\",\"thinking\":\"Check main.rs\"}},{{\"type\":\"tool_use\",\"id\":\"tu-1\",\"name\":\"Read\",\"input\":{{\"file_path\":\"src/main.rs\"}}}}]}}}}\n",
            "{{\"type\":\"user\",\"cwd\":{cwd:?},\"sessionId\":\"cc-1\",\"timestamp\":\"2026-12-20T10:00:06Z\",\"message\":{{\"content\":[{{\"type\":\"tool_result\",\"tool_use_id\":\"tu-1\",\"content\":\"fn main() {{}}\"}}]}}}}\n",
            "{{\"type\":\"assistant\",\"cwd\":{cwd:?},\"sessionId\":\"cc-1\",\"timestamp\":\"2026-12-20T10:00:10Z\",\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":\"Fixed the parser.\"}}]}}}}\n",
            "{{\"type\":\"ai-title\",\"sessionId\":\"cc-1\",\"aiTitle\":\"Fix parser bug\"}}\n"
        ),
        cwd = cwd.as_ref()
    );
    write_file(
        &locations.claude_dir.join("projects/encoded-a/cc-1.jsonl"),
        &chat1,
    )?;

    let chat2 = format!(
        "{{\"type\":\"user\",\"cwd\":{cwd:?},\"sessionId\":\"cc-2\",\"timestamp\":\"2026-12-19T08:00:00Z\",\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":\"Add dark mode toggle\"}}]}}}}\n",
        cwd = cwd.as_ref()
    );
    write_file(
        &locations.claude_dir.join("projects/encoded-a/cc-2.jsonl"),
        &chat2,
    )?;
    // Sidechain, nested subagent, no-user, and no-cwd files must all be skipped.
    write_file(
        &locations.claude_dir.join("projects/encoded-a/cc-sub.jsonl"),
        &format!(
            "{{\"type\":\"user\",\"isSidechain\":true,\"cwd\":{cwd:?},\"sessionId\":\"cc-sub\",\"timestamp\":\"2026-12-20T11:00:00Z\",\"message\":{{\"content\":\"subagent\"}}}}\n",
            cwd = cwd.as_ref()
        ),
    )?;
    write_file(
        &locations
            .claude_dir
            .join("projects/encoded-a/cc-1/subagents/agent-1.jsonl"),
        &chat2,
    )?;
    write_file(
        &locations
            .claude_dir
            .join("projects/encoded-a/cc-empty.jsonl"),
        &format!(
            "{{\"type\":\"assistant\",\"cwd\":{cwd:?},\"sessionId\":\"cc-empty\",\"message\":{{\"content\":\"only assistant\"}}}}\n",
            cwd = cwd.as_ref()
        ),
    )?;
    write_file(
        &locations.claude_dir.join("projects/encoded-a/no-cwd.jsonl"),
        "{\"type\":\"user\",\"sessionId\":\"cc-nocwd\",\"message\":{\"content\":\"hi\"}}\n",
    )?;
    Ok(())
}

#[test]
fn claude_reader_parses_titles_tools_damaged_lines_and_skips_subagents() -> TestResult {
    let root = tempfile::tempdir()?;
    let locations = make_locations(root.path());
    let project = root.path().join("proj-a");
    fs::create_dir_all(&project)?;
    write_claude_fixtures(&locations, &project)?;

    let scan = scan_project_chats(
        super::candidates(&locations, Some(&project)),
        &KnownImportIds::default(),
    );
    let scanned: Vec<(&str, &str)> = scan
        .chats
        .iter()
        .map(|c| (c.external_id.as_str(), c.title.as_str()))
        .collect();
    assert_eq!(
        scanned,
        vec![("cc-1", "Fix parser bug"), ("cc-2", "Add dark mode toggle")]
    );

    let (items, unreadable) = scan_project_raw(
        super::candidates(&locations, Some(&project)),
        &KnownImportIds::default(),
    );
    assert_eq!(unreadable, scan.unreadable);
    let stored = items
        .into_iter()
        .map(|item| read_scanned_chat(&project, item))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(stored.len(), 2);
    assert_eq!(unreadable, 0);

    let first = stored
        .iter()
        .find(|c| c.title == "Fix parser bug")
        .ok_or("missing cc-1")?;
    assert!(first.archived && first.needs_history_handoff && first.remote_session_id.is_none());
    let user_msg = first.messages.first().ok_or("missing user msg")?;
    let asst_msg = first.messages.get(1).ok_or("missing assistant msg")?;
    let tool = asst_msg.tool_calls.first().ok_or("missing tool call")?;
    assert_eq!(
        (user_msg.role, user_msg.text.as_str()),
        (ChatMessageRole::User, "Fix the parser bug")
    );
    assert_eq!(
        (
            asst_msg.role,
            asst_msg.text.as_str(),
            asst_msg.thinking.as_str()
        ),
        (
            ChatMessageRole::Assistant,
            "Fixed the parser.",
            "Check main.rs"
        )
    );
    assert_eq!(
        (
            tool.name.as_str(),
            tool.summary.as_str(),
            tool.output.as_deref(),
            tool.status
        ),
        (
            "Read",
            "src/main.rs",
            Some("fn main() {}"),
            ToolCallStatus::Completed
        )
    );
    Ok(())
}

#[test]
fn codex_reader_parses_index_tools_strips_injected_context_and_skips_subagents() -> TestResult {
    let root = tempfile::tempdir()?;
    let locations = make_locations(root.path());
    let project = root.path().join("proj-codex");
    fs::create_dir_all(&project)?;
    let cwd = project.to_string_lossy();

    write_file(
        &locations.codex_dir.join("session_index.jsonl"),
        "{\"id\":\"cx-1\",\"thread_name\":\"Refactor router\",\"updated_at\":\"2026-12-21T12:00:00Z\"}\n",
    )?;

    let session1 = format!(
        concat!(
            "{{\"type\":\"session_meta\",\"timestamp\":\"2026-12-21T11:00:00Z\",\"payload\":{{\"id\":\"cx-1\",\"cwd\":{cwd:?},\"source\":\"cli\"}}}}\n",
            "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"parent\",\"cwd\":\"/parent\"}}}}\n",
            "corrupt line\n",
            "{{\"type\":\"unknown_type\",\"payload\":{{}}}}\n",
            "{{\"type\":\"response_item\",\"timestamp\":\"2026-12-21T11:00:01Z\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"# AGENTS.md instructions for repo\"}},{{\"type\":\"input_text\",\"text\":\"<environment_context>ctx</environment_context>\"}}]}}}}\n",
            "{{\"type\":\"response_item\",\"timestamp\":\"2026-12-21T11:00:02Z\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"Split the HTTP router\"}}]}}}}\n",
            "{{\"type\":\"response_item\",\"timestamp\":\"2026-12-21T11:00:03Z\",\"payload\":{{\"type\":\"function_call\",\"call_id\":\"fc-1\",\"name\":\"shell\",\"arguments\":\"{{\\\"command\\\":\\\"cargo test\\\"}}\"}}}}\n",
            "{{\"type\":\"response_item\",\"timestamp\":\"2026-12-21T11:00:04Z\",\"payload\":{{\"type\":\"function_call_output\",\"call_id\":\"fc-1\",\"output\":\"Exit code: 1\"}}}}\n",
            "{{\"type\":\"response_item\",\"timestamp\":\"2026-12-21T13:00:05Z\",\"payload\":{{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{{\"type\":\"output_text\",\"text\":\"Done splitting.\"}}]}}}}\n"
        ),
        cwd = cwd.as_ref()
    );
    write_file(
        &locations
            .codex_dir
            .join("sessions/2026/12/21/rollout-cx-1.jsonl"),
        &session1,
    )?;

    let subagent = format!(
        concat!(
            "{{\"type\":\"session_meta\",\"timestamp\":\"2026-12-21T11:05:00Z\",\"payload\":{{\"id\":\"cx-sub\",\"cwd\":{cwd:?},\"source\":{{\"subagent\":{{\"thread_spawn\":{{}}}}}}}}}}\n",
            "{{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"subtask\"}}]}}}}\n"
        ),
        cwd = cwd.as_ref()
    );
    write_file(
        &locations
            .codex_dir
            .join("sessions/2026/12/21/rollout-cx-sub.jsonl"),
        &subagent,
    )?;

    let scan = scan_project_chats(
        super::candidates(&locations, Some(&project)),
        &KnownImportIds::default(),
    );
    assert_eq!(scan.chats.len(), 1);
    assert_eq!(
        scan.chats.first().map(|c| c.title.as_str()),
        Some("Refactor router")
    );

    let (items, unreadable) = scan_project_raw(
        super::candidates(&locations, Some(&project)),
        &KnownImportIds::default(),
    );
    assert_eq!(unreadable, scan.unreadable);
    let stored = items
        .into_iter()
        .map(|item| read_scanned_chat(&project, item))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(stored.len(), 1);
    let item = scan.chats.first().ok_or("missing fork")?;
    assert_eq!(item.external_id, "cx-1");
    assert_eq!(
        Some(item.updated_at_secs),
        parse_timestamp_secs("2026-12-21T13:00:05Z")
    );
    let chat = stored.first().ok_or("missing codex chat")?;
    let user_msg = chat.messages.first().ok_or("missing user")?;
    let asst_msg = chat.messages.get(1).ok_or("missing assistant")?;
    let tool = asst_msg.tool_calls.first().ok_or("missing tool")?;
    assert_eq!(user_msg.text, "Split the HTTP router");
    assert_eq!(asst_msg.text, "Done splitting.");
    assert_eq!(tool.summary, "cargo test");
    assert_eq!(tool.output.as_deref(), Some("Exit code: 1"));
    assert_eq!(tool.status, ToolCallStatus::Failed);
    Ok(())
}

#[test]
fn antigravity_reader_deduplicates_counts_unreadable_and_parses_transcript() -> TestResult {
    let root = tempfile::tempdir()?;
    let locations = make_locations(root.path());
    let project = root.path().join("proj-ag");
    fs::create_dir_all(&project)?;
    let uris = serde_json::to_string(&vec![file_uri(&project)])?;

    let ag_app = locations.antigravity_dirs.first().ok_or("ag_app")?;
    let ag_cli = locations.antigravity_dirs.get(1).ok_or("ag_cli")?;

    create_antigravity_db(
        ag_app,
        &[
            (
                "ag-1",
                "",
                "Build search index",
                "2026-12-22 14:30:00+00:00",
                &uris,
                "",
                4,
            ),
            (
                "ag-binary",
                "Old binary chat",
                "Preview text",
                "2026-12-20 09:00:00+00:00",
                &uris,
                "",
                5,
            ),
            (
                "ag-sub",
                "Subagent",
                "Sub",
                "2026-12-22 14:31:00+00:00",
                &uris,
                "ag-1",
                2,
            ),
        ],
    )?;
    create_antigravity_db(
        ag_cli,
        &[(
            "ag-1",
            "Build search index title",
            "Build search index",
            "2026-12-22 14:35:00+00:00",
            &uris,
            "",
            4,
        )],
    )?;

    let transcript = concat!(
        "{\"source\":\"SYSTEM\",\"type\":\"SYSTEM_MESSAGE\",\"status\":\"DONE\",\"content\":\"sys\",\"created_at\":\"2026-12-22T14:30:00Z\"}\n",
        "{\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"status\":\"DONE\",\"content\":\"<USER_REQUEST>Build a fast search index</USER_REQUEST>\",\"created_at\":\"2026-12-22T14:30:01Z\"}\n",
        "{broken json}\n",
        "{\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"content\":\"\",\"thinking\":\"Inspect files\",\"tool_calls\":[{\"name\":\"read_file\",\"args\":{\"Path\":\"src/lib.rs\"}}],\"created_at\":\"2026-12-22T14:30:02Z\"}\n",
        "{\"source\":\"MODEL\",\"type\":\"GENERIC\",\"status\":\"ERROR\",\"content\":\"\",\"error\":\"permission denied\",\"created_at\":\"2026-12-22T14:30:03Z\"}\n",
        "{\"source\":\"MODEL\",\"type\":\"PLANNER_RESPONSE\",\"status\":\"DONE\",\"content\":\"All set!\",\"created_at\":\"2026-12-22T14:30:05Z\"}\n"
    );
    write_file(
        &ag_cli.join("brain/ag-1/.system_generated/logs/transcript_full.jsonl"),
        transcript,
    )?;

    let scan = scan_project_chats(
        super::candidates(&locations, Some(&project)),
        &KnownImportIds::default(),
    );
    assert_eq!(scan.chats.len(), 1);
    assert_eq!(scan.unreadable, 1);
    let cand = scan.chats.first().ok_or("missing ag candidate")?;
    assert_eq!(
        (cand.external_id.as_str(), cand.title.as_str()),
        ("ag-1", "Build search index title")
    );

    let (items, unreadable) = scan_project_raw(
        super::candidates(&locations, Some(&project)),
        &KnownImportIds::default(),
    );
    assert_eq!(unreadable, scan.unreadable);
    let stored = items
        .into_iter()
        .map(|item| read_scanned_chat(&project, item))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(stored.len(), 1);
    assert_eq!(unreadable, 1);
    let chat = stored.first().ok_or("missing ag chat")?;
    let user_msg = chat.messages.first().ok_or("missing user")?;
    let asst_msg = chat.messages.get(1).ok_or("missing assistant")?;
    let tool = asst_msg.tool_calls.first().ok_or("missing tool")?;
    assert_eq!(user_msg.text, "Build a fast search index");
    assert_eq!(
        (asst_msg.text.as_str(), asst_msg.thinking.as_str()),
        ("All set!", "Inspect files")
    );
    assert_eq!(tool.status, ToolCallStatus::Failed);
    assert_eq!(tool.output.as_deref(), Some("permission denied"));
    Ok(())
}

#[test]
fn discovery_filters_missing_home_temp_and_git_worktrees_and_sorts_by_recency() -> TestResult {
    let root = tempfile::tempdir()?;
    let locations = make_locations(root.path());

    let older_proj = root.path().join("alpha");
    let newer_proj = root.path().join("beta");
    let missing_proj = root.path().join("gone");
    let home_proj = locations.home_dir.clone().ok_or("home")?;
    let temp_root = locations.temp_dirs.first().ok_or("temp")?;
    let temp_proj = temp_root.join("scratch");
    let main_repo = root.path().join("main-repo");
    let linked_wt = root.path().join("linked-wt");

    fs::create_dir_all(&older_proj)?;
    fs::create_dir_all(&newer_proj)?;
    fs::create_dir_all(&temp_proj)?;
    fs::create_dir_all(main_repo.join(".git/worktrees/wt1"))?;
    fs::write(main_repo.join(".git/worktrees/wt1/commondir"), "../..\n")?;
    fs::create_dir_all(&linked_wt)?;
    fs::write(
        linked_wt.join(".git"),
        format!(
            "gitdir: {}\n",
            main_repo.join(".git/worktrees/wt1").display()
        ),
    )?;

    assert!(is_eligible_project_dir(
        &main_repo,
        locations.home_dir.as_deref(),
        &locations.temp_dirs
    ));
    assert!(!is_eligible_project_dir(
        &linked_wt,
        locations.home_dir.as_deref(),
        &locations.temp_dirs
    ));

    for (idx, (dir, ts)) in [
        (&older_proj, "2026-12-10T10:00:00Z"),
        (&newer_proj, "2026-12-25T10:00:00Z"),
        (&missing_proj, "2026-12-29T10:00:00Z"),
        (&home_proj, "2026-12-29T10:00:00Z"),
        (&temp_proj, "2026-12-29T10:00:00Z"),
        (&linked_wt, "2026-12-29T10:00:00Z"),
    ]
    .into_iter()
    .enumerate()
    {
        let cwd = dir.to_string_lossy();
        let line = format!(
            "{{\"type\":\"user\",\"cwd\":{cwd:?},\"sessionId\":\"s-{idx}\",\"timestamp\":{ts:?},\"message\":{{\"content\":\"hello\"}}}}\n",
            cwd = cwd.as_ref()
        );
        write_file(
            &locations
                .claude_dir
                .join(format!("projects/p-{idx}/s-{idx}.jsonl")),
            &line,
        )?;
    }

    let discovered = discover_projects(
        &locations,
        super::candidates(&locations, None),
        &HashSet::new(),
    );
    let names: Vec<&str> = discovered.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["beta", "alpha"]);
    let top = discovered.first().ok_or("missing top project")?;
    assert_eq!(top.tools, vec![ExternalTool::ClaudeCode]);
    assert_eq!(top.chat_count, 1);
    Ok(())
}

#[test]
fn duplicate_detection_creso_exclusion_selection_and_undo_work_with_chat_files() -> TestResult {
    let root = tempfile::tempdir()?;
    let locations = make_locations(root.path());
    let project = root.path().join("proj-dup");
    fs::create_dir_all(&project)?;
    let cwd = project.to_string_lossy();

    for (id, title) in [
        ("cc-keep", "Keep me"),
        ("cc-own", "Started in CresoEdit"),
        ("cc-del", "Delete me"),
    ] {
        let body = format!(
            concat!(
                "{{\"type\":\"user\",\"cwd\":{cwd:?},\"sessionId\":{id:?},\"timestamp\":\"2026-12-20T10:00:00Z\",\"message\":{{\"content\":\"Prompt\"}}}}\n",
                "{{\"type\":\"ai-title\",\"sessionId\":{id:?},\"aiTitle\":{title:?}}}\n"
            ),
            cwd = cwd.as_ref(),
            id = id,
            title = title
        );
        write_file(
            &locations
                .claude_dir
                .join(format!("projects/dup/{id}.jsonl")),
            &body,
        )?;
    }

    let store_dir = root.path().join("chats");
    let mut files = ChatFiles::open(&store_dir)?;

    let mut known = files.known_import_ids(&project)?;
    known.creso_session_ids.insert(String::from("cc-own"));

    let scan = scan_project_chats(super::candidates(&locations, Some(&project)), &known);
    let ids: Vec<&str> = scan.chats.iter().map(|c| c.external_id.as_str()).collect();
    assert_eq!(ids.len(), 2);
    assert!(!ids.contains(&"cc-own"));

    let (items, _) = scan_project_raw(super::candidates(&locations, Some(&project)), &known);
    let mut continued = read_scanned_chat(
        &project,
        items
            .into_iter()
            .find(|c| c.external_id == "cc-keep")
            .ok_or("missing selected")?,
    )?;
    files.save(&project, &continued)?;
    let mut known2 = files.known_import_ids(&project)?;
    known2.creso_session_ids.insert(String::from("cc-own"));
    let scan2 = scan_project_chats(super::candidates(&locations, Some(&project)), &known2);
    assert_eq!(
        scan2.chats.first().map(|c| c.external_id.as_str()),
        Some("cc-del")
    );

    let (items, _) = scan_project_raw(super::candidates(&locations, Some(&project)), &known2);
    let other = read_scanned_chat(&project, items.into_iter().next().ok_or("missing second")?)?;
    files.save(&project, &other)?;
    // Even if a continued chat is archived again before Undo, Undo must keep it.
    continued.archived = true;
    continued.needs_history_handoff = false;
    files.save(&project, &continued)?;

    assert_eq!(
        files.delete_imported_if_uncontinued(&project, &continued.id, continued.messages.len())?,
        UndoImportOutcome::KeptContinued
    );
    assert_eq!(
        files.delete_imported_if_uncontinued(&project, &other.id, other.messages.len())?,
        UndoImportOutcome::Deleted
    );
    assert_eq!(files.list(&project)?.chats.len(), 1);
    continued.remote_session_id = Some("own-id".into());
    files.save(&project, &continued)?;
    files.delete(&project, &continued.id)?;
    drop(files);
    let mut files = ChatFiles::open(&store_dir)?;
    assert!(
        files
            .import_exclusions(&root.path().join("old"))?
            .contains("own-id")
    );
    Ok(())
}

#[test]
fn parses_unix_and_windows_file_uris_and_timestamps() {
    assert_eq!(
        parse_file_uri("file:///home/user/my%20project"),
        Some(PathBuf::from("/home/user/my project"))
    );
    assert_eq!(
        parse_file_uri("file:///C:/Users/dev/app"),
        Some(PathBuf::from("C:/Users/dev/app"))
    );
    assert_eq!(
        parse_file_uri("file:///c%3A/Users/dev/my%20app"),
        Some(PathBuf::from("c:/Users/dev/my app"))
    );
    assert_eq!(parse_file_uri("file://otherhost/share/app"), None);
    assert!(parse_timestamp_secs("2026-12-11 10:06:04.641672394+00:00").is_some());
    assert!(parse_timestamp_secs("2026-12-27T16:19:14.207Z").is_some());
    assert_eq!(parse_timestamp_secs("0001-01-01 00:00:00+00:00"), None);

    let uri = super::antigravity::sqlite_immutable_uri(Path::new("/home/müller/café/db.sqlite"));
    assert!(uri.starts_with("file:/home/m%C3%BCller/caf%C3%A9/db.sqlite?mode=ro&immutable=1"));

    assert_eq!(
        super::paths::extract_json_timestamp_secs(
            r#"{"type":"assistant","timestamp":"2026-12-27T16:19:14.207Z"}"#
        ),
        parse_timestamp_secs("2026-12-27T16:19:14.207Z")
    );
}

#[test]
fn slash_commands_and_damaged_sources() -> TestResult {
    let root = tempfile::tempdir()?;
    let locations = make_locations(root.path());
    let project = root.path();
    for name in ["work-issue", "clear"] {
        let line = serde_json::json!({"type":"user","cwd":project,"sessionId":name,"message":{"content":format!("<command-name>/{name}</command-name><command-args>12</command-args>")}});
        write_file(
            &locations
                .claude_dir
                .join(format!("projects/unknown/{name}.jsonl")),
            &line.to_string(),
        )?;
    }
    write_file(&locations.codex_dir.join("sessions/bad.jsonl"), "broken")?;
    write_file(
        &locations.claude_dir.join("projects/-other/unrelated.jsonl"),
        "broken",
    )?;
    write_file(
        &locations.claude_dir.join("projects/unknown/bad.jsonl"),
        "broken",
    )?;
    write_file(
        &root.path().join("ag-app/conversation_summaries.db"),
        "broken",
    )?;
    let scan = scan_project_chats(
        super::candidates(&locations, Some(project)),
        &KnownImportIds::default(),
    );
    assert_eq!(scan.unreadable, 3);
    assert_eq!(scan.chats.len(), 1);
    assert_eq!(
        scan.chats.first().map(|c| c.title.as_str()),
        Some("/work-issue 12")
    );
    Ok(())
}
