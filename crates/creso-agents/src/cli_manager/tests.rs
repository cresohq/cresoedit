use super::*;

#[cfg(unix)]
mod login;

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
    assert_eq!(
        infer_install_method(
            Path::new(
                "/opt/homebrew/Cellar/qwen-code/0.29.4/libexec/lib/node_modules/@qwen-code/qwen-code/cli.js"
            ),
            false
        ),
        InstallMethod::Homebrew
    );
    assert_eq!(
        infer_install_method(
            Path::new("/opt/homebrew/lib/node_modules/@github/copilot/index.js"),
            false
        ),
        InstallMethod::Npm
    );
}

#[test]
fn terminal_sign_in_names_the_profile_directory() {
    let hint = ProviderId::Qwen.terminal_login_hint().unwrap_or_default();
    assert_eq!(terminal_login_message(ProviderId::Qwen, &[]), hint);
    let env = [(
        String::from("QWEN_HOME"),
        String::from("/Users/test/profiles/qwen work"),
    )];
    assert_eq!(
        terminal_login_message(ProviderId::Qwen, &env),
        format!(
            "{hint} For this account, start it with QWEN_HOME='/Users/test/profiles/qwen work' in front."
        )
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
