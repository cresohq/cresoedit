use std::error::Error;
use std::fs;

use tempfile::tempdir;

use super::{MAX_COMMIT_HISTORY, ProjectStore};

#[test]
fn commit_messages_survive_reload_and_are_separate_for_each_repo() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store_path = temp.path().join("projects.toml");
    let repo = temp.path().join("repo");
    let submodule = repo.join("vendor/library");
    fs::write(&store_path, "projects = []\n")?;
    let mut store = ProjectStore::load(store_path.clone())?;
    assert_eq!(store.commit_messages(&repo), &[] as &[String]);
    assert!(!store.remember_commit_message(&repo, "  "));
    let message = "Add feature\n\nExplain why it matters.";
    assert!(store.remember_commit_message(&repo, message));
    assert!(store.remember_commit_message(&repo, "Fix bug"));
    assert!(store.remember_commit_message(&repo, message));
    assert!(!store.remember_commit_message(&repo, message));
    assert!(store.remember_commit_message(&submodule, "Update library"));
    store.save()?;

    let store = ProjectStore::load(store_path)?;
    assert_eq!(store.commit_messages(&repo), ["Fix bug", message]);
    assert_eq!(store.commit_messages(&submodule), ["Update library"]);
    Ok(())
}

#[test]
fn commit_message_history_merges_legacy_path_in_order() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;
    let repo = temp.path().join("repo");
    fs::create_dir(&repo)?;
    let repo = repo.canonicalize()?;
    let legacy_path = repo.join("..").join("repo");
    store.commit_messages.insert(
        repo.clone(),
        ["Existing message", "Repeated message"]
            .map(String::from)
            .to_vec(),
    );
    store.commit_messages.insert(
        legacy_path.clone(),
        ["Legacy message", "Repeated message"]
            .map(String::from)
            .to_vec(),
    );

    assert!(store.remember_commit_message(&legacy_path, "New message"));
    assert!(!store.commit_messages.contains_key(&legacy_path));
    assert_eq!(
        store.commit_messages(&repo),
        [
            "Existing message",
            "Legacy message",
            "Repeated message",
            "New message"
        ]
    );
    Ok(())
}

#[test]
fn commit_message_history_keeps_the_most_recent_entries() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;
    let repo = temp.path();
    for i in 0..=MAX_COMMIT_HISTORY {
        assert!(store.remember_commit_message(repo, &format!("Message {i}")));
    }
    let messages = store.commit_messages(repo);
    assert_eq!(messages.len(), MAX_COMMIT_HISTORY);
    assert_eq!(messages.first().map(String::as_str), Some("Message 1"));
    Ok(())
}

#[test]
fn add_pin_persist_and_reload_projects() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store_path = temp.path().join("config").join("projects.toml");
    let proj_a = temp.path().join("alpha");
    let proj_b = temp.path().join("beta");
    fs::create_dir_all(&proj_a)?;
    fs::create_dir_all(&proj_b)?;

    let mut store = ProjectStore::load(store_path.clone())?;
    store.add_or_open(&proj_a)?;
    store.add_or_open(&proj_b)?;
    assert!(store.toggle_pin(&proj_a));
    assert!(store.rename(&proj_a, "Alpha Core"));
    store.update_session(
        &proj_a,
        vec![proj_a.join("main.rs")],
        vec![proj_a.join("src")],
        super::ProjectSearchSession {
            query: String::from("TODO"),
            include: String::from("*.rs"),
            exclude: String::from("target"),
            case_sensitive: false,
            regex: true,
            whole_word: true,
            query_history: vec![String::from("FIXME"), String::from("TODO")],
            include_history: vec![String::from("*.rs")],
            exclude_history: Vec::new(),
        },
    );
    store.save()?;

    let reloaded = ProjectStore::load(store_path)?;
    let sorted = reloaded.sorted_projects();
    assert_eq!(sorted.len(), 2);
    let first = sorted.first().ok_or("expected first project")?;
    assert_eq!(first.name, "Alpha Core");
    assert!(first.pinned);
    assert_eq!(first.open_files.len(), 1);
    assert_eq!(first.expanded_dirs.len(), 1);
    assert_eq!(first.search.query, "TODO");
    assert_eq!(first.search.query_history, vec!["FIXME", "TODO"]);
    assert!(first.search.regex && first.search.whole_word && !first.search.case_sensitive);

    let filtered = reloaded.filter_projects("alpha");
    assert_eq!(filtered.len(), 1);
    Ok(())
}

#[test]
fn adding_file_instead_of_directory_fails() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let file = temp.path().join("notes.txt");
    fs::write(&file, "hello")?;

    let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;
    assert!(store.add_or_open(&file).is_err());
    Ok(())
}

#[test]
fn removing_active_project_clears_active_pointer() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let proj = temp.path().join("demo");
    fs::create_dir_all(&proj)?;

    let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;
    store.add_or_open(&proj)?;
    assert!(store.active_project_path().is_some());

    assert!(store.remove(&proj));
    assert!(store.active_project_path().is_none());
    assert_eq!(store.sorted_projects().len(), 0);
    Ok(())
}

#[test]
fn update_session_reports_false_when_nothing_changed() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let proj = temp.path().join("demo");
    fs::create_dir_all(&proj)?;
    let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;
    store.add_or_open(&proj)?;

    let files = vec![proj.join("src/main.rs")];
    let dirs = vec![proj.join("src")];
    let search = super::ProjectSearchSession {
        query: String::from("needle"),
        ..super::ProjectSearchSession::default()
    };
    assert!(store.update_session(&proj, files.clone(), dirs.clone(), search.clone()));
    assert!(!store.update_session(&proj, files, dirs, search));
    Ok(())
}
