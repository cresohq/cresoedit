use super::*;

#[cfg(unix)]
mod login;
#[cfg(unix)]
mod streaming;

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
    assert_eq!(
        infer_install_method(Path::new("/usr/bin/agy"), false),
        InstallMethod::SystemPackage
    );
    assert_eq!(
        infer_install_method(Path::new("/usr/lib/claude-code/claude"), false),
        InstallMethod::SystemPackage
    );
    assert_eq!(
        infer_install_method(Path::new("/nix/store/abc123-agy/bin/agy"), false),
        InstallMethod::SystemPackage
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
        if cfg!(windows) {
            format!(
                "{hint} For this account, first run $env:QWEN_HOME = '/Users/test/profiles/qwen work' in that PowerShell window."
            )
        } else {
            format!(
                "{hint} For this account, start it with QWEN_HOME='/Users/test/profiles/qwen work' in front."
            )
        }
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

#[cfg(unix)]
#[test]
fn probes_claude_account_via_adapter_or_direct_claude_cli() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let adapter = dir.path().join("claude-agent-acp");
    crate::test_support::write_script(
        &adapter,
        r#"#!/bin/sh
[ "$1" = "--cli" ] && [ "$2" = "auth" ] && [ "$3" = "status" ] || exit 2
printf '%s\n' '{"loggedIn":true,"email":"adapter@example.com"}'
"#,
    )?;
    let direct = dir.path().join("claude");
    crate::test_support::write_script(
        &direct,
        r#"#!/bin/sh
[ "$1" = "auth" ] && [ "$2" = "status" ] || exit 2
printf '%s\n' '{"loggedIn":true,"email":"direct@example.com"}'
"#,
    )?;
    let profile = AccountProfile {
        id: String::from("claude-default"),
        provider: ProviderId::Claude,
        label: String::from("Default"),
        config_dir: None,
        account_hint: None,
        is_default: true,
        use_api_key: false,
        ollama: None,
        custom_server: None,
    };
    assert_eq!(
        probe_account_hint(ProviderId::Claude, &adapter, &profile, dir.path())?.as_deref(),
        Some("adapter@example.com")
    );
    assert_eq!(
        probe_account_hint(ProviderId::Claude, &direct, &profile, dir.path())?.as_deref(),
        Some("direct@example.com")
    );
    let api_key = AccountProfile {
        use_api_key: true,
        ollama: None,
        custom_server: None,
        ..profile
    };
    assert_eq!(
        probe_account_hint(ProviderId::Claude, &direct, &api_key, dir.path())?.as_deref(),
        Some(crate::API_KEY_ACCOUNT_LABEL)
    );
    Ok(())
}

#[test]
fn cli_manager_commands_strip_appimage_vars() {
    use std::collections::HashMap;
    use std::ffi::OsStr;

    let overrides = [(String::from("CRESO_CLI_KEEP"), String::from("1"))];
    for cmd in [
        build_cli_command(Path::new("/bin/sh"), &["-c", "echo ok"], false, &overrides),
        build_cli_command(Path::new("claude"), &["--version"], false, &overrides),
    ] {
        let envs: HashMap<_, _> = cmd.get_envs().collect();
        for var in creso_core::child_env::APPIMAGE_VARS {
            assert_eq!(
                envs.get(OsStr::new(var)),
                Some(&None),
                "{var} must be removed from CLI manager subprocess env"
            );
        }
        assert_eq!(
            envs.get(OsStr::new("CRESO_CLI_KEEP")),
            Some(&Some(OsStr::new("1")))
        );
    }
}

#[test]
fn a_task_that_does_not_start_ends_with_the_reason() -> Result<(), Box<dyn std::error::Error>> {
    let (tx, rx) = async_channel::unbounded();
    let err = std::io::Error::other("no threads left");
    super::task_runner::report_not_started(ProviderId::Claude, "Could not install", &err, &tx);
    let CliTaskEvent::Finished {
        success, message, ..
    } = rx.try_recv()?
    else {
        return Err("expected the end of the task".into());
    };
    assert!(!success);
    assert_eq!(message, "Could not install: no threads left");
    Ok(())
}

#[test]
fn a_terminal_sign_in_uses_the_account_and_explains_clis_without_a_command()
-> Result<(), Box<dyn std::error::Error>> {
    let accounts = tempfile::tempdir()?;
    let mut config = AgentProfilesConfig::default();
    let work = config.add_isolated_profile(ProviderId::Codex, "Work", accounts.path())?;
    let login = terminal_login(ProviderId::Codex, Path::new("codex"), Some(&work));
    assert_eq!(login.hint, None);
    let command = login.commands.first();
    let args: Vec<_> = command.into_iter().flat_map(Command::get_args).collect();
    assert_eq!(args, ["login"]);
    assert!(
        command
            .into_iter()
            .flat_map(Command::get_envs)
            .any(|(name, value)| name == "CODEX_HOME"
                && value.is_some_and(|dir| Path::new(dir).starts_with(accounts.path())))
    );

    // Grok falls back to a second way; Pi and Qwen only open, with a word on what to do.
    let commands = |provider| {
        terminal_login(provider, Path::new("cli"), None)
            .commands
            .len()
    };
    assert_eq!(commands(ProviderId::Grok), 2);
    for provider in [ProviderId::Pi, ProviderId::Qwen] {
        let login = terminal_login(provider, Path::new("cli"), None);
        assert!(login.hint.is_some());
        assert!(
            login
                .commands
                .iter()
                .all(|command| command.get_args().count() == 0)
        );
    }
    Ok(())
}
