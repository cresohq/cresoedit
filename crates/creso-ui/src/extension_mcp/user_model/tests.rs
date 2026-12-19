use creso_agents::McpServer;
use creso_core::user_mcp::{UserMcpEnv, UserMcpServer};

use super::super::model::{Attached, Secrets, fingerprint};
use super::{PreparedUserServer, combine, user_launches};

fn prepared(key: &str, project: Option<&str>) -> PreparedUserServer {
    PreparedUserServer {
        server: UserMcpServer {
            key: key.to_owned(),
            command: String::from("npx"),
            args: vec![String::from("server-postgres")],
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
            project: project.map(str::to_owned),
        },
        projects: project
            .map_or_default(|folder| vec![folder.to_owned(), format!("/private{folder}")]),
        secrets: Secrets(
            std::iter::once((String::from("PGPASSWORD"), String::from("s3cret"))).collect(),
        ),
    }
}

fn extension(key: &str) -> Attached {
    Attached {
        label: format!("Extension {key}"),
        identity: String::from("a.notes@1.0.0"),
        server: McpServer {
            key: key.to_owned(),
            command: String::from("/cache/ext-1"),
            args: Vec::new(),
            env: Vec::new(),
            tool_timeout_secs: None,
        },
    }
}

#[test]
fn project_servers_reach_only_chats_of_their_project() {
    let servers = [
        prepared("global", None),
        prepared("app_db", Some("/work/app")),
    ];
    let keys = |project: &str| -> Vec<String> {
        user_launches(&servers, project)
            .into_iter()
            .map(|item| item.server.key)
            .collect()
    };
    assert_eq!(keys("/other"), ["global"]);
    assert_eq!(keys("/work/app"), ["global", "app_db"]);
    // Sessions use the canonical folder.
    assert_eq!(keys("/private/work/app"), ["global", "app_db"]);
}

#[test]
fn secrets_join_the_environment_and_missing_ones_are_left_out() {
    let mut server = prepared("pg", None);
    let launched = user_launches(std::slice::from_ref(&server), "/p");
    let env = launched.first().map(|item| item.server.env.clone());
    assert_eq!(
        env,
        Some(vec![
            (String::from("PGHOST"), String::from("localhost")),
            (String::from("PGPASSWORD"), String::from("s3cret")),
        ])
    );
    // Neither the label nor `Debug` shows the secret.
    let item = launched
        .first()
        .map(|item| format!("{} {:?}", item.label, item.server));
    assert!(item.is_some_and(|text| !text.contains("s3cret")));
    assert!(!format!("{:?}", server.secrets).contains("s3cret"));

    let before = fingerprint(&launched);
    server.secrets = Secrets::default();
    let without = user_launches(std::slice::from_ref(&server), "/p");
    assert_eq!(without.first().map(|item| item.server.env.len()), Some(1));
    assert_ne!(
        fingerprint(&without),
        before,
        "a changed secret changes the set"
    );
}

#[test]
fn a_user_server_replaces_an_extension_server_of_the_same_name() {
    let user = user_launches(&[prepared("notes_search", None)], "/p");
    let combined = combine(
        vec![extension("notes_search"), extension("stars_list")],
        user,
    );
    let keys: Vec<(&str, &str)> = combined
        .iter()
        .map(|item| (item.server.key.as_str(), item.server.command.as_str()))
        .collect();
    assert_eq!(
        keys,
        [("stars_list", "/cache/ext-1"), ("notes_search", "npx")]
    );
    assert_eq!(combine(vec![extension("a")], Vec::new()).len(), 1);
}
