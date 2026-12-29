use creso_agents::AgentCommand;

use super::{COMMANDS, CommandId, Input, KEYS, classify, edit_distance, help_list, unknown_hint};

fn agent() -> Vec<AgentCommand> {
    ["review", "model", "work-issue"]
        .iter()
        .map(|name| AgentCommand {
            name: (*name).to_owned(),
            description: String::new(),
            input_hint: None,
        })
        .collect()
}

#[test]
fn a_text_means_exactly_what_was_typed() {
    let agent = agent();
    let own = |text| match classify(text, &agent) {
        Input::Command(command, value) => Some((command.id, value)),
        _ => None,
    };
    for (text, expected) in [
        ("/mode", (CommandId::Mode, "")),
        ("/mode plan", (CommandId::Mode, "plan")),
        ("/EFFORT  high ", (CommandId::Effort, "high")),
        ("/exit", (CommandId::Quit, "")),
        // Listed by the agent as well.
        ("/model opus", (CommandId::Model, "opus")),
    ] {
        assert_eq!(own(text), Some(expected), "{text:?}");
    }
    for (text, expected) in [
        ("/review", Input::Agent),
        ("/review the diff", Input::Agent),
        ("/models", Input::Unknown("models")),
        ("/c", Input::Unknown("c")),
        ("/plan", Input::Unknown("plan")),
        ("/", Input::Unknown("")),
        ("/no/such/file is missing", Input::Message),
        ("/tmp/file", Input::Message),
        ("/what?", Input::Message),
        (" /mode", Input::Message),
        ("hello /mode", Input::Message),
    ] {
        assert_eq!(classify(text, &agent), expected, "{text:?}");
    }
}

#[test]
fn a_folder_of_the_root_starts_a_message() -> Result<(), Box<dyn std::error::Error>> {
    // Which folders there are differs, so one that exists is looked up.
    let Some(name) = std::fs::read_dir("/")?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .find(|name| name.chars().all(char::is_alphanumeric))
    else {
        return Ok(());
    };
    assert_eq!(classify(&format!("/{name} is full"), &[]), Input::Message);
    Ok(())
}

#[test]
fn an_unknown_command_names_the_similar_ones() {
    for (word, similar) in [
        ("models", "/model, /mode"),
        ("efort", "/effort"),
        ("reviw", "/review"),
        ("c", "/chats, /clear, /cancel"),
    ] {
        let hint = unknown_hint(word, &agent());
        assert!(
            hint.contains(&format!("Did you mean {similar}?")),
            "{word}: {hint}"
        );
    }
    let hint = unknown_hint("xyzzyx", &agent());
    assert!(hint.contains("Type / to see all commands"), "{hint}");
}

#[test]
fn the_help_lists_every_command_and_key() {
    let help = help_list("  ");
    for command in COMMANDS {
        assert!(help.contains(&command.synopsis()), "{}", command.name);
    }
    for (key, _) in KEYS {
        assert!(help.contains(key), "{key}");
    }
    assert!(crate::args::help_text().contains(&help));
}

#[test]
fn edit_distance_counts_changed_letters() {
    for (left, right, distance) in [
        ("", "", 0),
        ("", "abc", 3),
        ("mode", "model", 1),
        ("kitten", "sitting", 3),
    ] {
        assert_eq!(edit_distance(left, right), distance, "{left} {right}");
    }
}
