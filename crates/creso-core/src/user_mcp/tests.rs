use std::error::Error;

use super::{
    UserMcpEnv, UserMcpError, UserMcpSecrets, UserMcpServer, usable, valid_key, validate_save,
};
use crate::AppConfig;

fn server(key: &str) -> UserMcpServer {
    UserMcpServer {
        key: key.to_owned(),
        command: String::from("npx"),
        args: vec![
            String::from("-y"),
            String::from("@modelcontextprotocol/server-postgres"),
        ],
        env: vec![
            UserMcpEnv {
                name: String::from("PGHOST"),
                value: String::from("localhost"),
                secret: false,
            },
            UserMcpEnv {
                name: String::from("PGPASSWORD"),
                value: String::new(),
                secret: true,
            },
        ],
        enabled: true,
        project: None,
    }
}

#[test]
fn keys_are_lowercase_words_and_cresoedit_is_reserved() {
    assert!(valid_key("postgres") && valid_key("pg_2"));
    for key in ["", "Postgres", "2pg", "pg-db", "pg db", &"a".repeat(33)] {
        assert!(!valid_key(key), "{key}");
        assert_eq!(server(key).validate(), Err(UserMcpError::InvalidKey));
    }
    assert_eq!(
        server("cresoedit").validate(),
        Err(UserMcpError::ReservedKey(String::from("cresoedit")))
    );
}

#[test]
fn commands_are_absolute_paths_or_plain_names() {
    let with = |command: &str| UserMcpServer {
        command: command.to_owned(),
        ..server("pg")
    };
    assert_eq!(with("npx").validate(), Ok(()));
    let absolute = if cfg!(windows) {
        r"C:\Users\ada\My Tools\mcp.exe"
    } else {
        "/Users/ada/My Tools/mcp"
    };
    assert_eq!(with(absolute).validate(), Ok(()));
    for command in ["", "bin/mcp", "npx -y", " npx", "a\nb"] {
        assert_eq!(
            with(command).validate(),
            Err(UserMcpError::InvalidCommand),
            "{command}"
        );
    }
}

#[test]
fn environment_names_values_and_secrets_are_checked() {
    let mut bad = server("pg");
    bad.env.push(UserMcpEnv {
        name: String::from("pghost"),
        value: String::new(),
        secret: false,
    });
    assert!(matches!(
        bad.validate(),
        Err(UserMcpError::InvalidEnvName(_))
    ));

    let mut twice = server("pg");
    twice
        .env
        .push(twice.env.first().cloned().unwrap_or_else(|| UserMcpEnv {
            name: String::new(),
            value: String::new(),
            secret: false,
        }));
    assert_eq!(
        twice.validate(),
        Err(UserMcpError::DuplicateEnv(String::from("PGHOST")))
    );

    let mut stored_secret = server("pg");
    if let Some(variable) = stored_secret.env.last_mut() {
        variable.value = String::from("leaked");
    }
    assert_eq!(
        stored_secret.validate(),
        Err(UserMcpError::InvalidEnvValue(String::from("PGPASSWORD")))
    );

    let mut multiline = server("pg");
    multiline.args.push(String::from("a\nb"));
    assert_eq!(multiline.validate(), Err(UserMcpError::InvalidArgs));
}

#[test]
fn saving_rejects_a_key_another_server_uses() {
    let servers = [server("pg"), server("files")];
    assert_eq!(
        validate_save(&servers, None, &server("pg")),
        Err(UserMcpError::DuplicateKey(String::from("pg")))
    );
    assert_eq!(
        validate_save(&servers, Some("files"), &server("pg")),
        Err(UserMcpError::DuplicateKey(String::from("pg")))
    );
    // Editing a server keeps its own key, and renaming to a free key works.
    assert_eq!(validate_save(&servers, Some("pg"), &server("pg")), Ok(()));
    assert_eq!(validate_save(&servers, Some("pg"), &server("db")), Ok(()));
    let full: Vec<_> = (0..32).map(|i| server(&format!("s{i}"))).collect();
    assert_eq!(
        validate_save(&full, None, &server("one_more")),
        Err(UserMcpError::TooManyServers)
    );
}

#[test]
fn usable_skips_disabled_invalid_and_repeated_servers() {
    let mut off = server("off");
    off.enabled = false;
    let servers = [server("pg"), off, server("Bad"), server("pg")];
    let keys: Vec<_> = usable(&servers).into_iter().map(|s| s.key).collect();
    assert_eq!(keys, ["pg"]);
}

#[test]
fn servers_survive_a_config_save_without_secret_values() -> Result<(), Box<dyn Error>> {
    let mut config = AppConfig::default();
    assert!(!config.render_toml()?.contains("user_mcp_servers"));
    let mut limited = server("files");
    limited.project = Some(String::from("/Users/ada/app"));
    limited.enabled = false;
    config.user_mcp_servers = vec![server("pg"), limited];
    let text = config.render_toml()?;
    let share = text.split("# don't share").next().unwrap_or_default();
    assert!(
        !share.contains("user_mcp_servers"),
        "commands and paths are local"
    );
    let loaded: AppConfig = toml::from_str(&text)?;
    assert_eq!(loaded.user_mcp_servers, config.user_mcp_servers);
    // `enabled` defaults to on for entries written by hand.
    let manual: AppConfig =
        toml::from_str("[[user_mcp_servers]]\nkey = \"pg\"\ncommand = \"npx\"\n")?;
    assert!(manual.user_mcp_servers.first().is_some_and(|s| s.enabled));
    Ok(())
}

#[test]
fn secrets_are_stored_per_server_and_removed_with_it() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let store = UserMcpSecrets::new(dir.path());
    assert_eq!(store.read("pg", "PGPASSWORD")?, None);
    store.store("pg", "PGPASSWORD", "s3cret")?;
    assert_eq!(store.read("pg", "PGPASSWORD")?.as_deref(), Some("s3cret"));
    assert!(dir.path().join("mcp-credentials/pg/PGPASSWORD").is_file());
    assert!(store.store("pg", "PGPASSWORD", "a\nb").is_err());
    assert!(store.store("../x", "PGPASSWORD", "v").is_err());
    assert!(store.store("pg", "../X", "v").is_err());
    store.clear("pg", "PGPASSWORD")?;
    assert_eq!(store.read("pg", "PGPASSWORD")?, None);
    store.store("pg", "PGPASSWORD", "s3cret")?;
    store.remove_server("pg")?;
    store.remove_server("pg")?;
    assert_eq!(store.read("pg", "PGPASSWORD")?, None);
    Ok(())
}
