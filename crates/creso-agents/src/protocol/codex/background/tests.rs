use std::error::Error;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::*;

type TestResult = Result<(), Box<dyn Error>>;

const NO_TASKS: [BackgroundTask; 0] = [];

/// A fresh output folder per test; [`BackgroundTerminals`] removes it on drop.
fn temp_output_dir() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    std::env::temp_dir().join(format!(
        "creso-codex-bg-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

fn started(id: &str, command: &str, process_id: Option<&str>) -> Value {
    json!({ "item": { "type": "commandExecution", "id": id, "status": "inProgress",
        "command": format!("/bin/zsh -lc '{command}'"), "processId": process_id,
        "commandActions": [{ "type": "unknown", "command": command }] } })
}

fn completed(id: &str, status: &str) -> Value {
    json!({ "item": { "type": "commandExecution", "id": id, "status": status } })
}

fn delta(id: &str, text: &str) -> Value {
    json!({ "itemId": id, "delta": text })
}

/// Codex CLI 0.174.0: `sleep 20; echo bg-done` outlives the turn, `echo fg-done` does not. The
/// list call after `turn/completed` names the background one; its output and end come later.
#[test]
fn recorded_background_terminal_runs_until_its_item_completes() -> TestResult {
    let frames: Vec<Value> = serde_json::from_str(include_str!(
        "../../fixtures/codex/background-terminal.json"
    ))?;
    let listed = frames
        .iter()
        .find(|frame| frame.get("response").is_some())
        .and_then(|frame| frame.get("result"))
        .ok_or("fixture has no list response")?;
    let dir = temp_output_dir();
    let mut terminals = BackgroundTerminals::new(dir.clone());
    let mut events = Vec::new();
    for frame in &frames {
        let Some(method) = frame.get("method").and_then(Value::as_str) else {
            continue;
        };
        let params = frame.get("params").ok_or("frame without params")?;
        if method == "turn/completed" {
            assert!(terminals.has_open_commands());
            events.extend(terminals.turn_ended(Some(listed)));
        } else {
            events.extend(terminals.observe(method, params));
        }
    }

    let [running, ended] = events.as_slice() else {
        return Err(format!("expected a start and an end: {events:?}").into());
    };
    assert_eq!(running.id, "exec-706ee2f8-a49f-4ba2-b6ab-f5053f207444");
    assert_eq!(running.name, "sleep 20; echo bg-done");
    assert_eq!(running.kind, BackgroundTask::SHELL_KIND);
    assert_eq!(running.state, BackgroundTaskState::Running);
    assert!(running.can_stop);
    assert_eq!(ended.id, running.id);
    assert_eq!(ended.state, BackgroundTaskState::Completed);

    let file = running.output_file.as_ref().ok_or("no output file")?;
    assert!(file.starts_with(&dir));
    assert_eq!(fs::read_to_string(file)?, "bg-done\n");
    drop(terminals);
    assert!(!dir.exists());
    Ok(())
}

#[test]
fn foreground_output_is_kept_for_the_file_and_later_output_appended() -> TestResult {
    let mut terminals = BackgroundTerminals::new(temp_output_dir());
    terminals.observe("item/started", &started("a", "npm run dev", Some("7")));
    terminals.observe(
        "item/commandExecution/outputDelta",
        &delta("a", "listening on :3000\n"),
    );
    let listed = json!({ "data": [{ "itemId": "a", "processId": "7" }] });
    let tasks = terminals.turn_ended(Some(&listed));
    let [task] = tasks.as_slice() else {
        return Err(format!("expected one task: {tasks:?}").into());
    };
    assert!(task.can_stop);
    assert_eq!(task.name, "npm run dev");
    terminals.observe(
        "item/commandExecution/outputDelta",
        &delta("a", "GET / 200\n"),
    );
    let file = task.output_file.clone().ok_or("no output file")?;
    assert_eq!(
        fs::read_to_string(&file)?,
        "listening on :3000\nGET / 200\n"
    );
    let ended = terminals.observe("item/completed", &completed("a", "failed"));
    assert_eq!(
        ended.map(|task| task.state),
        Some(BackgroundTaskState::Failed)
    );
    Ok(())
}

#[test]
fn commands_the_list_does_not_name_are_dropped() {
    let mut terminals = BackgroundTerminals::new(temp_output_dir());
    terminals.observe("item/started", &started("gone", "sleep 1", Some("1")));
    let listed = json!({ "data": [] });
    assert_eq!(terminals.turn_ended(Some(&listed)), NO_TASKS);
    assert!(!terminals.has_open_commands());
    // Its late completion ends nothing.
    assert_eq!(
        terminals.observe("item/completed", &completed("gone", "completed")),
        None
    );
}

#[test]
fn without_a_list_nothing_is_shown() {
    let mut terminals = BackgroundTerminals::new(temp_output_dir());
    terminals.observe("item/started", &started("srv", "npm start", Some("9")));
    assert_eq!(terminals.turn_ended(None), NO_TASKS);
    assert!(!terminals.has_open_commands());
}

#[test]
fn completed_commands_never_become_tasks() {
    let mut terminals = BackgroundTerminals::new(temp_output_dir());
    terminals.observe("item/started", &started("fg", "echo hi", Some("2")));
    terminals.observe("item/completed", &completed("fg", "completed"));
    assert!(!terminals.has_open_commands());
    let listed = json!({ "data": [] });
    assert_eq!(terminals.turn_ended(Some(&listed)), NO_TASKS);
}

#[test]
fn stop_uses_the_process_id_and_ends_the_task() {
    let mut terminals = BackgroundTerminals::new(temp_output_dir());
    terminals.observe("item/started", &started("srv", "npm start", Some("41")));
    let listed =
        json!({ "data": [{ "itemId": "srv", "processId": "41", "command": "npm start" }] });
    let started = terminals.turn_ended(Some(&listed));
    assert_eq!(started.len(), 1);
    assert_eq!(terminals.process_id("srv"), Some("41"));
    let stopped = terminals.stopped("srv");
    assert_eq!(
        stopped.map(|task| task.state),
        Some(BackgroundTaskState::Stopped)
    );
    assert_eq!(terminals.process_id("srv"), None);
    // The item completes after the stop: nothing more to report.
    assert_eq!(
        terminals.observe("item/completed", &completed("srv", "failed")),
        None
    );
}

#[test]
fn foreground_buffer_is_capped_on_a_char_boundary() {
    let mut open = OpenCommand::default();
    open.buffer(&"x".repeat(MAX_FOREGROUND_OUTPUT - 1));
    open.buffer("éé");
    assert_eq!(open.output.len(), MAX_FOREGROUND_OUTPUT - 1);
    assert!(open.output_cut);
}

#[test]
fn other_items_are_ignored() {
    let mut terminals = BackgroundTerminals::new(temp_output_dir());
    let message = json!({ "item": { "type": "agentMessage", "id": "m", "status": "inProgress" } });
    terminals.observe("item/started", &message);
    assert!(!terminals.has_open_commands());
}

#[test]
fn item_ids_become_safe_file_names() {
    assert_eq!(file_stem("exec-1a_B"), "exec-1a_B");
    assert_eq!(file_stem("../x y"), "___x_y");
}

#[test]
fn output_folder_is_new_private_and_never_someone_elses() -> TestResult {
    let base = temp_output_dir();
    let first = create_private_dir(&base)?;
    assert_eq!(first, base);
    // The name is taken (by us or anyone else): a new folder next to it.
    let second = create_private_dir(&base)?;
    assert_eq!(second, PathBuf::from(format!("{}-1", base.display())));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(fs::metadata(&first)?.permissions().mode() & 0o777, 0o700);
        let link_base = temp_output_dir();
        std::os::unix::fs::symlink(&first, &link_base)?;
        let beside_link = create_private_dir(&link_base)?;
        assert_ne!(beside_link, link_base);
        fs::remove_file(&link_base)?;
        fs::remove_dir(&beside_link)?;
    }
    fs::remove_dir(&first)?;
    fs::remove_dir(&second)?;
    Ok(())
}

#[test]
fn files_of_commands_with_similar_ids_do_not_collide() -> TestResult {
    let mut terminals = BackgroundTerminals::new(temp_output_dir());
    terminals.observe("item/started", &started("exec.a", "one", Some("1")));
    terminals.observe("item/started", &started("exec:a", "two", Some("2")));
    let listed = json!({ "data": [{ "itemId": "exec.a" }, { "itemId": "exec:a" }] });
    let files: Vec<_> = terminals
        .turn_ended(Some(&listed))
        .into_iter()
        .filter_map(|task| task.output_file)
        .collect();
    let [first, second] = files.as_slice() else {
        return Err(format!("expected two files: {files:?}").into());
    };
    assert_ne!(first, second);
    Ok(())
}

#[test]
fn notifications_of_other_threads_are_skipped() {
    assert!(is_for_thread(&json!({ "threadId": "main" }), "main"));
    assert!(is_for_thread(&json!({ "itemId": "x" }), "main"));
    assert!(!is_for_thread(&json!({ "threadId": "title" }), "main"));
}
