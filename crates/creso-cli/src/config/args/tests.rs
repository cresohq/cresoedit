use super::*;

fn parsed(line: &str) -> Result<ConfigCommand, ArgError> {
    parse(line.split_whitespace())
}

#[test]
fn every_command_is_understood() {
    use ProviderId::{Claude, Codex};
    let work = || String::from("work");
    let cases = [
        ("", ConfigCommand::Show),
        ("--help", ConfigCommand::Help),
        ("account add --help", ConfigCommand::Help),
        (
            "account",
            ConfigCommand::Account(AccountCommand::List(None)),
        ),
        (
            "account list codex",
            ConfigCommand::Account(AccountCommand::List(Some(Codex))),
        ),
        (
            "account add claude work",
            ConfigCommand::Account(AccountCommand::Add {
                provider: Claude,
                name: work(),
            }),
        ),
        (
            "account remove claude work",
            ConfigCommand::Account(AccountCommand::Remove {
                provider: Claude,
                account: work(),
            }),
        ),
        (
            "account use claude work",
            ConfigCommand::Account(AccountCommand::Use {
                provider: Claude,
                account: work(),
            }),
        ),
        (
            "account login claude",
            ConfigCommand::Account(AccountCommand::Login {
                provider: Claude,
                account: None,
            }),
        ),
        ("provider", ConfigCommand::Provider(ProviderCommand::List)),
        (
            "provider disable codex",
            ConfigCommand::Provider(ProviderCommand::Disable(Codex)),
        ),
        (
            "provider default codex",
            ConfigCommand::Provider(ProviderCommand::Default(Codex)),
        ),
        (
            "provider model codex gpt",
            ConfigCommand::Provider(ProviderCommand::Model(Codex, Some("gpt".into()))),
        ),
        (
            "provider model codex default",
            ConfigCommand::Provider(ProviderCommand::Model(Codex, None)),
        ),
        (
            "delegation on",
            ConfigCommand::Delegation(DelegationCommand::Enable(true)),
        ),
        (
            "delegation add claude --account=work --model opus --role review --role fast",
            ConfigCommand::Delegation(DelegationCommand::Add(
                Claude,
                AgentOptions {
                    account: Some(Pick::Named(work())),
                    model: Some(Pick::Named("opus".into())),
                    roles: Some(vec!["review".into(), "fast".into()]),
                    ..AgentOptions::default()
                },
            )),
        ),
        (
            "delegation set 2 --provider codex --account active --model default --no-roles --disable",
            ConfigCommand::Delegation(DelegationCommand::Set(
                "2".into(),
                AgentOptions {
                    provider: Some(Codex),
                    account: Some(Pick::Automatic),
                    model: Some(Pick::Automatic),
                    roles: Some(Vec::new()),
                    enabled: Some(false),
                },
            )),
        ),
        (
            "delegation remove claude",
            ConfigCommand::Delegation(DelegationCommand::Remove("claude".into())),
        ),
    ];
    for (line, command) in cases {
        assert_eq!(parsed(line), Ok(command), "{line}");
    }
}

#[test]
fn wrong_commands_are_refused() {
    let unknown = |word: &str| Err(ArgError::UnknownCommand(word.into()));
    assert_eq!(parsed("acount"), unknown("acount"));
    assert_eq!(parsed("account rename"), unknown("rename"));
    assert_eq!(
        parsed("provider enable nova"),
        Err(ArgError::UnknownProvider("nova".into()))
    );
    assert_eq!(
        parsed("provider default claude codex"),
        Err(ArgError::UnexpectedArgument("codex".into()))
    );
    for line in [
        "account add claude",
        "provider model claude",
        "delegation add",
        "delegation add claude --model",
        "delegation set 1",
    ] {
        assert!(
            matches!(parsed(line), Err(ArgError::MissingValue(_))),
            "{line}"
        );
    }
    for line in [
        "--json",
        "account add claude --work",
        "delegation add claude --disable",
        "delegation set 1 --no-roles=1",
    ] {
        assert!(
            matches!(parsed(line), Err(ArgError::UnknownFlag(_))),
            "{line}"
        );
    }
}
