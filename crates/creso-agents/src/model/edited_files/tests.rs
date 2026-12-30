use super::*;
use crate::ChatMessageRole;
use crate::rewind::{ChangeKind, CodexCheckpoint, FileChange};

fn tool(name: &str, summary: &str, status: ToolCallStatus, files: &[&str]) -> ToolCallInfo {
    ToolCallInfo {
        call_id: String::from("call"),
        name: name.to_owned(),
        summary: summary.to_owned(),
        output: None,
        status,
        touched_files: files.iter().map(PathBuf::from).collect(),
        subagent: None,
        parent_call_id: None,
        mcp: None,
    }
}

fn message(tool_calls: Vec<ToolCallInfo>, checkpoint: Option<CodexCheckpoint>) -> ChatMessage {
    ChatMessage {
        id: 1,
        role: ChatMessageRole::Assistant,
        text: String::new(),
        thinking: String::new(),
        tool_calls,
        context_chips: Vec::new(),
        checkpoint,
        plan: None,
        is_streaming: false,
        created_at_secs: None,
        provider: None,
        answer_start: None,
    }
}

#[test]
fn distinguishes_file_edits_from_read_search_and_shell_tools() {
    assert!(
        tool(
            "Edit",
            "src/lib.rs",
            ToolCallStatus::Completed,
            &["src/lib.rs"]
        )
        .is_file_edit()
    );
    assert!(tool("Delete", "old.rs", ToolCallStatus::Completed, &["old.rs"]).is_file_edit());
    assert!(tool("Move", "a.rs -> b.rs", ToolCallStatus::Completed, &["b.rs"]).is_file_edit());
    assert!(
        tool(
            "fileChange",
            "fileChange",
            ToolCallStatus::Completed,
            &["README.md"]
        )
        .is_file_edit()
    );
    assert!(
        tool(
            "write to file",
            "app.rs",
            ToolCallStatus::Completed,
            &["app.rs"]
        )
        .is_file_edit()
    );
    assert!(
        tool(
            "",
            "Edit src/main.rs",
            ToolCallStatus::Completed,
            &["src/main.rs"]
        )
        .is_file_edit()
    );

    assert!(
        !tool(
            "Read",
            "src/lib.rs",
            ToolCallStatus::Completed,
            &["src/lib.rs"]
        )
        .is_file_edit()
    );
    assert!(!tool("Search", "edit", ToolCallStatus::Completed, &["src/lib.rs"]).is_file_edit());
    assert!(
        !tool(
            "Run",
            "cargo test",
            ToolCallStatus::Completed,
            &["src/lib.rs"]
        )
        .is_file_edit()
    );
    assert!(
        !tool(
            "commandExecution",
            "git diff",
            ToolCallStatus::Completed,
            &["src/lib.rs"]
        )
        .is_file_edit()
    );
    assert!(!tool("Edit", "empty", ToolCallStatus::Completed, &[]).is_file_edit());
}

#[test]
fn collects_deduplicated_workspace_relative_edited_files_in_order() {
    let cwd = Path::new("/Users/dev/project");
    let m1 = message(
        vec![
            tool(
                "Read",
                "README.md",
                ToolCallStatus::Completed,
                &["README.md"],
            ),
            tool(
                "Edit",
                "src/main.rs",
                ToolCallStatus::Completed,
                &["/Users/dev/project/src/main.rs"],
            ),
            tool(
                "Edit",
                "failed.rs",
                ToolCallStatus::Failed,
                &["src/failed.rs"],
            ),
            tool(
                "Edit",
                "pending.rs",
                ToolCallStatus::Pending,
                &["src/pending.rs"],
            ),
            tool(
                "Edit",
                "src/lib.rs",
                ToolCallStatus::Running,
                &["./src/lib.rs"],
            ),
        ],
        None,
    );
    let m2 = message(
        vec![tool(
            "fileChange",
            "fileChange",
            ToolCallStatus::Completed,
            &["src/main.rs", "/Users/dev/project/Cargo.toml"],
        )],
        Some(CodexCheckpoint {
            thread_id: String::from("t1"),
            turn_id: String::from("turn1"),
            changes: vec![
                FileChange {
                    path: PathBuf::from("/Users/dev/project/Cargo.toml"),
                    kind: ChangeKind::Update,
                    diff: String::new(),
                },
                FileChange {
                    path: PathBuf::from("/Users/dev/project/src/new.rs"),
                    kind: ChangeKind::Create,
                    diff: String::new(),
                },
            ],
            untracked_tools: false,
        }),
    );

    let edited = collect_chat_edited_files([&m1, &m2], cwd);
    assert_eq!(
        edited,
        vec![
            PathBuf::from("src/main.rs"),
            PathBuf::from("src/lib.rs"),
            PathBuf::from("Cargo.toml"),
            PathBuf::from("src/new.rs"),
        ]
    );
}

/// Repeated paths are skipped early, but only after a call that really edited them.
#[test]
fn a_file_read_or_failed_first_is_listed_once_edited() {
    let path = &["/repo/src/main.rs"];
    let m = message(
        vec![
            tool("Read", "", ToolCallStatus::Completed, path),
            tool("Edit", "", ToolCallStatus::Failed, path),
            tool("Edit", "", ToolCallStatus::Completed, path),
            tool("Read", "", ToolCallStatus::Completed, path),
            tool(
                "Edit",
                "",
                ToolCallStatus::Completed,
                &["/repo/src/main.rs", "src/main.rs", "/repo/src/lib.rs"],
            ),
        ],
        None,
    );
    assert_eq!(
        collect_chat_edited_files([&m, &m], Path::new("/repo")),
        vec![PathBuf::from("src/main.rs"), PathBuf::from("src/lib.rs")]
    );
}

/// Regression (Windows): the project folder is stored canonical (`\\?\C:\…`) while agents report
/// `C:/…` or `c:\…`, so "files changed" showed absolute paths and missed the Git line counts.
#[cfg(windows)]
#[test]
fn windows_paths_are_relative_to_a_verbatim_project_folder() {
    let m = message(
        vec![tool(
            "Edit",
            "Edit",
            ToolCallStatus::Completed,
            &[
                "C:/Users/dev/project/notes.txt",
                r"c:\Users\dev\project\src\hello.txt",
                r"C:\Users\dev\project\notes.txt",
                r"D:\elsewhere\other.txt",
            ],
        )],
        None,
    );
    let edited = collect_chat_edited_files([&m], Path::new(r"\\?\C:\Users\dev\project"));
    assert_eq!(
        edited,
        vec![
            PathBuf::from("notes.txt"),
            PathBuf::from(r"src\hello.txt"),
            PathBuf::from(r"D:\elsewhere\other.txt"),
        ]
    );
}

#[cfg(windows)]
#[test]
fn windows_network_shares_match_their_verbatim_form() {
    let m = message(
        vec![tool(
            "Edit",
            "Edit",
            ToolCallStatus::Completed,
            &[r"\\server\share\repo\a.txt"],
        )],
        None,
    );
    let edited = collect_chat_edited_files([&m], Path::new(r"\\?\UNC\server\share\repo"));
    assert_eq!(edited, vec![PathBuf::from("a.txt")]);
}
