use creso_agents::ProviderId;

use super::{ArgError, ChatOptions, CliAction, parse_args};

#[test]
fn help_and_version_short_circuit_immediately() {
    assert_eq!(parse_args(["--help"]), Ok(CliAction::Help));
    assert_eq!(parse_args(["-h"]), Ok(CliAction::Help));
    assert_eq!(parse_args(["--version"]), Ok(CliAction::Version));
    assert_eq!(parse_args(["-V"]), Ok(CliAction::Version));
    assert_eq!(
        parse_args(["--help", "--not-a-real-flag"]),
        Ok(CliAction::Help)
    );
    assert_eq!(
        parse_args(["-V", "--provider", "invalid"]),
        Ok(CliAction::Version)
    );
}

#[test]
fn list_providers_flag_is_parsed() {
    assert_eq!(
        parse_args(["--list-providers"]),
        Ok(CliAction::ListProviders)
    );
}

#[test]
fn chat_options_support_space_and_equals_forms() {
    assert_eq!(
        parse_args([
            "--provider",
            "codex",
            "--profile",
            "work",
            "--model",
            "gpt-5.4",
        ]),
        Ok(CliAction::Chat(ChatOptions {
            provider: Some(ProviderId::Codex),
            profile: Some(String::from("work")),
            model: Some(String::from("gpt-5.4")),
            plain: false,
            skip_permissions: false,
            delegate: false,
        }))
    );
    assert_eq!(
        parse_args([
            "--provider=claude-code",
            "--profile=personal",
            "--model=sonnet",
            "--plain",
            "--dangerously-skip-permissions",
            "--delegate",
        ]),
        Ok(CliAction::Chat(ChatOptions {
            provider: Some(ProviderId::Claude),
            profile: Some(String::from("personal")),
            model: Some(String::from("sonnet")),
            plain: true,
            skip_permissions: true,
            delegate: true,
        }))
    );
}

#[test]
fn invalid_flags_and_values_return_errors() {
    assert_eq!(
        parse_args(["--skip-permissions"]),
        Err(ArgError::UnknownFlag(String::from("--skip-permissions")))
    );
    assert_eq!(
        parse_args(["--provider"]),
        Err(ArgError::MissingValue("--provider"))
    );
    assert_eq!(
        parse_args(["--profile"]),
        Err(ArgError::MissingValue("--profile"))
    );
    assert_eq!(
        parse_args(["--model"]),
        Err(ArgError::MissingValue("--model"))
    );
    assert_eq!(
        parse_args(["--provider", "nope"]),
        Err(ArgError::UnknownProvider(String::from("nope")))
    );
    assert_eq!(
        parse_args(["hello"]),
        Err(ArgError::UnexpectedArgument(String::from("hello")))
    );
}

#[test]
fn no_args_starts_chat_with_defaults() {
    let empty: [&str; 0] = [];
    assert_eq!(
        parse_args(empty),
        Ok(CliAction::Chat(ChatOptions::default()))
    );
}

#[test]
fn update_is_a_command_of_its_own() {
    assert_eq!(parse_args(["update"]), Ok(CliAction::Update));
    assert_eq!(parse_args(["update", "--help"]), Ok(CliAction::Help));
    assert_eq!(
        parse_args(["update", "now"]),
        Err(ArgError::UnexpectedArgument(String::from("now")))
    );
    assert_eq!(
        parse_args(["update", "--force"]),
        Err(ArgError::UnknownFlag(String::from("--force")))
    );
    assert_eq!(
        parse_args(["--provider", "codex", "update"]),
        Err(ArgError::UnexpectedArgument(String::from("update")))
    );
}
