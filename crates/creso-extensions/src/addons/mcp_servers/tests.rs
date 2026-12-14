use std::path::Path;

use creso_extension_api::settings::Settings;
use serde_json::{Value, json};

use super::super::host_platform;
use super::super::package::parse_manifest;
use super::{EnvSource, McpServerContribution, server_key};

const BASE: &str = r#"id = "example.notes"
name = "Notes"
description = "Notes for agents."
kind = "extension"
version = "1.0.0"
api_version = 1
platform = "PLATFORM"

[[settings]]
id = "token"
title = "API token"
type = "secret"

[[settings]]
id = "port"
title = "Port"
type = "number"
default = 41184
"#;

fn manifest(servers: &str) -> String {
    format!(
        "{}\n{servers}\n",
        BASE.replace("PLATFORM", &host_platform())
    )
}

fn error(servers: &str) -> String {
    parse_manifest(&manifest(servers)).map_or_else(|error| error.to_string(), |_| String::new())
}

const SERVER: &str = r#"[[mcp_servers]]
id = "notes"
name = "Notes"
description = "Search your notes."
args = ["mcp"]
env = { NOTES_TOKEN = { setting = "token" }, NOTES_PORT = { setting = "port" }, NOTES_MODE = "read" }
"#;

#[test]
fn a_server_alone_is_a_valid_contribution() -> Result<(), Box<dyn std::error::Error>> {
    let parsed = parse_manifest(&manifest(SERVER))?;
    let [server] = parsed.mcp_servers.as_slice() else {
        return Err("expected one server".into());
    };
    assert_eq!(server.id, "notes");
    assert_eq!(
        server.env.get("NOTES_TOKEN"),
        Some(&EnvSource::Setting {
            setting: String::from("token")
        })
    );
    assert!(server.uses_settings());
    Ok(())
}

#[test]
fn invalid_servers_are_rejected_with_the_field() {
    let cases = [
        ("id = \"Bad\"\nname = \"N\"\ndescription = \"D\"", "ids use"),
        ("id = \"a\"\nname = \"\"\ndescription = \"D\"", "the name"),
        (
            "id = \"a\"\nname = \"N\"\ndescription = \" \"",
            "the description",
        ),
        (
            "id = \"a\"\nname = \"N\"\ndescription = \"D\"\ncommand = \"/usr/bin/npx\"",
            "program name",
        ),
        (
            "id = \"a\"\nname = \"N\"\ndescription = \"D\"\ncommand = \"npx -y\"",
            "program name",
        ),
        (
            "id = \"a\"\nname = \"N\"\ndescription = \"D\"\nenv = { lower = \"x\" }",
            "variable names",
        ),
        (
            "id = \"a\"\nname = \"N\"\ndescription = \"D\"\nenv = { X = { setting = \"missing\" } }",
            "does not declare",
        ),
        (
            "id = \"a\"\nname = \"N\"\ndescription = \"D\"\nargs = [\"a\\nb\"]",
            "arguments",
        ),
    ];
    for (body, reason) in cases {
        let message = error(&format!("[[mcp_servers]]\n{body}\n"));
        assert!(
            message.contains("mcp_servers[0]") && message.contains(reason),
            "{body}: {message}"
        );
    }
    let twice = format!("{SERVER}\n{}", SERVER.replace("args = [\"mcp\"]", ""));
    assert!(error(&twice).contains("used twice"));
    let entry = "[[mcp_servers]]\nid = \"sID\"\nname = \"N\"\ndescription = \"D\"\n";
    let many: String = (0..9)
        .map(|index| entry.replace("ID", &index.to_string()))
        .collect();
    assert!(error(&many).contains("at most 8"));
}

#[test]
fn other_kinds_cannot_offer_servers() {
    let text = manifest(SERVER).replace("kind = \"extension\"", "kind = \"editor\"");
    let message = parse_manifest(&text).map_or_else(|error| error.to_string(), |_| String::new());
    assert!(
        message.contains("MCP servers require kind extension"),
        "{message}"
    );
}

fn server() -> Result<McpServerContribution, Box<dyn std::error::Error>> {
    let parsed = parse_manifest(&manifest(SERVER))?;
    parsed
        .mcp_servers
        .into_iter()
        .next()
        .ok_or_else(|| "no server".into())
}

#[test]
fn launch_uses_the_executable_and_setting_values() -> Result<(), Box<dyn std::error::Error>> {
    let server = server()?;
    let mut settings = Settings::new();
    settings.insert("token", Value::String(String::from("s3cret")));
    settings.insert("port", json!(8080));
    let launch = server.launch(Path::new("/cache/ext-1"), &settings);
    assert_eq!(launch.command, "/cache/ext-1");
    assert_eq!(launch.args, ["mcp"]);
    assert_eq!(
        launch.env,
        [
            (String::from("NOTES_MODE"), String::from("read")),
            (String::from("NOTES_PORT"), String::from("8080")),
            (String::from("NOTES_TOKEN"), String::from("s3cret")),
        ]
    );
    assert!(!format!("{launch:?}").contains("s3cret"));
    Ok(())
}

#[test]
fn launch_leaves_out_unset_settings_and_uses_a_declared_command()
-> Result<(), Box<dyn std::error::Error>> {
    let mut server = server()?;
    server.command = Some(String::from("npx"));
    let launch = server.launch(Path::new("/cache/ext-1"), &Settings::new());
    assert_eq!(launch.command, "npx");
    assert_eq!(
        launch.env,
        [(String::from("NOTES_MODE"), String::from("read"))]
    );
    Ok(())
}

#[test]
fn keys_are_valid_tool_and_config_names() {
    assert_eq!(server_key("creso.joplin", "notes"), "joplin_notes");
    assert_eq!(server_key("acme.git-hub", "stars-2"), "git_hub_stars_2");
    assert_eq!(server_key("plain", "x"), "plain_x");
    let long = "a".repeat(64);
    assert!(server_key(&format!("p.{long}"), &long).len() <= 41);
}

#[test]
fn the_example_offers_a_valid_server() -> Result<(), Box<dyn std::error::Error>> {
    let text = include_str!("../../../../creso-extension-api/examples/word_tools/extension.toml")
        .replace("linux-x86_64", &host_platform());
    let parsed = parse_manifest(&text)?;
    assert_eq!(parsed.mcp_servers.len(), 1);
    Ok(())
}
