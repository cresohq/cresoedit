use std::collections::HashMap;

use serde_json::json;

use super::{
    Invocation, classify, command_list, leading_command, parse_skills, review_target, skill_text,
    user_input,
};

fn skill_paths() -> HashMap<String, String> {
    HashMap::from([(
        String::from("deploy"),
        String::from("/skills/deploy/SKILL.md"),
    )])
}

#[test]
fn parses_enabled_skills_with_the_best_description() {
    let value = json!({ "data": [
        { "cwd": "/repo", "errors": [], "skills": [
            {
                "name": "deploy", "path": "/skills/deploy/SKILL.md", "enabled": true, "scope": "repo",
                "description": "Long description\nmore", "shortDescription": "Legacy",
                "interface": { "shortDescription": "  Ship it  " }
            },
            { "name": "old", "path": "/skills/old/SKILL.md", "enabled": false, "scope": "user", "description": "x" },
            { "name": "two words", "path": "/skills/bad/SKILL.md", "enabled": true, "scope": "user", "description": "x" },
        ]},
        { "cwd": "/other", "errors": [], "skills": [
            { "name": "notes", "path": "/skills/notes/SKILL.md", "enabled": true, "scope": "user", "description": "\n Take notes \n" },
        ]},
    ]});
    let skills = parse_skills(&value);
    let summary: Vec<_> = skills
        .iter()
        .map(|skill| {
            (
                skill.name.as_str(),
                skill.description.as_str(),
                skill.path.as_str(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("deploy", "Ship it", "/skills/deploy/SKILL.md"),
            ("notes", "Take notes", "/skills/notes/SKILL.md"),
        ]
    );
    assert_eq!(parse_skills(&json!({})), []);
}

#[test]
fn lists_builtins_before_skills_without_shadowing_them() {
    let value = json!({ "data": [{ "cwd": "/repo", "errors": [], "skills": [
        { "name": "review", "path": "/skills/review/SKILL.md", "enabled": true, "scope": "repo", "description": "Mine" },
        { "name": "deploy", "path": "/skills/deploy/SKILL.md", "enabled": true, "scope": "repo", "description": "Ship" },
    ]}]});
    let names: Vec<_> = command_list(&parse_skills(&value))
        .into_iter()
        .map(|command| command.name)
        .collect();
    assert_eq!(names, ["compact", "review", "deploy"]);
}

#[test]
fn classifies_builtins_skills_and_plain_prompts() {
    let skills = skill_paths();
    assert_eq!(classify("/compact", &skills), Invocation::Compact);
    assert_eq!(classify("/review", &skills), Invocation::Review(""));
    assert_eq!(
        classify("/review  focus on errors\n", &skills),
        Invocation::Review("focus on errors")
    );
    assert_eq!(
        classify("/deploy now", &skills),
        Invocation::Skill {
            name: "deploy",
            path: "/skills/deploy/SKILL.md"
        }
    );
    for prompt in ["/unknown", "compact", " /compact", "/compacting", "", "/"] {
        assert_eq!(classify(prompt, &skills), Invocation::Plain, "{prompt:?}");
    }
}

#[test]
fn splits_the_leading_command_from_its_arguments() {
    assert_eq!(leading_command("/review\nmore"), Some(("review", "\nmore")));
    assert_eq!(leading_command("/plugin:skill"), Some(("plugin:skill", "")));
    assert_eq!(leading_command("//x"), None);
}

#[test]
fn reviews_uncommitted_changes_unless_instructions_are_given() {
    assert_eq!(review_target(""), json!({ "type": "uncommittedChanges" }));
    assert_eq!(
        review_target("check the parser"),
        json!({ "type": "custom", "instructions": "check the parser" })
    );
}

#[test]
fn mentions_skills_with_a_dollar_sign() {
    assert_eq!(skill_text("/deploy now"), "$deploy now");
    assert_eq!(skill_text("plain"), "plain");
}

#[test]
fn sends_markdown_only_prompts_unchanged() {
    for prompt in ["1.", "-", "#", "---", "```"] {
        assert_eq!(classify(prompt, &skill_paths()), Invocation::Plain);
        let input = user_input(&Invocation::Plain, prompt, &[]);
        assert_eq!(input, vec![json!({ "type": "text", "text": prompt })]);
    }
}
