use std::path::{Path, PathBuf};

use creso_agents::AgentCommand;
use creso_projects::ProjectFile;

use super::{Apply, Sources, Suggestions, mention_at, suggest};
use crate::commands::ValueKind;
use crate::switching::PickerOption;

struct Fake {
    commands: Vec<AgentCommand>,
    files: Vec<ProjectFile>,
}

impl Fake {
    fn new() -> Self {
        let command = |name: &str, hint: Option<&str>| AgentCommand {
            name: name.to_owned(),
            description: format!("{name} of the agent"),
            input_hint: hint.map(str::to_owned),
        };
        let files = ["README.md", "src/main.rs", "docs/my notes.md"];
        Self {
            commands: vec![
                command("review", Some("<what>")),
                command("model", None),
                command("exit", None),
            ],
            files: files
                .iter()
                .map(|path| ProjectFile {
                    relative_path: (*path).to_owned(),
                    full_path: PathBuf::from("/project").join(path),
                    language: creso_core::LanguageId::from_path(Path::new(path)),
                })
                .collect(),
        }
    }
}

impl Sources for Fake {
    fn agent_commands(&self) -> &[AgentCommand] {
        &self.commands
    }

    fn values(&self, kind: ValueKind) -> Vec<PickerOption> {
        let option = |value: &str, label: &str| PickerOption {
            value: value.to_owned(),
            label: label.to_owned(),
            detail: String::new(),
        };
        match kind {
            ValueKind::Provider => vec![option("claude", "Claude Code"), option("codex", "Codex")],
            ValueKind::Model => vec![option("claude-opus-5-6", "Opus 5.6"), option("haiku", "")],
            _ => Vec::new(),
        }
    }

    fn files(&self) -> &[ProjectFile] {
        &self.files
    }

    fn root(&self) -> &Path {
        Path::new("/project")
    }
}

fn at_end(text: &str) -> Suggestions {
    suggest(text, text.len(), &Fake::new())
}

fn labels(list: &Suggestions) -> Vec<&str> {
    list.items.iter().map(|item| item.label.as_str()).collect()
}

#[test]
fn commands_and_values_are_suggested_while_typing() {
    for (text, expected) in [
        ("/th", vec!["/thinking"]),
        // Names that start with the word come before those that contain it.
        ("/mod", vec!["/mode", "/model"]),
        ("/rev", vec!["/review"]),
        ("/provider co", vec!["codex", "claude"]),
        ("/provider code", vec!["codex", "claude"]),
        ("/model ", vec!["claude-opus-5-6", "haiku"]),
        ("/model opus", vec!["claude-opus-5-6"]),
        ("/clear ", vec![]),
        ("/review ", vec![]),
        ("hello", vec![]),
        (" /mode", vec![]),
        ("", vec![]),
    ] {
        assert_eq!(labels(&at_end(text)), expected, "{text:?}");
    }
}

#[test]
fn the_whole_list_has_the_agents_commands_and_every_name_once() {
    let list = at_end("/");
    let labels = labels(&list);
    assert!(labels.contains(&"/review"), "{labels:?}");
    assert!(labels.contains(&"/mode"), "{labels:?}");
    // `/exit` is another name of `/quit`, so the agent's is never reached.
    assert!(!labels.contains(&"/exit"), "{labels:?}");
    let model: Vec<_> = list
        .items
        .iter()
        .filter(|item| item.label == "/model")
        .collect();
    assert_eq!(model.len(), 1);
    assert!(model.iter().all(|item| !item.detail.contains("agent")));
    assert!(list.items.iter().all(|item| !item.detail.is_empty()));
}

#[test]
fn nothing_is_highlighted_until_the_user_chooses() {
    let mut list = at_end("/c");
    assert_eq!(list.chosen(), None);
    assert!(list.completion().is_some());
    list.move_down();
    assert_eq!(list.selected, Some(0));
    list.move_up();
    assert_eq!(list.selected, None);
    for _ in 0..100 {
        list.move_down();
    }
    assert_eq!(list.selected, Some(list.items.len() - 1));
}

#[test]
fn files_are_suggested_after_an_at_sign() {
    let text = "read @REA please";
    let list = suggest(text, "read @REA".len(), &Fake::new());
    assert_eq!(labels(&list), ["README.md"]);
    assert_eq!(
        list.items.first().map(|item| &item.apply),
        Some(&Apply::Insert {
            range: 5..10,
            text: String::from("@README.md "),
        })
    );
    // The rest of the word behind the cursor goes as well.
    let list = suggest("@READ", "@RE".len(), &Fake::new());
    assert!(matches!(
        list.items.first().map(|item| &item.apply),
        Some(Apply::Insert { range, .. }) if *range == (0..5)
    ));
    let list = at_end("@notes");
    assert!(matches!(
        list.items.first().map(|item| &item.apply),
        Some(Apply::Insert { text, .. }) if text == "@\"docs/my notes.md\" "
    ));
    // The bare sign lists files as well, also behind a command of the agent.
    assert_eq!(at_end("@").items.len(), 3);
    assert_eq!(labels(&at_end("/review @main")), ["src/main.rs"]);
}

#[test]
fn an_at_sign_inside_a_word_is_no_file() {
    for (text, cursor, expected) in [
        ("@a", 2, Some(0..2)),
        ("ü @a", 5, Some(3..5)),
        ("x\n@a", 4, Some(2..4)),
        ("me@example.org", 14, None),
        ("@a b", 4, None),
        ("a @", 2, None),
        ("@abc d", 2, Some(0..4)),
        ("", 0, None),
    ] {
        assert_eq!(mention_at(text, cursor), expected, "{text:?} at {cursor}");
    }
}
