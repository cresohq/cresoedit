use std::path::PathBuf;

use proptest::prelude::*;
use serde_json::json;

use super::*;

fn found(task_id: &str, path: &str) -> (String, PathBuf) {
    (task_id.to_owned(), PathBuf::from(path))
}

#[test]
fn reads_the_adapter_output_field() {
    assert_eq!(
        output_file_field(&json!({ "outputFilePath": " /tmp/claude/tasks/b1.output " })),
        Some(PathBuf::from("/tmp/claude/tasks/b1.output"))
    );
    assert_eq!(
        output_file_field(&json!({ "output_file": "/tmp/tasks/b2.output" })),
        Some(PathBuf::from("/tmp/tasks/b2.output"))
    );
    assert_eq!(output_file_field(&json!({ "outputFilePath": "  " })), None);
    assert_eq!(output_file_field(&json!({ "asyncTaskId": "b1" })), None);
}

#[test]
fn reads_claude_code_background_bash_result() {
    let text = "Command running in background with ID: bnn0x15lt. Output is being written to: /private/tmp/claude-501/-Users-me-project/c486ebb9/tasks/bnn0x15lt.output. You will be notified when it completes.";
    assert_eq!(
        task_output_paths(text),
        [found(
            "bnn0x15lt",
            "/private/tmp/claude-501/-Users-me-project/c486ebb9/tasks/bnn0x15lt.output"
        )]
    );
}

#[test]
fn reads_a_path_at_the_end_of_a_line_or_text() {
    assert_eq!(
        task_output_paths("Output is being written to: /tmp/tasks/b1.output\nmore"),
        [found("b1", "/tmp/tasks/b1.output")]
    );
    assert_eq!(
        task_output_paths("Output is being written to: /tmp/tasks/b1.output"),
        [found("b1", "/tmp/tasks/b1.output")]
    );
}

#[test]
fn keeps_spaces_and_windows_paths() {
    assert_eq!(
        task_output_paths(
            "Output is being written to: /Users/me/Library/Application Support/claude/tasks/b1.output."
        ),
        [found(
            "b1",
            "/Users/me/Library/Application Support/claude/tasks/b1.output"
        )]
    );
    assert_eq!(
        task_output_paths(r"Output is being written to: C:\Users\me\AppData\Temp\tasks\b2.output."),
        [found("b2", r"C:\Users\me\AppData\Temp\tasks\b2.output")]
    );
}

#[test]
fn reads_several_paths_one_per_line() {
    let text = "Output is being written to: /tmp/tasks/a.output.\nOutput is being written to: /tmp/tasks/b.output.";
    assert_eq!(
        task_output_paths(text),
        [
            found("a", "/tmp/tasks/a.output"),
            found("b", "/tmp/tasks/b.output")
        ]
    );
}

#[test]
fn results_without_a_path_have_none() {
    for text in [
        "",
        "Command running in background with ID: bash_1",
        "total 0\nfile.output",
        "Output is being written to: relative/tasks/b1.output.",
        "Output is being written to: /tmp/logs/b1.output.",
        "Output is being written to: /tmp/tasks/b1.outputs",
        "Output is being written to: /tmp/tasks/b1.output.txt",
        "see /tmp/tasks/b1.output",
        "Output is being written to: /tmp/tasks/.output",
    ] {
        assert_eq!(task_output_paths(text), [], "{text:?}");
    }
}

proptest! {
    #[test]
    fn never_panics_and_only_returns_task_files(text in "\\PC{0,200}") {
        for (task_id, path) in task_output_paths(&text) {
            let path = path.to_string_lossy().into_owned();
            let file_name = format!("{task_id}.output");
            prop_assert!(path.ends_with(&file_name));
            prop_assert!(is_absolute(&path));
        }
    }

    #[test]
    fn finds_any_absolute_task_file(dir in "/[a-z0-9 _-]{0,20}", id in "[a-z0-9_]{1,12}") {
        let path = format!("{dir}/tasks/{id}.output");
        let text = format!("Output is being written to: {path}. Done.");
        prop_assert_eq!(task_output_paths(&text), vec![(id, PathBuf::from(path))]);
    }
}
