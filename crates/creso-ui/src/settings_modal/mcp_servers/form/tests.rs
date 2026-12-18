use creso_core::user_mcp::{UserMcpEnv, UserMcpServer};

use super::{FormText, parse, scope_label};

fn text(key: &str) -> FormText {
    FormText {
        key: key.to_owned(),
        command: String::from(" npx "),
        args: String::from("-y\n\n @modelcontextprotocol/server-postgres \n"),
        env: String::from("PGHOST=localhost\nPGOPTIONS=-c a=b"),
        secrets: String::from("PGPASSWORD=s3cret"),
    }
}

#[test]
fn a_new_server_starts_enabled_with_its_secret_kept_out_of_the_config()
-> Result<(), Box<dyn std::error::Error>> {
    let parsed = parse(&text("pg"), Some(String::from("/work/app")), None, &[])?;
    let server = &parsed.server;
    assert!(server.enabled);
    assert_eq!(server.command, "npx");
    assert_eq!(server.args, ["-y", "@modelcontextprotocol/server-postgres"]);
    assert_eq!(server.project.as_deref(), Some("/work/app"));
    let options = server
        .env
        .iter()
        .find(|variable| variable.name == "PGOPTIONS");
    assert_eq!(
        options.map(|variable| variable.value.as_str()),
        Some("-c a=b")
    );
    let secret = server.env.iter().find(|variable| variable.secret);
    assert_eq!(
        secret.map(|variable| (variable.name.as_str(), variable.value.as_str())),
        Some(("PGPASSWORD", ""))
    );
    assert_eq!(
        parsed.secrets.store,
        [(String::from("PGPASSWORD"), String::from("s3cret"))]
    );
    assert!(!format!("{parsed:?}").contains("s3cret"));
    Ok(())
}

#[test]
fn editing_keeps_named_secrets_and_moves_them_on_rename() -> Result<(), Box<dyn std::error::Error>>
{
    let original = UserMcpServer {
        key: String::from("pg"),
        command: String::from("npx"),
        args: Vec::new(),
        env: ["PGPASSWORD", "OLD_TOKEN"]
            .into_iter()
            .map(|name| UserMcpEnv {
                name: name.to_owned(),
                value: String::new(),
                secret: true,
            })
            .collect(),
        enabled: false,
        project: None,
    };
    let mut fields = FormText::of(&original);
    assert_eq!(fields.secrets, "PGPASSWORD\nOLD_TOKEN");
    fields.key = String::from("db");
    fields.secrets = String::from("PGPASSWORD");
    let parsed = parse(
        &fields,
        None,
        Some(&original),
        std::slice::from_ref(&original),
    )?;
    assert!(!parsed.server.enabled, "editing keeps the switch");
    assert_eq!(parsed.secrets.keep, ["PGPASSWORD"]);
    assert_eq!(parsed.secrets.remove, ["OLD_TOKEN"]);
    assert_eq!(parsed.secrets.renamed_from.as_deref(), Some("pg"));
    assert_eq!(parsed.secrets.store.len(), 0);
    Ok(())
}

#[test]
fn mistakes_are_explained() {
    let mut bad_env = text("pg");
    bad_env.env = String::from("PGHOST");
    assert!(parse(&bad_env, None, None, &[]).is_err_and(|e| e.contains("NAME=value")));

    let mut missing_secret = text("pg");
    missing_secret.secrets = String::from("PGPASSWORD");
    assert!(parse(&missing_secret, None, None, &[]).is_err_and(|e| e.contains("Enter a value")));

    let existing = parse(&text("pg"), None, None, &[]).map(|parsed| parsed.server);
    let servers: Vec<_> = existing.into_iter().collect();
    assert!(parse(&text("pg"), None, None, &servers).is_err_and(|e| e.contains("already")));
    assert!(parse(&text("Bad Name"), None, None, &[]).is_err_and(|e| e.contains("lowercase")));
}

#[test]
fn scopes_read_as_all_or_one_project() {
    assert_eq!(scope_label(None), "All projects");
    assert_eq!(scope_label(Some("/work/app")), "Only app");
}
