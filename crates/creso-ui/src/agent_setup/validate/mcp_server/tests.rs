use std::collections::BTreeMap;
use std::error::Error;

use creso_agents::creso_mcp::setup::{ChangeRequest, ChangeStatus, McpEnvRequest, McpServerScope};
use creso_core::AppConfig;
use creso_core::user_mcp::{UserMcpEnv, UserMcpServer};
use serde_json::json;

use super::super::super::edits::apply_config;
use super::super::super::plan::{ConfigEdit, Edit, PlannedChange};
use super::super::super::proposal::{Proposal, outcomes, plan, set_aside_refused, with_refused};
use super::super::super::tests::ctx;
use super::super::validate;
use super::{NOTE, describe};

type TestResult = Result<(), Box<dyn Error>>;

fn server(key: &str, scope: McpServerScope) -> ChangeRequest {
    ChangeRequest::McpServer {
        key: key.to_owned(),
        command: String::from("npx"),
        args: vec![
            String::from("-y"),
            String::from("@modelcontextprotocol/server-postgres"),
            String::from("postgres://localhost/my db"),
        ],
        env: vec![
            McpEnvRequest::Plain {
                name: String::from("PGHOST"),
                value: String::from("localhost"),
            },
            McpEnvRequest::Secret {
                name: String::from("PGPASSWORD"),
            },
        ],
        scope,
    }
}

fn existing(key: &str) -> UserMcpServer {
    UserMcpServer {
        key: key.to_owned(),
        command: String::from("uvx"),
        args: Vec::new(),
        env: Vec::new(),
        enabled: true,
        project: None,
    }
}

fn planned_server(change: &PlannedChange) -> Option<&UserMcpServer> {
    match &change.edit {
        Edit::Config(ConfigEdit::McpServer(server)) => Some(server),
        _ => None,
    }
}

#[test]
fn a_new_server_shows_everything_the_user_confirms() -> TestResult {
    let change = validate(&server("postgres", McpServerScope::Project), &ctx())?;
    assert_eq!(change.area, "MCP server");
    assert_eq!(change.title, "postgres");
    assert_eq!(change.old, None);
    assert_eq!(change.note.as_deref(), Some(NOTE));
    assert!(change.new.contains("Only this project (/tmp/project)"));
    assert!(change.new.contains(
        "Command: npx -y @modelcontextprotocol/server-postgres 'postgres://localhost/my db'"
    ));
    assert!(change.new.contains("Variable: PGHOST=localhost"));
    assert!(
        change
            .new
            .contains("Secret: PGPASSWORD (you enter the value in Settings")
    );
    let saved = planned_server(&change).ok_or("not an MCP server edit")?;
    assert_eq!(saved.project.as_deref(), Some("/tmp/project"));
    assert!(saved.enabled);
    assert_eq!(
        saved.env.get(1),
        Some(&UserMcpEnv {
            name: String::from("PGPASSWORD"),
            value: String::new(),
            secret: true,
        })
    );
    let global = validate(&server("postgres", McpServerScope::Global), &ctx())?;
    assert_eq!(
        planned_server(&global).and_then(|s| s.project.clone()),
        None
    );
    assert!(global.new.contains("Scope: All projects"));
    Ok(())
}

#[test]
fn only_new_valid_keys_and_commands_are_accepted() {
    let mut ctx = ctx();
    ctx.config.user_mcp_servers.push(existing("github"));
    let refused = |request: ChangeRequest| validate(&request, &ctx).err().unwrap_or_default();
    assert!(refused(server("github", McpServerScope::Project)).contains("already exists"));
    assert!(refused(server("joplin_notes", McpServerScope::Global)).contains("extension"));
    assert!(refused(server("cresoedit", McpServerScope::Global)).contains("CresoEdit's own"));
    assert!(refused(server("Bad Key", McpServerScope::Global)).contains("lowercase"));
    let empty_command = ChangeRequest::McpServer {
        key: String::from("pg"),
        command: String::new(),
        args: Vec::new(),
        env: Vec::new(),
        scope: McpServerScope::Global,
    };
    assert!(refused(empty_command).contains("program"));
    let bad_env = ChangeRequest::McpServer {
        key: String::from("pg"),
        command: String::from("npx"),
        args: Vec::new(),
        env: vec![McpEnvRequest::Plain {
            name: String::from("lower"),
            value: String::from("x"),
        }],
        scope: McpServerScope::Global,
    };
    assert!(refused(bad_env).contains("variable name"));
}

#[test]
fn while_not_allowed_only_the_server_change_is_refused() -> TestResult {
    let mut ctx = ctx();
    ctx.mcp_refusal = Some(String::from("Proposing MCP servers is turned off."));
    let requests = vec![
        Ok(server("postgres", McpServerScope::Project)),
        Ok(ChangeRequest::Setting {
            key: String::from("tab_size"),
            value: json!(2),
        }),
    ];
    assert!(validate(&server("postgres", McpServerScope::Project), &ctx).is_err());
    let (kept, refused) = set_aside_refused(&requests, &ctx);
    assert_eq!(kept.len(), 1);
    let changes = plan(&kept, &ctx).map_err(|_| "the setting must stay valid")?;
    assert_eq!(changes.len(), 1);
    let proposal = Proposal::new(String::from("Claude Code"), None, changes);
    let results = BTreeMap::from([(0, Ok(()))]);
    let merged = with_refused(
        &refused,
        outcomes(&proposal.checked(), &proposal.applied_notes(), &results),
    );
    let statuses: Vec<ChangeStatus> = merged.iter().map(|outcome| outcome.status).collect();
    assert_eq!(statuses, vec![ChangeStatus::Invalid, ChangeStatus::Applied]);
    assert!(
        merged
            .first()
            .and_then(|outcome| outcome.detail.as_deref())
            .is_some_and(|detail| detail.contains("turned off"))
    );
    Ok(())
}

#[test]
fn a_server_row_starts_unchecked_and_reports_the_missing_secrets() -> TestResult {
    let ctx = ctx();
    let requests = vec![
        Ok(server("postgres", McpServerScope::Project)),
        Ok(ChangeRequest::Setting {
            key: String::from("tab_size"),
            value: json!(2),
        }),
    ];
    let mut proposal = Proposal::new(
        String::from("Claude Code"),
        None,
        plan(&requests, &ctx).map_err(|_| "invalid")?,
    );
    assert_eq!(proposal.checked(), vec![false, true]);
    proposal.toggle(0);
    let results = BTreeMap::from([(0, Ok(())), (1, Ok(()))]);
    let result = outcomes(&proposal.checked(), &proposal.applied_notes(), &results);
    let detail = result
        .first()
        .and_then(|outcome| outcome.detail.clone())
        .unwrap_or_default();
    assert!(detail.contains("PGPASSWORD"));
    assert!(detail.contains("New chats"));
    assert_eq!(result.get(1).and_then(|o| o.detail.clone()), None);
    Ok(())
}

#[test]
fn applying_adds_the_server_like_the_settings_form() -> TestResult {
    let change = validate(&server("postgres", McpServerScope::Project), &ctx())?;
    let Edit::Config(edit) = &change.edit else {
        return Err("not a config edit".into());
    };
    let mut config = AppConfig::default();
    apply_config(&mut config, edit)?;
    assert_eq!(config.user_mcp_servers.len(), 1);
    let saved = config.user_mcp_servers.first().ok_or("not saved")?;
    assert_eq!(saved.key, "postgres");
    assert_eq!(saved.project.as_deref(), Some("/tmp/project"));
    assert!(saved.validate().is_ok());
    // A server added in Settings while the dialog was open wins: the second add fails.
    assert!(apply_config(&mut config, edit).is_err());
    assert_eq!(config.user_mcp_servers.len(), 1);
    Ok(())
}

#[test]
fn the_text_quotes_arguments_that_need_it() {
    let mut server = existing("tool");
    server.args = vec![String::new(), String::from("it's")];
    let text = describe(&server);
    assert!(text.contains("Command: uvx '' 'it'\\''s'"));
}
