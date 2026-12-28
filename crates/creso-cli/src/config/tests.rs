use std::error::Error;
use std::fs;

use creso_agents::{ApiKey, CredentialStore, ProfilesFileSync, ProviderId};
use creso_core::ConfigFileSync;

use super::*;

type TestResult = Result<(), Box<dyn Error>>;

struct Home {
    folder: tempfile::TempDir,
    paths: SettingsPaths,
}

impl Home {
    fn new() -> Result<Self, Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let paths = SettingsPaths {
            agents: folder.path().join("agents.json"),
            config: folder.path().join("config.toml"),
            accounts: folder.path().join("agent-profiles"),
        };
        Ok(Self { folder, paths })
    }

    /// The output of a command, or its error.
    fn run(&self, line: &str) -> Result<String, String> {
        let command = args::parse(line.split_whitespace()).map_err(|err| err.to_string())?;
        let mut out = Vec::new();
        execute(command, &self.paths, &mut out).map_err(|err| err.to_string())?;
        String::from_utf8(out).map_err(|err| err.to_string())
    }

    fn refused(&self, line: &str) -> String {
        match self.run(line) {
            Ok(output) => format!("not refused: {output}"),
            Err(reason) => reason,
        }
    }

    fn agents(&self) -> Result<AgentProfilesConfig, Box<dyn Error>> {
        Ok(AgentProfilesConfig::load_checked(&self.paths.agents)?)
    }

    fn delegation(
        &self,
    ) -> Result<creso_core::agent_delegation::AgentDelegationSettings, Box<dyn Error>> {
        Ok(AppConfig::load_checked(&self.paths.config)?
            .config
            .agent_delegation)
    }
}

#[test]
fn showing_the_settings_writes_nothing() -> TestResult {
    let home = Home::new()?;
    let shown = home.run("")?;
    for part in [
        "agents.json  (not created yet)",
        "config.toml  (not created yet)",
        "Providers (* default):",
        "claude-default (Default)",
        "Delegation: off",
        "Check for updates automatically: on",
    ] {
        assert!(shown.contains(part), "{part} is missing in:\n{shown}");
    }
    for line in ["account", "provider list", "delegation list", "--help"] {
        home.run(line)?;
    }
    assert_eq!(fs::read_dir(home.folder.path())?.count(), 0);
    Ok(())
}

#[test]
fn accounts_are_added_picked_and_removed() -> TestResult {
    let home = Home::new()?;
    let added = home.run("account add claude Work")?;
    assert!(
        added.contains("cresocli config account login claude claude-work"),
        "{added}"
    );
    let active = |home: &Home| -> Result<Option<String>, Box<dyn Error>> {
        let config = home.agents()?;
        let active = config.active_profile(ProviderId::Claude);
        Ok(active.map(|profile| profile.id.clone()))
    };
    assert_eq!(active(&home)?.as_deref(), Some("claude-work"));
    assert!(
        home.run("account list claude")?
            .contains("* claude-work (Work)")
    );

    home.run("account use claude default")?;
    assert_eq!(active(&home)?.as_deref(), Some("claude-default"));
    let removed = home.run("account remove claude work")?;
    let folder = home.paths.accounts.join("claude").join("claude-work");
    assert!(removed.contains(&folder.display().to_string()), "{removed}");
    assert!(folder.is_dir(), "the sign-in is never deleted");
    assert!(home.agents()?.profile_by_id("claude-work").is_none());
    Ok(())
}

#[test]
fn unusable_accounts_are_refused() -> TestResult {
    let home = Home::new()?;
    home.run("account add codex Work")?;
    let before = fs::read_to_string(&home.paths.agents)?;
    for (line, reason) in [
        (
            "account add codex work",
            "already has the account codex-work",
        ),
        (
            "account add antigravity Work",
            "cresocli config account login antigravity",
        ),
        (
            "account remove codex default",
            "cannot delete a built-in profile",
        ),
        ("account remove codex other", "available: "),
        ("account use codex other", "available: "),
        ("account login codex other", "available: "),
    ] {
        let refused = home.refused(line);
        assert!(refused.contains(reason), "{line}: {refused}");
    }
    assert_eq!(fs::read_to_string(&home.paths.agents)?, before);
    Ok(())
}

#[test]
fn providers_and_defaults_change() -> TestResult {
    let home = Home::new()?;
    home.run("provider default claude")?;
    home.run("provider disable cursor")?;
    home.run("provider model claude opus")?;
    let config = home.agents()?;
    assert_eq!(config.default_provider, ProviderId::Claude);
    assert!(!config.is_provider_enabled(ProviderId::Cursor));
    assert_eq!(config.preferred_model(ProviderId::Claude), Some("opus"));

    assert!(
        home.refused("provider default cursor")
            .contains("provider enable cursor")
    );
    assert!(
        home.refused("provider disable claude")
            .contains("provider default")
    );
    home.run("provider enable cursor")?;
    home.run("provider model claude default")?;
    let config = home.agents()?;
    assert!(config.is_provider_enabled(ProviderId::Cursor));
    assert_eq!(config.preferred_model(ProviderId::Claude), None);
    Ok(())
}

#[test]
fn delegation_agents_are_added_changed_and_removed() -> TestResult {
    let home = Home::new()?;
    assert!(home.run("delegation on")?.contains("delegation add"));
    home.run("account add claude Work")?;
    home.run("delegation add claude --account work --model opus --role review")?;
    home.run("delegation add codex")?;
    let settings = home.delegation()?;
    assert!(settings.is_active());
    let first = settings.targets.first().ok_or("no agent")?;
    assert_eq!(first.profile.as_deref(), Some("claude-work"));
    assert_eq!(first.model.as_deref(), Some("opus"));
    assert_eq!(first.roles, ["review"]);

    home.run("delegation set claude --model sonnet --role fast --role docs --disable")?;
    creso_core::edit_agent_delegation(&home.paths.config, |settings| {
        for target in &mut settings.targets {
            target.effort = Some(creso_core::thinking::ThinkingLevel {
                option: String::from("effort"),
                value: String::from("high"),
            });
        }
        Ok::<_, creso_core::CoreError>(())
    })?;
    assert_eq!(
        home.run("delegation list")?.matches("effort high").count(),
        2
    );
    // An effort set in the app stays, except for another provider.
    home.run("delegation set 1 --model sonnet")?;
    home.run("delegation set 2 --provider claude --model haiku")?;
    let settings = home.delegation()?;
    let efforts: Vec<_> = settings
        .targets
        .iter()
        .map(|t| t.effort.is_some())
        .collect();
    assert_eq!(efforts, [true, false]);
    let first = settings.targets.first().ok_or("no agent")?;
    assert_eq!(first.model.as_deref(), Some("sonnet"));
    assert_eq!(first.roles, ["fast", "docs"]);
    assert!(!first.enabled);

    assert!(
        home.refused("delegation remove claude")
            .contains("use the number")
    );
    home.run("delegation remove 1")?;
    home.run("delegation off")?;
    let settings = home.delegation()?;
    assert!(!settings.enabled);
    let models: Vec<_> = settings
        .targets
        .iter()
        .map(|target| target.model.as_deref())
        .collect();
    assert_eq!(models, [Some("haiku")]);
    Ok(())
}

#[test]
fn unusable_delegation_agents_are_refused() -> TestResult {
    let home = Home::new()?;
    home.run("delegation add codex")?;
    let before = fs::read_to_string(&home.paths.config)?;
    for (line, reason) in [
        ("delegation add codex", "already allowed"),
        ("delegation add codex --account other", "available: "),
        (
            "delegation add claude --role boss",
            "available: fast, review",
        ),
        ("delegation set 2 --model x", "no allowed agent"),
        ("delegation set 0 --model x", "no allowed agent"),
        ("delegation remove grok", "no allowed agent"),
    ] {
        let refused = home.refused(line);
        assert!(refused.contains(reason), "{line}: {refused}");
    }
    assert_eq!(fs::read_to_string(&home.paths.config)?, before);
    Ok(())
}

#[test]
fn an_unreadable_file_is_named_and_left_alone() -> TestResult {
    let home = Home::new()?;
    fs::write(&home.paths.agents, "{ broken")?;
    fs::write(&home.paths.config, "broken = = 1")?;
    for (line, path) in [
        ("", &home.paths.agents),
        ("account add claude Work", &home.paths.agents),
        ("provider disable cursor", &home.paths.agents),
        ("delegation on", &home.paths.config),
    ] {
        let refused = home.refused(line);
        assert!(
            refused.contains(&path.display().to_string()),
            "{line}: {refused}"
        );
        assert!(refused.contains("not valid"), "{line}: {refused}");
    }
    assert_eq!(fs::read_to_string(&home.paths.agents)?, "{ broken");
    assert_eq!(fs::read_to_string(&home.paths.config)?, "broken = = 1");
    Ok(())
}

#[test]
fn an_open_app_and_the_commands_keep_each_others_changes() -> TestResult {
    let home = Home::new()?;
    home.run("provider default codex")?;
    home.run("delegation on")?;
    let (mut app_agents, mut agents) = ProfilesFileSync::load(home.paths.agents.clone());
    let mut config = AppConfig::load_checked(&home.paths.config)?.config;
    let mut app_config = ConfigFileSync::new(home.paths.config.clone(), &config, false);

    home.run("account add claude Work")?;
    home.run("delegation add claude")?;
    agents.set_provider_enabled(ProviderId::Cursor, false);
    config.soft_wrap = !config.soft_wrap;
    app_agents.write(&agents)?;
    app_config.write(&config)?;
    home.run("provider model codex gpt")?;

    let saved = home.agents()?;
    assert!(saved.profile_by_id("claude-work").is_some());
    assert!(!saved.is_provider_enabled(ProviderId::Cursor));
    assert_eq!(saved.preferred_model(ProviderId::Codex), Some("gpt"));
    assert_eq!(home.delegation()?.targets.len(), 1);
    let saved = AppConfig::load_checked(&home.paths.config)?.config;
    assert_eq!(saved.soft_wrap, config.soft_wrap);
    Ok(())
}

#[test]
fn entries_of_newer_versions_stay() -> TestResult {
    let home = Home::new()?;
    fs::write(&home.paths.agents, r#"{ "future_agents": [1] }"#)?;
    fs::write(&home.paths.config, "future_config = [1]\n")?;
    home.run("provider disable cursor")?;
    home.run("delegation on")?;
    assert!(fs::read_to_string(&home.paths.agents)?.contains("future_agents"));
    assert!(fs::read_to_string(&home.paths.config)?.contains("future_config"));
    Ok(())
}

#[test]
fn a_stored_api_key_is_never_shown() -> TestResult {
    let home = Home::new()?;
    let key = "sk-ant-very-secret";
    CredentialStore::new(home.folder.path()).store(ProviderId::Claude, &ApiKey::new(key)?)?;
    AgentProfilesConfig::edit_file(&home.paths.agents, |config| {
        config
            .set_profile_uses_api_key("claude-default", true)
            .map(drop)
    })?;
    for line in ["", "account list"] {
        let shown = home.run(line)?;
        assert!(shown.contains("API key"), "{shown}");
        assert!(!shown.contains(key));
    }
    Ok(())
}
