use std::error::Error;
use std::fs;
use std::path::PathBuf;

use super::*;
use crate::thinking::ThinkingLevel;
use crate::{ConfigFileSync, WriteOutcome};

type TestResult = Result<(), Box<dyn Error>>;

fn file(text: &str) -> Result<(tempfile::TempDir, PathBuf), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("config.toml");
    fs::write(&path, text)?;
    Ok((dir, path))
}

fn edit(
    path: &Path,
    change: impl FnOnce(&mut AgentDelegationSettings),
) -> Result<AgentDelegationSettings, CoreError> {
    edit_agent_delegation(path, |settings| {
        change(settings);
        Ok(settings.clone())
    })
}

#[test]
fn a_new_file_gets_only_the_delegation_settings() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("cresoedit/config.toml");
    let expected = edit(&path, |settings| {
        settings.enabled = true;
        settings.add_target(DelegationTarget::new("codex", None));
    })?;
    let loaded = AppConfig::load_checked(&path)?;
    assert_eq!(loaded.notice, None);
    assert_eq!(loaded.config.agent_delegation, expected);
    assert_eq!(
        loaded.config,
        AppConfig {
            agent_delegation: expected,
            ..AppConfig::default()
        }
    );
    Ok(())
}

const NEWER: &str = r#"# my settings
theme_id = "creso-paper" # bright
from_the_future = { a = 1 }

[agent_delegation]
enabled = false # for now
speed = "ludicrous"
targets = [
    { provider = "claude", model = "opus", roles = ["review"], mood = "high" },
    { provider = "codex", budget = 5 },
    { provider = 7, shape = "unknown" },
]
"#;

#[test]
fn comments_and_entries_of_newer_versions_stay() -> TestResult {
    let (_dir, path) = file(NEWER)?;
    edit(&path, |settings| {
        settings.enabled = true;
        if let Some(target) = settings.targets.first_mut() {
            target.model = Some("sonnet".into());
        }
    })?;
    let text = fs::read_to_string(&path)?;
    for kept in [
        "# my settings\ntheme_id = \"creso-paper\" # bright\nfrom_the_future = { a = 1 }",
        "enabled = true # for now",
        "speed = \"ludicrous\"",
        "mood = \"high\"",
        "budget = 5",
        "shape = \"unknown\"",
    ] {
        assert!(text.contains(kept), "{kept} is missing in:\n{text}");
    }
    let targets = AppConfig::load_checked(&path)?
        .config
        .agent_delegation
        .targets;
    let names: Vec<_> = targets
        .iter()
        .map(|target| (target.provider.as_str(), target.model.as_deref()))
        .collect();
    assert_eq!(names, [("claude", Some("sonnet")), ("codex", None)]);

    edit(&path, |settings| {
        settings.targets.remove(0);
    })?;
    let text = fs::read_to_string(&path)?;
    assert!(!text.contains("mood"), "{text}");
    assert!(text.contains("budget = 5") && text.contains("shape = \"unknown\""));
    Ok(())
}

#[test]
fn entries_this_version_does_not_list_stay_until_their_agent_is_removed() -> TestResult {
    let (_dir, path) = file(
        r#"[agent_delegation]
targets = [
    { provider = "claude", mood = "low" },
    { provider = "claude", mood = "high" },
    "a name",
]
"#,
    )?;
    edit(&path, |settings| {
        settings.add_target(DelegationTarget::new("codex", None));
    })?;
    let text = fs::read_to_string(&path)?;
    for kept in ["\"low\"", "\"high\"", "\"a name\"", "\"codex\""] {
        assert!(text.contains(kept), "{kept} is missing in:\n{text}");
    }
    edit(&path, |settings| {
        settings.targets.retain(|target| target.provider == "codex");
    })?;
    let text = fs::read_to_string(&path)?;
    assert!(!text.contains("claude"), "{text}");
    assert!(text.contains("\"codex\"") && text.contains("\"a name\""));
    Ok(())
}

#[test]
fn agents_that_differ_only_in_effort_are_edited_apart() -> TestResult {
    let (_dir, path) = file(
        r#"[agent_delegation]
targets = [
    { provider = "claude", mood = "a", effort = { option = "effort", value = "low" } },
    { provider = "claude", mood = "b", effort = { option = "effort", value = "high" } },
]
"#,
    )?;
    let expected = edit(&path, |settings| {
        for target in &mut settings.targets {
            target.toggle_role("fast");
        }
        settings.targets.remove(0);
    })?;
    let read = AppConfig::load_checked(&path)?.config.agent_delegation;
    assert_eq!(read, expected);
    assert_eq!(
        read.targets
            .first()
            .and_then(|target| target.effort.as_ref()),
        Some(&ThinkingLevel {
            option: "effort".into(),
            value: "high".into(),
        })
    );
    let text = fs::read_to_string(&path)?;
    assert!(
        text.contains("mood = \"b\"") && !text.contains("mood = \"a\""),
        "{text}"
    );
    Ok(())
}

#[test]
fn a_list_of_another_kind_is_not_replaced() -> TestResult {
    let text = "[agent_delegation]\ntargets = \"all\"\n";
    let (_dir, path) = file(text)?;
    assert!(
        edit(&path, |settings| {
            settings.add_target(DelegationTarget::new("codex", None));
        })
        .is_err()
    );
    assert_eq!(fs::read_to_string(&path)?, text);
    Ok(())
}

#[test]
fn targets_written_as_sections_are_understood() -> TestResult {
    let (_dir, path) = file(
        "[[agent_delegation.targets]]\nprovider = \"claude\"\nnew = 1\n\n[git]\nother = true\n",
    )?;
    edit(&path, |settings| {
        settings.add_target(DelegationTarget::new("codex", Some("codex-work")));
    })?;
    let text = fs::read_to_string(&path)?;
    assert!(
        text.contains("new = 1") && text.contains("other = true"),
        "{text}"
    );
    let targets = AppConfig::load_checked(&path)?
        .config
        .agent_delegation
        .targets;
    assert_eq!(targets.len(), 2);
    Ok(())
}

#[test]
fn an_unusable_file_or_a_refused_change_leaves_the_file_alone() -> TestResult {
    for text in ["enabled = = 1", "schema_version = 99\n"] {
        let (_dir, path) = file(text)?;
        assert!(edit(&path, |settings| settings.enabled = true).is_err());
        assert_eq!(fs::read_to_string(&path)?, text);
    }
    let (_dir, path) = file(NEWER)?;
    let refused: Result<(), CoreError> = edit_agent_delegation(&path, |settings| {
        settings.enabled = true;
        Err(invalid(&"no"))
    });
    assert!(refused.is_err());
    edit(&path, |_| {})?;
    assert_eq!(fs::read_to_string(&path)?, NEWER);
    Ok(())
}

#[test]
fn a_running_app_and_the_terminal_keep_each_others_changes() -> TestResult {
    let (_dir, path) = file("font_size = 14.0\n")?;
    let loaded = AppConfig::load_checked(&path)?.config;
    let mut app = ConfigFileSync::new(path.clone(), &loaded, false);
    edit(&path, |settings| settings.enabled = true)?;
    let ours = AppConfig {
        font_size: 18.0,
        ..loaded
    };
    assert!(matches!(app.write(&ours)?, WriteOutcome::Merged(_)));
    let both = AppConfig::load_checked(&path)?.config;
    assert!(both.agent_delegation.enabled);
    assert!((both.font_size - 18.0).abs() < f32::EPSILON);
    Ok(())
}
