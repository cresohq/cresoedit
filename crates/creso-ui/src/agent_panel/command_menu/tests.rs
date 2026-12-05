use creso_agents::AgentCommand;
use creso_core::prompt_skills::{PromptSkillError, PromptSkills};

use super::{MenuChoice, MenuQuery, PickedChoice, runs_command_now};

fn command(name: &str, input_hint: Option<&str>) -> AgentCommand {
    AgentCommand {
        name: name.to_owned(),
        description: String::new(),
        input_hint: input_hint.map(ToOwned::to_owned),
    }
}

fn labels(choices: &[MenuChoice<'_>]) -> Vec<String> {
    choices
        .iter()
        .map(|choice| match choice {
            MenuChoice::Agent(command) => format!("agent:{}", command.name),
            MenuChoice::Skill(name) => format!("skill:{name}"),
            MenuChoice::Create => String::from("create"),
        })
        .collect()
}

fn query(draft: &str) -> Result<MenuQuery, &'static str> {
    MenuQuery::at(draft, draft.len()..draft.len()).ok_or("missing query")
}

#[test]
fn finds_only_a_standalone_slash_at_the_caret() -> Result<(), &'static str> {
    let before = "Prüfen\n  /Re";
    let draft = format!("{before}  \nKeep this.");
    let found = MenuQuery::at(&draft, before.len()..before.len()).ok_or("missing query")?;
    assert_eq!(found.prefix, "re");
    assert_eq!(draft.get(found.range.clone()), Some("/Re"));
    assert!(!found.at_prompt_start);

    for text in ["Review /src", "/src/file", "/review more"] {
        assert!(MenuQuery::at(text, text.len()..text.len()).is_none());
    }
    assert!(MenuQuery::at("/review", 4..4).is_none());
    assert!(MenuQuery::at("/review", 0..7).is_none());
    assert!(MenuQuery::at("/", 1..1).is_some());
    assert!(query("\n  /plugin:skill")?.at_prompt_start);
    Ok(())
}

#[test]
fn filters_and_orders_saved_skills_and_exposes_creation() -> Result<(), PromptSkillError> {
    let mut skills = PromptSkills::default();
    skills.save("review-tests", "Check tests".into(), None)?;
    skills.save("review", "Check changes".into(), None)?;
    skills.save("explain", "Explain changes".into(), None)?;
    let names = MenuQuery::at("/RE", 3..3).map(|query| labels(&query.matches(&[], &skills)));
    assert_eq!(
        names.as_deref(),
        Some(
            ["skill:review", "skill:review-tests"]
                .map(String::from)
                .as_slice()
        )
    );
    let empty = PromptSkills::default();
    let all = MenuQuery::at("/", 1..1).map(|query| labels(&query.matches(&[], &empty)));
    assert_eq!(all, Some(vec![String::from("create")]));
    Ok(())
}

#[test]
fn lists_agent_commands_first_with_prefix_matches_leading() -> Result<(), Box<dyn std::error::Error>>
{
    let commands = [
        command("pr-comments", None),
        command("review", Some("PR number")),
        command("security-review", None),
        command("compact", None),
    ];
    let mut skills = PromptSkills::default();
    skills.save("review-tests", "Check tests".into(), None)?;
    assert_eq!(
        labels(&query("/Rev")?.matches(&commands, &skills)),
        [
            "agent:review",
            "agent:security-review",
            "skill:review-tests"
        ]
    );
    assert_eq!(query("/")?.matches(&commands, &skills).len(), 6);
    Ok(())
}

#[test]
fn hides_agent_commands_after_other_text() -> Result<(), &'static str> {
    let commands = [command("compact", None)];
    let skills = PromptSkills::default();
    assert!(
        query("Please\n/comp")?
            .matches(&commands, &skills)
            .is_empty()
    );
    assert_eq!(
        labels(&query("  \n /comp")?.matches(&commands, &skills)),
        ["agent:compact"]
    );
    Ok(())
}

#[test]
fn enter_inserts_commands_and_shift_enter_runs_those_without_arguments() {
    assert!(!runs_command_now(false, false));
    assert!(!runs_command_now(true, false));
    assert!(runs_command_now(false, true));
    assert!(!runs_command_now(true, true));
}

#[test]
fn picking_a_command_leaves_room_for_arguments() {
    let compact = command("compact", None);
    let review = command("review", Some("PR number"));
    assert_eq!(
        MenuChoice::Agent(&compact).pick(),
        PickedChoice::Agent {
            invocation: String::from("/compact "),
            takes_input: false,
        }
    );
    assert_eq!(
        MenuChoice::Agent(&review).pick(),
        PickedChoice::Agent {
            invocation: String::from("/review "),
            takes_input: true,
        }
    );
}

#[test]
fn inserted_command_does_not_reopen_the_menu() {
    let draft = command("work-issue", None).invocation();
    assert_eq!(MenuQuery::at(&draft, draft.len()..draft.len()), None);
}

#[test]
fn rows_label_the_source_and_argument_hint() -> Result<(), PromptSkillError> {
    let mut skills = PromptSkills::default();
    skills.save("explain", "\n  Explain changes\nin detail".into(), None)?;
    let review = command("review", Some("PR number"));
    let row = MenuChoice::Agent(&review).row(&skills, "Claude Code");
    assert_eq!(row.command, "/review");
    assert_eq!(row.hint.as_deref(), Some("<PR number>"));
    assert_eq!(row.description, None);
    assert_eq!(row.source, "Claude Code");
    let row = MenuChoice::Skill("explain").row(&skills, "Claude Code");
    assert_eq!(row.description, Some("Explain changes"));
    assert_eq!(row.source, "Skill");
    assert_eq!(
        MenuChoice::Agent(&review).shortcuts(),
        ["Enter  Insert command"]
    );
    let compact = command("compact", None);
    assert_eq!(
        MenuChoice::Agent(&compact).shortcuts().first(),
        Some(&"Enter  Insert command")
    );
    Ok(())
}
