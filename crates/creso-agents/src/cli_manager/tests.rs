
use super::*;

#[test]
fn infers_install_methods_from_path() {
    assert_eq!(
        infer_install_method(Path::new("/opt/homebrew/bin/codex"), false),
        InstallMethod::Homebrew
    );
    assert_eq!(
        infer_install_method(
            Path::new("/Users/test/.npm-global/lib/node_modules/@openai/codex/bin/codex"),
            false
        ),
        InstallMethod::Npm
    );
    assert_eq!(
        infer_install_method(Path::new("/Users/test/.local/bin/agy"), false),
        InstallMethod::Standalone
    );
    assert_eq!(
        infer_install_method(Path::new("/custom/path/agy"), true),
        InstallMethod::Custom
    );
}

#[test]
fn parses_cursor_models_output() {
    let sample = "\
Available models
auto - Auto (default)
claude-4.5-sonnet - Claude 4.5 Sonnet (current)
gpt-5 - GPT-5
";
    let models = parse_models_table(sample);
    assert_eq!(models.len(), 3);
    assert_eq!(models.first().map(|m| m.id.as_str()), Some("auto"));
    assert_eq!(models.first().map(|m| m.is_default), Some(true));
    assert_eq!(
        models.get(1).map(|m| m.display_name.as_str()),
        Some("Claude 4.5 Sonnet")
    );
}

#[test]
fn chooses_expected_codex_update_commands() {
    let brew_status = CliStatus {
        provider: ProviderId::Codex,
        binary_path: Some(PathBuf::from("/opt/homebrew/bin/codex")),
        version: Some(String::from("0.1.0")),
        latest_version: None,
        update_available: None,
        install_method: Some(InstallMethod::Homebrew),
        healthy: true,
        detail: None,
    };
    assert_eq!(
        update_shell_command(ProviderId::Codex, Some(&brew_status)),
        "brew upgrade --cask codex"
    );

    let npm_status = CliStatus {
        install_method: Some(InstallMethod::Npm),
        ..brew_status.clone()
    };
    assert_eq!(
        update_shell_command(ProviderId::Codex, Some(&npm_status)),
        "npm update -g @openai/codex"
    );

    let standalone = CliStatus {
        binary_path: Some(PathBuf::from("/Users/test/.local/bin/codex")),
        install_method: Some(InstallMethod::Standalone),
        ..brew_status
    };
    assert_eq!(
        update_shell_command(ProviderId::Codex, Some(&standalone)),
        "'/Users/test/.local/bin/codex' update"
    );
}

#[test]
fn reads_claude_account_status() -> Result<(), String> {
    assert_eq!(
        parse_claude_account_hint(
            r#"{"loggedIn":true,"email":"dev@example.com","authMethod":"claude.ai"}"#,
        )?
        .as_deref(),
        Some("dev@example.com"),
    );
    assert_eq!(
        parse_claude_account_hint(r#"{"loggedIn":false,"authMethod":"none"}"#)?,
        None,
    );
    assert!(parse_claude_account_hint("CLI error").is_err());
    Ok(())
}

#[test]
fn cleans_account_hint_prefixes() {
    assert_eq!(
        parse_account_hint_line("✓ Logged in as user@example.com\n"),
        Some(String::from("user@example.com"))
    );
    assert_eq!(
        parse_account_hint_line("Signed in as Alice"),
        Some(String::from("Alice"))
    );
    assert_eq!(parse_account_hint_line("Not logged in"), None);
}

#[test]
fn parses_cursor_about_update_status() -> Result<(), Box<dyn std::error::Error>> {
    let sample = r#"{
            "cliVersion": "2026.11.22-e9042b2",
            "latestStatus": "update_available",
            "latestVersion": "2026.11.28-abcdef0"
        }"#;
    let about: CursorAboutJson = serde_json::from_str(sample)?;
    assert_eq!(about.latest_status.as_deref(), Some("update_available"));
    assert_eq!(about.latest_version.as_deref(), Some("2026.11.28-abcdef0"));
    Ok(())
}
