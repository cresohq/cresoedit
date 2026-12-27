use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;
use std::sync::{Arc, Barrier};
use std::thread;

use proptest::prelude::*;

use super::*;

fn task(name: &str, command: &str) -> ProjectTask {
    ProjectTask {
        name: name.to_owned(),
        command: command.to_owned(),
        cwd: None,
        env: BTreeMap::new(),
    }
}

#[test]
fn parses_full_task_file() -> Result<(), Box<dyn Error>> {
    let text = r#"
[[task]]
name = "Test"
command = "cargo test && echo done"
cwd = "crates/core"

[task.env]
RUST_LOG = "debug"

[[task]]
name = "Dev"
command = "npm run dev"
"#;
    let tasks = parse_tasks(text)?;
    assert_eq!(tasks.len(), 2);
    let first = tasks.first().ok_or("missing first task")?;
    assert_eq!(first.name, "Test");
    assert_eq!(first.cwd.as_deref(), Some("crates/core"));
    assert_eq!(first.env.get("RUST_LOG").map(String::as_str), Some("debug"));
    let second = tasks.get(1).ok_or("missing second task")?;
    assert_eq!(second.cwd, None);
    assert!(second.env.is_empty());
    Ok(())
}

#[test]
fn empty_and_header_only_files_have_no_tasks() -> Result<(), Box<dyn Error>> {
    assert_eq!(parse_tasks("")?, Vec::<ProjectTask>::new());
    assert_eq!(parse_tasks(&empty_tasks_file())?, Vec::<ProjectTask>::new());
    Ok(())
}

#[test]
fn parse_rejects_invalid_files() {
    assert!(matches!(
        parse_tasks("[[task]]\nname = \"a\"\n"),
        Err(TaskError::Parse(_))
    ));
    assert!(matches!(
        parse_tasks("[[task]]\nname = \" \"\ncommand = \"ls\"\n"),
        Err(TaskError::EmptyName)
    ));
    assert!(matches!(
        parse_tasks("[[task]]\nname = \"a\"\ncommand = \"\"\n"),
        Err(TaskError::EmptyCommand)
    ));
    assert!(matches!(
        parse_tasks(
            "[[task]]\nname = \"Build\"\ncommand = \"a\"\n[[task]]\nname = \"build \"\ncommand = \"b\"\n"
        ),
        Err(TaskError::DuplicateName(name)) if name == "build"
    ));
    assert!(matches!(
        parse_tasks("[[task]]\nname = \"a\"\ncommand = \"b\"\n[task.env]\n\"1X\" = \"y\"\n"),
        Err(TaskError::InvalidEnv(key)) if key == "1X"
    ));
}

#[test]
fn serialize_omits_empty_optional_fields_and_round_trips() -> Result<(), Box<dyn Error>> {
    let mut with_env = task("Run", "cargo run");
    with_env.cwd = Some("app".to_owned());
    with_env.env.insert("PORT".to_owned(), "8080".to_owned());
    let tasks = vec![task("Test", "cargo test"), with_env];
    let text = serialize_tasks(&tasks)?;
    assert!(text.starts_with("# CresoEdit tasks"));
    let body = text
        .strip_prefix(empty_tasks_file().as_str())
        .ok_or("missing header")?;
    let first_block = body.split("[[task]]").nth(1).ok_or("missing block")?;
    assert!(!first_block.contains("cwd"));
    assert!(!first_block.contains("env"));
    assert_eq!(parse_tasks(&text)?, tasks);
    Ok(())
}

#[test]
fn a_renamed_project_folder_is_not_created_again() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("renamed");
    assert!(save_tasks(&root, &[task("Test", "cargo test")]).is_err());
    assert!(ensure_tasks_file(&root).is_err());
    assert!(!root.exists());
    Ok(())
}

#[test]
fn save_load_and_ensure_use_project_local_file() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    assert_eq!(load_tasks(root)?, Vec::<ProjectTask>::new());
    assert!(!tasks_file_path(root).exists());

    let tasks = vec![task("Test", "cargo test")];
    save_tasks(root, &tasks)?;
    assert_eq!(
        tasks_file_path(root),
        root.join(".cresoedit").join("tasks.toml")
    );
    assert_eq!(load_tasks(root)?, tasks);

    // `ensure_tasks_file` never overwrites existing tasks.
    assert_eq!(ensure_tasks_file(root)?, tasks_file_path(root));
    assert_eq!(load_tasks(root)?, tasks);
    Ok(())
}

#[test]
fn ensure_creates_header_only_file() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = ensure_tasks_file(dir.path())?;
    assert_eq!(std::fs::read_to_string(&path)?, empty_tasks_file());
    assert_eq!(load_tasks(dir.path())?, Vec::<ProjectTask>::new());
    Ok(())
}

#[test]
fn save_refuses_invalid_lists() {
    let dir = tempfile::tempdir();
    let Ok(dir) = dir else {
        return;
    };
    let result = save_tasks(dir.path(), &[task("a", "x"), task("A", "y")]);
    assert!(matches!(result, Err(TaskError::DuplicateName(_))));
    assert!(!tasks_file_path(dir.path()).exists());
}

#[test]
fn resolved_cwd_defaults_to_root_and_joins_relative_paths() {
    let root = Path::new("/projects/app");
    let mut t = task("a", "b");
    assert_eq!(t.resolved_cwd(root), root);
    t.cwd = Some("  ".to_owned());
    assert_eq!(t.resolved_cwd(root), root);
    t.cwd = Some("web".to_owned());
    assert_eq!(t.resolved_cwd(root), root.join("web"));
    t.cwd = Some("/tmp".to_owned());
    assert_eq!(t.resolved_cwd(root), Path::new("/tmp"));
    if let Some(home) = dirs::home_dir() {
        t.cwd = Some("~/code".to_owned());
        assert_eq!(t.resolved_cwd(root), home.join("code"));
    }
}

#[test]
fn env_assignments_parse_and_format() -> Result<(), Box<dyn Error>> {
    let env = parse_env_assignments(" RUST_LOG = debug ; PORT=8080\nGREETING=hello world;; ")?;
    assert_eq!(env.get("RUST_LOG").map(String::as_str), Some("debug"));
    assert_eq!(env.get("PORT").map(String::as_str), Some("8080"));
    assert_eq!(env.get("GREETING").map(String::as_str), Some("hello world"));
    assert_eq!(
        format_env_assignments(&env),
        "GREETING=hello world; PORT=8080; RUST_LOG=debug"
    );
    assert!(parse_env_assignments("")?.is_empty());
    assert!(matches!(
        parse_env_assignments("NOVALUE"),
        Err(TaskError::InvalidEnv(_))
    ));
    assert!(matches!(
        parse_env_assignments("BAD-KEY=1"),
        Err(TaskError::InvalidEnv(_))
    ));
    // `;` in values is escaped in the form and survives a round trip.
    let mut with_semicolon = BTreeMap::new();
    with_semicolon.insert("LIST".to_owned(), r"a;b\c".to_owned());
    let text = format_env_assignments(&with_semicolon);
    assert_eq!(text, r"LIST=a\;b\\c");
    assert_eq!(parse_env_assignments(&text)?, with_semicolon);
    let env = parse_env_assignments(r"WIN=C:\tools; X=1")?;
    assert_eq!(env.get("WIN").map(String::as_str), Some(r"C:\tools"));
    // Values may contain `=`.
    let env = parse_env_assignments("OPTS=a=b")?;
    assert_eq!(env.get("OPTS").map(String::as_str), Some("a=b"));
    Ok(())
}

#[test]
fn env_key_validation() {
    for key in ["A", "_x", "RUST_LOG", "a1"] {
        assert!(is_valid_env_key(key), "{key}");
    }
    for key in ["", "1A", "A-B", "A B", "Ä"] {
        assert!(!is_valid_env_key(key), "{key}");
    }
}

#[test]
fn draft_validation_allows_renaming_in_place_but_not_clashes() -> Result<(), Box<dyn Error>> {
    let existing = vec![task("Test", "cargo test"), task("Build", "cargo build")];
    let draft = TaskDraft {
        name: " test ".to_owned(),
        command: " cargo test --all ".to_owned(),
        cwd: String::new(),
        env: String::new(),
    };
    let edited = draft.to_task(&existing, Some(0))?;
    assert_eq!(edited.name, "test");
    assert_eq!(edited.command, "cargo test --all");
    assert_eq!(edited.cwd, None);
    assert!(matches!(
        draft.to_task(&existing, None),
        Err(TaskError::DuplicateName(_))
    ));
    assert!(matches!(
        draft.to_task(&existing, Some(1)),
        Err(TaskError::DuplicateName(_))
    ));
    let empty = TaskDraft::default();
    assert!(matches!(
        empty.to_task(&[], None),
        Err(TaskError::EmptyName)
    ));
    Ok(())
}

#[test]
fn draft_round_trips_existing_task() -> Result<(), Box<dyn Error>> {
    let mut original = task("Serve", "npm run dev");
    original.cwd = Some("web".to_owned());
    original.env.insert("PORT".to_owned(), "3000".to_owned());
    let draft = TaskDraft::from_task(&original);
    assert_eq!(draft.env, "PORT=3000");
    assert_eq!(
        draft.to_task(std::slice::from_ref(&original), Some(0))?,
        original
    );
    Ok(())
}

#[test]
fn upsert_and_remove() {
    let tasks = vec![task("a", "1"), task("b", "2")];
    let replaced = upsert_task(&tasks, Some(1), task("c", "3"));
    assert_eq!(replaced, vec![task("a", "1"), task("c", "3")]);
    let appended = upsert_task(&tasks, None, task("c", "3"));
    assert_eq!(appended.len(), 3);
    let out_of_range = upsert_task(&tasks, Some(9), task("c", "3"));
    assert_eq!(out_of_range.len(), 3);
    assert_eq!(remove_task(&tasks, 0), vec![task("b", "2")]);
    assert_eq!(remove_task(&tasks, 5), tasks);
}

#[test]
fn filter_matches_name_and_command_words() {
    let tasks = vec![
        task("Test", "cargo test"),
        task("Dev server", "npm run dev"),
        task("Lint", "cargo clippy"),
    ];
    assert_eq!(filter_tasks(&tasks, ""), vec![0, 1, 2]);
    assert_eq!(filter_tasks(&tasks, "cargo"), vec![0, 2]);
    assert_eq!(filter_tasks(&tasks, "DEV npm"), vec![1]);
    assert_eq!(filter_tasks(&tasks, "missing"), Vec::<usize>::new());
}

fn arb_task() -> impl Strategy<Value = ProjectTask> {
    (
        "[A-Za-z][A-Za-z0-9 ]{0,12}",
        "[ -~]{1,30}",
        proptest::option::of("[a-z/]{1,10}"),
        proptest::collection::btree_map("[A-Z_][A-Z0-9_]{0,6}", "[ -~]{0,12}", 0..3),
    )
        .prop_filter_map("non-blank fields", |(name, command, cwd, env)| {
            let task = ProjectTask {
                name: name.trim().to_owned(),
                command: command.trim().to_owned(),
                cwd,
                env,
            };
            (!task.name.is_empty() && !task.command.is_empty()).then_some(task)
        })
}

proptest! {
    #[test]
    fn serialisation_round_trips(tasks in proptest::collection::vec(arb_task(), 0..5)) {
        let mut unique: Vec<ProjectTask> = Vec::new();
        for task in tasks {
            if !unique.iter().any(|t| t.name.eq_ignore_ascii_case(&task.name)) {
                unique.push(task);
            }
        }
        let text = serialize_tasks(&unique).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let parsed = parse_tasks(&text).map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert_eq!(parsed, unique);
    }

    #[test]
    fn env_format_parse_round_trips(
        env in proptest::collection::btree_map("[A-Z_][A-Z0-9_]{0,6}", "[!-~]([ -~]{0,10}[!-~])?", 0..4)
    ) {
        let text = format_env_assignments(&env);
        let parsed = parse_env_assignments(&text).map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert_eq!(parsed, env);
    }
}

#[test]
fn remote_task_folders_stay_on_the_host() {
    let root = creso_ssh::encode("never-connected.invalid", "/srv/app");
    let mut build = task("build", "make");
    assert_eq!(build.resolved_cwd(&root), root);
    build.cwd = Some("web".into());
    assert_eq!(build.resolved_cwd(&root), root.join("web"));
    build.cwd = Some("/opt/tools".into());
    assert_eq!(
        build.resolved_cwd(&root),
        creso_ssh::encode("never-connected.invalid", "/opt/tools")
    );
    // Without a connection the remote home is unknown: never the local home folder.
    build.cwd = Some("~/bin".into());
    assert_eq!(build.resolved_cwd(&root), root);
}

#[test]
fn remote_task_files_are_never_written_locally() {
    let root = creso_ssh::encode("never-connected.invalid", "/srv/app");
    let saved = save_tasks(&root, &[task("build", "make")]);
    assert!(
        matches!(saved, Err(TaskError::Io(ref io)) if io.kind() == std::io::ErrorKind::NotConnected)
    );
    assert!(ensure_tasks_file(&root).is_err());
    assert!(load_tasks(&root).is_err());
    assert!(
        !Path::new("ssh:").exists(),
        "no local folder named after the remote path"
    );
}

#[test]
fn delayed_earlier_save_cannot_restore_deleted_task() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let initial = vec![task("A", "echo a"), task("B", "echo b")];
    let deleted = vec![task("A", "echo a")];
    save_tasks(root, &initial)?;

    let delayed_a = reserve_task_save(root);
    let delete_b = reserve_task_save(root);

    // The newer save completes first; releasing the delayed earlier save must not overwrite it.
    assert_eq!(delete_b.save(&deleted)?, TaskSaveOutcome::Written);
    assert_eq!(delayed_a.save(&initial)?, TaskSaveOutcome::Superseded);
    assert_eq!(load_tasks(root)?, deleted);
    Ok(())
}

#[test]
fn save_delayed_before_atomic_write_does_not_overwrite_newer_save() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let initial = vec![task("A", "echo a"), task("B", "echo b")];
    let deleted = vec![task("A", "echo a")];
    save_tasks(root, &initial)?;

    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let delayed_a = reserve_task_save(root);

    let entered_a = Arc::clone(&entered);
    let release_a = Arc::clone(&release);
    let thread_a = thread::spawn(move || {
        delayed_a.save_with_hook(&initial, || {
            entered_a.wait();
            release_a.wait();
        })
    });

    // Wait until save A holds the per-project lock right before its atomic write.
    entered.wait();

    let delete_b = reserve_task_save(root);
    let latest = deleted.clone();
    let thread_b = thread::spawn(move || delete_b.save(&latest));

    release.wait();

    let outcome_a = thread_a.join().map_err(|_| "save A thread panicked")??;
    let outcome_b = thread_b.join().map_err(|_| "save B thread panicked")??;
    assert_eq!(outcome_a, TaskSaveOutcome::Written);
    assert_eq!(outcome_b, TaskSaveOutcome::Written);
    assert_eq!(load_tasks(root)?, deleted);
    Ok(())
}

#[test]
fn load_tasks_waits_for_in_progress_save() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let initial = vec![task("A", "echo a"), task("B", "echo b")];
    let deleted = vec![task("A", "echo a")];
    save_tasks(root, &initial)?;

    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let save_ticket = reserve_task_save(root);

    let entered_writer = Arc::clone(&entered);
    let release_writer = Arc::clone(&release);
    let deleted_writer = deleted.clone();
    let writer = thread::spawn(move || {
        save_ticket.save_with_hook(&deleted_writer, || {
            entered_writer.wait();
            release_writer.wait();
        })
    });

    entered.wait();

    let reader_root = root.to_path_buf();
    let reader = thread::spawn(move || load_tasks(&reader_root));

    release.wait();

    let outcome = writer.join().map_err(|_| "writer thread panicked")??;
    let loaded = reader.join().map_err(|_| "reader thread panicked")??;
    assert_eq!(outcome, TaskSaveOutcome::Written);
    assert_eq!(loaded, deleted);
    Ok(())
}
