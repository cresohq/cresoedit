use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use creso_core::config::ExtensionSettings;
use creso_extensions::addons::mcp_servers::{EnvSource, McpServerContribution};
use creso_extensions::addons::settings::{SettingContribution, StoredValues};
use serde_json::json;

use super::model::{
    Offered, PreparedServer, Secrets, chat_label, enabled_servers, fingerprint,
    fingerprint_with_builtin, launches,
};

fn server(id: &str, env: &[(&str, EnvSource)]) -> McpServerContribution {
    McpServerContribution {
        id: id.to_owned(),
        name: format!("Server {id}"),
        description: String::from("Tools."),
        command: None,
        args: vec![String::from("mcp")],
        env: env
            .iter()
            .map(|(name, source)| ((*name).to_owned(), source.clone()))
            .collect(),
    }
}

fn setting(source: &str) -> EnvSource {
    EnvSource::Setting {
        setting: source.to_owned(),
    }
}

#[test]
fn only_turned_on_servers_of_enabled_installed_extensions_are_used() {
    let notes = [server("notes", &[]), server("search", &[])];
    let stars = [server("stars", &[])];
    let mut stored = ExtensionSettings::default();
    assert!(
        enabled_servers(
            [Offered {
                extension: "a.notes",
                enabled: true,
                servers: &notes
            }],
            &stored
        )
        .is_empty(),
        "servers are off by default"
    );
    stored.set_mcp_enabled("a.notes", "search", true);
    stored.set_mcp_enabled("b.stars", "stars", true);
    // Uninstalled: its choice stays in the config but it is not offered any more.
    stored.set_mcp_enabled("c.gone", "old", true);
    let offered = [
        Offered {
            extension: "a.notes",
            enabled: true,
            servers: &notes,
        },
        Offered {
            extension: "b.stars",
            enabled: false,
            servers: &stars,
        },
    ];
    let enabled: Vec<_> = enabled_servers(offered, &stored)
        .into_iter()
        .map(|(extension, server)| (extension, server.id.as_str()))
        .collect();
    assert_eq!(enabled, [("a.notes", "search")]);
}

fn prepared(extension: &str, contribution: McpServerContribution) -> PreparedServer {
    let schema: Vec<SettingContribution> = serde_json::from_value(json!([
        { "id": "token", "title": "Token", "type": "secret" },
        { "id": "mode", "title": "Mode", "type": "string", "default": "read", "scope": "project" },
    ]))
    .unwrap_or_default();
    PreparedServer {
        extension: extension.to_owned(),
        server: contribution,
        version: String::from("1.0.0"),
        executable: Some(PathBuf::from("/cache/ext-1")),
        _keep_alive: None,
        schema: Arc::from(schema),
        global: StoredValues::new(),
        projects: BTreeMap::new(),
        secrets: Secrets::default(),
    }
}

#[test]
fn launches_resolve_settings_per_project_and_secrets() -> Result<(), Box<dyn std::error::Error>> {
    let contribution = server(
        "notes",
        &[("TOKEN", setting("token")), ("MODE", setting("mode"))],
    );
    let mut item = prepared("a.notes", contribution);
    item.secrets
        .0
        .insert(String::from("token"), String::from("s3cret"));
    item.projects.insert(
        String::from("/work"),
        std::iter::once((String::from("mode"), json!("write"))).collect(),
    );
    let servers = [item];

    let elsewhere = launches(&servers, "/other");
    let [attached] = elsewhere.as_slice() else {
        return Err("one server expected".into());
    };
    assert_eq!(attached.label, "Server notes");
    assert_eq!(attached.server.key, "notes_notes");
    assert_eq!(attached.server.command, "/cache/ext-1");
    assert_eq!(
        attached.server.env,
        [
            (String::from("MODE"), String::from("read")),
            (String::from("TOKEN"), String::from("s3cret")),
        ]
    );
    let work = launches(&servers, "/work");
    assert!(work.first().is_some_and(|attached| {
        attached
            .server
            .env
            .contains(&(String::from("MODE"), String::from("write")))
    }));
    assert_ne!(fingerprint(&elsewhere), fingerprint(&work));
    assert!(!format!("{servers:?}").contains("s3cret"));
    Ok(())
}

#[test]
fn keys_stay_unique_and_no_servers_means_no_fingerprint() {
    let servers = [
        prepared("a.notes", server("x", &[])),
        prepared("b.notes", server("x", &[])),
    ];
    let keys: Vec<_> = launches(&servers, "/p")
        .into_iter()
        .map(|attached| attached.server.key)
        .collect();
    assert_eq!(keys, ["notes_x", "notes_x_2"]);
    assert_eq!(fingerprint(&[]), 0);
    assert_ne!(fingerprint(&launches(&servers, "/p")), 0);
    assert_eq!(fingerprint_with_builtin(&[], false), 0);
    assert_ne!(fingerprint_with_builtin(&[], true), 0);
    assert_ne!(
        fingerprint_with_builtin(&launches(&servers, "/p"), false),
        fingerprint_with_builtin(&launches(&servers, "/p"), true)
    );
}

#[test]
fn chats_name_their_servers_and_say_when_they_changed() {
    let labels = [String::from("Notes"), String::from("Stars")];
    assert_eq!(chat_label(&[], false), None);
    assert_eq!(
        chat_label(&labels, false).as_deref(),
        Some("MCP: Notes, Stars")
    );
    assert!(
        chat_label(&labels, true)
            .is_some_and(|text| text.starts_with("MCP: Notes, Stars") && text.contains("changed"))
    );
    assert!(chat_label(&[], true).is_some_and(|text| text.contains("changed")));
}
