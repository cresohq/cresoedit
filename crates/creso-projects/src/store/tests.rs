use std::error::Error;
use std::fs;
use std::path::Path;

use creso_core::{EditorSession, FileView, LayoutNode, SavedAxis};
use tempfile::tempdir;

use super::{MAX_COMMIT_HISTORY, ProjectEntry, ProjectSession, ProjectStore};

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
    let legacy_path = temp.path().join("repo").join("..").join("repo");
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
        ProjectSession {
            open_files: vec![proj_a.join("main.rs")],
            expanded_dirs: vec![proj_a.join("src")],
            search: super::ProjectSearchSession {
                query: String::from("TODO"),
                include: String::from("*.rs"),
                exclude: String::from("target"),
                case_sensitive: false,
                regex: true,
                whole_word: true,
                query_history: vec![String::from("FIXME"), String::from("TODO")],
                include_history: vec![String::from("*.rs")],
                exclude_history: Vec::new(),
                find_history: vec![String::from("fn main")],
                replace_history: vec![String::from("fn start")],
                terminal_find_history: vec![String::from("error"), String::from("warning")],
            },
            editor: EditorSession::default(),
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
    assert_eq!(first.search.find_history, vec!["fn main"]);
    assert_eq!(first.search.replace_history, vec!["fn start"]);
    assert_eq!(first.search.terminal_find_history, vec!["error", "warning"]);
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
fn adding_a_project_saves_it_without_opening_it() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let proj = temp.path().join("demo");
    fs::create_dir_all(&proj)?;
    let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;

    assert_eq!(store.add(&proj)?.name, "demo");
    store.add(&proj)?;
    assert_eq!(store.sorted_projects().len(), 1);
    assert!(store.active_project_path().is_none());
    assert!(store.add(&temp.path().join("missing")).is_err());
    Ok(())
}

#[test]
fn update_session_reports_false_when_nothing_changed() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let proj = temp.path().join("demo");
    fs::create_dir_all(&proj)?;
    let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;
    store.add_or_open(&proj)?;

    let mut session = ProjectSession {
        open_files: vec![proj.join("src/main.rs")],
        expanded_dirs: vec![proj.join("src")],
        search: super::ProjectSearchSession {
            query: String::from("needle"),
            ..super::ProjectSearchSession::default()
        },
        editor: EditorSession::default(),
    };
    assert!(store.update_session(&proj, session.clone()));
    assert!(!store.update_session(&proj, session.clone()));
    // A moved caret is a change; the same caret again is not.
    session.editor.files.push(FileView {
        path: proj.join("src/main.rs"),
        line: 4,
        ..FileView::default()
    });
    assert!(store.update_session(&proj, session.clone()));
    assert!(!store.update_session(&proj, session));
    Ok(())
}

fn sample_editor(root: &Path) -> EditorSession {
    EditorSession {
        layout: vec![
            LayoutNode::split(SavedAxis::Vertical, 0.3),
            LayoutNode::pane(
                vec![root.join("a.rs"), root.join("b.rs")],
                Some(root.join("b.rs")),
            ),
            LayoutNode::pane(vec![root.join("c.rs")], None),
        ],
        focused_pane: 1,
        files: vec![FileView {
            path: root.join("b.rs"),
            line: 40,
            column: 2,
            anchor_line: Some(38),
            anchor_column: Some(0),
            scroll_top: 512,
        }],
    }
}

#[test]
fn editor_layout_survives_save_and_reload() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store_path = temp.path().join("projects.toml");
    let proj = temp.path().join("demo");
    fs::create_dir_all(&proj)?;
    let mut store = ProjectStore::load(store_path.clone())?;
    store.add_or_open(&proj)?;
    let editor = sample_editor(&proj);
    let session = ProjectSession {
        open_files: vec![proj.join("a.rs"), proj.join("b.rs"), proj.join("c.rs")],
        editor: editor.clone(),
        ..ProjectSession::default()
    };
    assert!(store.update_session(&proj, session));
    store.save()?;

    let reloaded = ProjectStore::load(store_path)?;
    let entry = reloaded.get(&proj).ok_or("project missing")?;
    assert_eq!(entry.editor, editor);
    assert_eq!(entry.open_files.len(), 3);
    Ok(())
}

#[test]
fn project_file_without_or_with_a_damaged_editor_layout_still_loads() -> Result<(), Box<dyn Error>>
{
    let temp = tempdir()?;
    let store_path = temp.path().join("projects.toml");
    fs::write(
        &store_path,
        "[[projects]]\nname = \"old\"\nroot_path = \"/tmp/old\"\nopen_files = [\"/tmp/old/a.rs\"]\n\n\
         [[projects]]\nname = \"damaged\"\nroot_path = \"/tmp/damaged\"\n\
         open_files = [\"/tmp/damaged/a.rs\"]\neditor = \"not a table\"\n",
    )?;
    let store = ProjectStore::load(store_path)?;
    for name in ["old", "damaged"] {
        let entry = store
            .sorted_projects()
            .into_iter()
            .find(|entry| entry.name == name)
            .ok_or("project missing")?;
        assert_eq!(entry.open_files.len(), 1);
        assert!(entry.editor.is_empty());
    }
    Ok(())
}

#[test]
fn project_file_written_with_a_layout_reads_in_an_older_schema() -> Result<(), Box<dyn Error>> {
    /// `ProjectEntry` as versions before the saved layout knew it.
    #[derive(serde::Deserialize)]
    struct OldEntry {
        name: String,
        open_files: Vec<std::path::PathBuf>,
    }
    #[derive(serde::Deserialize)]
    struct OldFile {
        projects: Vec<OldEntry>,
    }
    let temp = tempdir()?;
    let store_path = temp.path().join("projects.toml");
    let proj = temp.path().join("demo");
    fs::create_dir_all(&proj)?;
    let mut store = ProjectStore::load(store_path.clone())?;
    store.add_or_open(&proj)?;
    let session = ProjectSession {
        open_files: vec![proj.join("a.rs")],
        editor: sample_editor(&proj),
        ..ProjectSession::default()
    };
    store.update_session(&proj, session);
    store.save()?;

    let old: OldFile = toml::from_str(&fs::read_to_string(store_path)?)?;
    let entry = old.projects.first().ok_or("project missing")?;
    assert_eq!(entry.name, "demo");
    assert_eq!(entry.open_files, vec![proj.join("a.rs")]);
    Ok(())
}

#[test]
fn project_file_without_find_histories_still_loads() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let store_path = temp.path().join("projects.toml");
    fs::write(
        &store_path,
        "[[projects]]\nname = \"old\"\nroot_path = \"/tmp/old\"\n\n\
         [projects.search]\nquery = \"TODO\"\nquery_history = [\"TODO\"]\n",
    )?;
    let store = ProjectStore::load(store_path)?;
    let entry = store
        .sorted_projects()
        .into_iter()
        .next()
        .ok_or("project missing")?;
    assert_eq!(entry.search.query_history, vec!["TODO"]);
    assert_eq!(entry.search.find_history, Vec::<String>::new());
    assert_eq!(entry.search.replace_history, Vec::<String>::new());
    assert_eq!(entry.search.terminal_find_history, Vec::<String>::new());
    Ok(())
}

#[test]
fn find_histories_are_clamped_when_saved() -> Result<(), Box<dyn Error>> {
    let temp = tempdir()?;
    let proj = temp.path().join("demo");
    fs::create_dir_all(&proj)?;
    let mut store = ProjectStore::load(temp.path().join("projects.toml"))?;
    store.add_or_open(&proj)?;
    let many: Vec<String> = (0..60).map(|i| format!("q{i}")).collect();
    let session = ProjectSession {
        search: super::ProjectSearchSession {
            find_history: many.clone(),
            replace_history: vec![String::from("  "), "x".repeat(600)],
            terminal_find_history: many,
            ..super::ProjectSearchSession::default()
        },
        ..ProjectSession::default()
    };
    assert!(store.update_session(&proj, session));
    let entry = store
        .sorted_projects()
        .into_iter()
        .next()
        .ok_or("project missing")?;
    let search = &entry.search;
    assert_eq!(search.find_history.len(), super::MAX_SEARCH_HISTORY);
    assert_eq!(search.find_history.first().map(String::as_str), Some("q10"));
    assert_eq!(
        search.terminal_find_history.len(),
        super::MAX_SEARCH_HISTORY
    );
    assert_eq!(search.replace_history.len(), 1);
    assert_eq!(
        search.replace_history.first().map(String::len),
        Some(super::MAX_SEARCH_HISTORY_ENTRY_BYTES)
    );
    Ok(())
}

#[test]
fn long_search_entries_are_cut_between_characters() {
    let limit = super::MAX_SEARCH_HISTORY_ENTRY_BYTES;
    let fits = "x".repeat(limit - 1);
    assert_eq!(super::clip_search_entry(&format!(" {fits}é ")), fits);
    let full = "é".repeat(limit / 2);
    assert_eq!(super::clip_search_entry(&format!("{full}é")), full);
}

/// Regression for #205: a single non-UTF-8 path used to fail the whole `projects.toml` write.
#[cfg(unix)]
#[test]
fn non_utf8_paths_are_left_out_and_everything_else_is_saved() -> Result<(), Box<dyn Error>> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let temp = tempdir()?;
    let store_path = temp.path().join("projects.toml");
    let proj = temp.path().join("demo");
    fs::create_dir_all(&proj)?;
    let bad_name = OsStr::from_bytes(b"bad\xff.rs");
    let bad_file = proj.join(bad_name);
    let bad_dir = proj.join(OsStr::from_bytes(b"dir\xfe"));
    let bad_root = temp.path().join(OsStr::from_bytes(b"root\xff"));

    let mut store = ProjectStore::load(store_path.clone())?;
    let good = store.add_or_open(&proj)?;
    let mut editor = sample_editor(&proj);
    if let Some(pane) = editor.layout.get_mut(2) {
        pane.tabs.push(bad_file.clone());
        pane.active = Some(bad_file.clone());
    }
    editor.files.push(FileView {
        path: bad_file.clone(),
        line: 3,
        ..FileView::default()
    });
    let session = ProjectSession {
        open_files: vec![proj.join("a.rs"), bad_file],
        expanded_dirs: vec![bad_dir, proj.join("src")],
        editor,
        ..ProjectSession::default()
    };
    assert!(store.update_session(&proj, session));
    store.projects.push(super::ProjectEntry {
        name: String::from("bad root"),
        root_path: bad_root.clone(),
        ..good
    });
    store.active_project = Some(bad_root.clone());
    assert!(store.remember_commit_message(&bad_root, "lost"));
    assert!(store.remember_commit_message(&proj, "kept"));

    store.save()?;

    let reloaded = ProjectStore::load(store_path)?;
    assert_eq!(reloaded.sorted_projects().len(), 1);
    assert!(reloaded.active_project_path().is_none());
    let entry = reloaded.get(&proj).ok_or("project missing")?;
    assert_eq!(entry.open_files, vec![proj.join("a.rs")]);
    assert_eq!(entry.expanded_dirs, vec![proj.join("src")]);
    assert_eq!(entry.editor, sample_editor(&proj));
    assert_eq!(reloaded.commit_messages(&proj), ["kept"]);
    assert!(
        reloaded.commit_messages(&bad_root).is_empty(),
        "lost messages were written"
    );
    // The in-memory store keeps the paths it could not write.
    assert_eq!(store.sorted_projects().len(), 2);
    assert_eq!(store.commit_messages(&bad_root), ["lost"]);
    Ok(())
}

#[test]
fn remote_projects_are_stored_by_host_and_path_without_credentials() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let store_path = dir.path().join("projects.toml");
    let mut store = ProjectStore::load_or_empty(store_path.clone());
    let root = creso_ssh::encode("devbox", "/srv/app");
    let entry = store.add_or_open(&root)?;
    assert_eq!(entry.name, "app (devbox)");
    assert!(entry.is_remote());
    assert!(ProjectEntry::root_exists(&entry.root_path));
    // A local folder with the same name stays a separate project.
    let local = dir.path().join("app");
    std::fs::create_dir(&local)?;
    store.add_or_open(&local)?;
    assert_eq!(store.sorted_projects().len(), 2);
    store.save()?;
    let saved = std::fs::read_to_string(&store_path)?;
    assert!(saved.contains("ssh://devbox/srv/app"));
    assert!(!saved.to_lowercase().contains("password"));
    let reloaded = ProjectStore::load_or_empty(store_path);
    assert!(reloaded.get(&root).is_some_and(ProjectEntry::is_remote));
    Ok(())
}

#[test]
fn root_exists_checks_local_folders_and_trusts_remote_roots() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    assert!(ProjectEntry::root_exists(dir.path()));
    assert!(!ProjectEntry::root_exists(&dir.path().join("gone")));
    let file = dir.path().join("file.txt");
    std::fs::write(&file, "x")?;
    assert!(!ProjectEntry::root_exists(&file));
    assert!(ProjectEntry::root_exists(&creso_ssh::encode(
        "devbox", "/srv/app"
    )));
    Ok(())
}

#[test]
fn add_or_open_with_status_reports_new_only_on_first_add() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let proj = dir.path().join("alpha");
    std::fs::create_dir(&proj)?;
    let mut store = ProjectStore::load_or_empty(dir.path().join("projects.toml"));

    let (first, is_new_first) = store.add_or_open_with_status(&proj)?;
    assert!(is_new_first);
    assert_eq!(first.name, "alpha");

    let (second, is_new_second) = store.add_or_open_with_status(&proj)?;
    assert!(!is_new_second);
    assert_eq!(second.root_path, first.root_path);
    Ok(())
}

#[test]
fn a_project_is_pinned_or_set_aside_and_stays_so() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let store_path = temp.path().join("projects.toml");
    let project = temp.path().join("shop");
    std::fs::create_dir_all(&project)?;
    let mut store = ProjectStore::load(store_path.clone())?;
    store.add(&project)?;
    let marks = |store: &ProjectStore| {
        let entry = store.get(&project);
        entry.map(|entry| (entry.pinned, entry.set_aside))
    };
    assert!(store.toggle_pin(&project));
    assert!(store.toggle_set_aside(&project));
    assert_eq!(marks(&store), Some((false, true)));
    store.save()?;
    let mut store = ProjectStore::load(store_path)?;
    store.add_or_open(&project)?;
    assert_eq!(
        marks(&store),
        Some((false, true)),
        "opening it keeps it aside"
    );
    assert!(store.toggle_pin(&project));
    assert_eq!(marks(&store), Some((true, false)));
    assert!(store.toggle_set_aside(&project) && store.toggle_set_aside(&project));
    assert_eq!(marks(&store), Some((false, false)));
    assert!(!store.toggle_set_aside(&temp.path().join("unknown")));
    Ok(())
}
