//! Tests of the pure agent setup modules: checking proposals, the dialog's results, the file
//! edits, and the `get_settings` answer.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::PathBuf;

use creso_agents::AgentProfilesConfig;
use creso_agents::creso_mcp::setup::{
    ChangeRequest, ChangeStatus, EditAction, ExtensionAction, McpServerScope,
};
use creso_core::AppConfig;
use creso_core::snippets::jsonc_to_json;
use creso_pilot::routine::calendar::CivilDate;
use creso_projects::ProjectTask;
use serde_json::{Value, json};

use super::bridge::category;
use super::context::{CatalogEntry, DiskState, InstalledEntry, SetupContext};
use super::edits::{apply_config, apply_snippet, apply_task};
use super::plan::{ConfigEdit, Edit, SnippetEdit, SnippetEntry, TaskEdit};
use super::proposal::{Proposal, outcomes, plan};
use super::read::read;
use super::validate::validate;
use crate::settings_modal::SettingsCategory;

type TestResult = Result<(), Box<dyn Error>>;

fn task(name: &str, command: &str) -> ProjectTask {
    ProjectTask {
        name: name.to_owned(),
        command: command.to_owned(),
        cwd: None,
        env: BTreeMap::new(),
    }
}

pub(super) fn ctx() -> SetupContext {
    let mut task_with_env = task("build", "cargo build");
    task_with_env
        .env
        .insert(String::from("TOKEN"), String::from("secret-value"));
    SetupContext {
        config: AppConfig::default(),
        theme_ids: vec![String::from("creso-dark"), String::from("creso-light")],
        shortcut_ids: vec!["quick_open", "toggle_agent_dock"],
        keystroke_ok: |key| !key.contains('!'),
        catalog: Some(vec![
            CatalogEntry {
                id: String::from("python"),
                name: String::from("Python"),
                version: String::from("1.2.0"),
                native: false,
                compatible: true,
            },
            CatalogEntry {
                id: String::from("lsp-bridge"),
                name: String::from("LSP bridge"),
                version: String::from("0.4.0"),
                native: true,
                compatible: true,
            },
            CatalogEntry {
                id: String::from("old"),
                name: String::from("Old"),
                version: String::from("0.1.0"),
                native: false,
                compatible: false,
            },
        ]),
        installed: vec![InstalledEntry {
            id: String::from("python"),
            name: String::from("Python"),
            enabled: true,
            settings: Vec::new(),
        }],
        extension_mcp_keys: vec![String::from("joplin_notes")],
        mcp_refusal: None,
        profiles: AgentProfilesConfig::default(),
        live_pilot: None,
        live_routines: None,
        disk: DiskState {
            tasks: Some(Ok(vec![task_with_env])),
            snippets: BTreeMap::from([(String::from("rust"), vec![String::from("main")])]),
            pilot: None,
            routines: Some(Ok(Vec::new())),
        },
        project_root: PathBuf::from("/tmp/project"),
        today: CivilDate {
            year: 2026,
            month: 12,
            day: 19,
        },
        now_secs: 1_797_000_000,
        now_ms: 1_797_000_000_000,
        twelve_hour: false,
    }
}

fn setting(key: &str, value: Value) -> ChangeRequest {
    ChangeRequest::Setting {
        key: key.to_owned(),
        value,
    }
}

fn extension(id: &str, action: ExtensionAction) -> ChangeRequest {
    ChangeRequest::Extension {
        id: id.to_owned(),
        action,
    }
}

#[test]
fn settings_are_checked_against_the_config_and_themes() -> TestResult {
    let ctx = ctx();
    let change = validate(&setting("terminal.font_size", json!(15)), &ctx)?;
    assert_eq!(change.area, "Setting");
    assert_eq!(change.new, "15");
    assert!(validate(&setting("theme_id", json!("creso-light")), &ctx).is_ok());
    assert!(validate(&setting("theme_id", json!("neon")), &ctx).is_err());
    assert!(validate(&setting("remote.enabled", json!(true)), &ctx).is_err());
    assert!(validate(&setting("terminal.font_size", json!("big")), &ctx).is_err());
    Ok(())
}

#[test]
fn section_prefixed_settings_show_under_the_bare_key() -> TestResult {
    let ctx = ctx();
    let change = validate(&setting("font.font_size", json!(16)), &ctx)?;
    assert_eq!(change.title, "font_size");
    assert_eq!(change.old.as_deref(), Some("14.0"));
    assert!(matches!(
        &change.edit,
        Edit::Config(ConfigEdit::Setting { key, .. }) if key == "font_size"
    ));
    assert_eq!(
        validate(&setting("editor.soft_wrap", json!(true)), &ctx)?.title,
        "soft_wrap"
    );
    assert!(validate(&setting("agents.agent_setup_changes", json!(true)), &ctx).is_err());
    assert!(validate(&setting("appearance.theme_id", json!("neon")), &ctx).is_err());
    assert!(validate(&setting("editor.appearance.theme_id", json!("neon")), &ctx).is_err());
    Ok(())
}

#[test]
fn keybindings_need_a_known_action_and_valid_keys() {
    let ctx = ctx();
    let bind = |action: &str, keys: Option<Vec<&str>>| ChangeRequest::Keybinding {
        action: action.to_owned(),
        keys: keys.map(|keys| keys.into_iter().map(String::from).collect()),
    };
    assert!(validate(&bind("quick_open", Some(vec!["cmd-p"])), &ctx).is_ok());
    assert!(validate(&bind("quick_open", None), &ctx).is_ok());
    assert!(validate(&bind("no_such_action", Some(vec!["cmd-p"])), &ctx).is_err());
    assert!(validate(&bind("quick_open", Some(vec!["cmd-!"])), &ctx).is_err());
}

#[test]
fn extensions_come_from_the_catalog_and_native_ones_warn() -> TestResult {
    let ctx = ctx();
    let native = validate(&extension("lsp-bridge", ExtensionAction::Install), &ctx)?;
    assert!(native.note.is_some_and(|note| note.contains("Native")));
    let plain = validate(&extension("python", ExtensionAction::Disable), &ctx)?;
    assert!(plain.note.is_none());
    assert!(validate(&extension("unknown", ExtensionAction::Install), &ctx).is_err());
    assert!(validate(&extension("old", ExtensionAction::Install), &ctx).is_err());
    assert!(validate(&extension("lsp-bridge", ExtensionAction::Uninstall), &ctx).is_err());
    let mut offline = ctx;
    offline.catalog = None;
    assert!(validate(&extension("python", ExtensionAction::Install), &offline).is_err());
    Ok(())
}

#[test]
fn snippets_and_tasks_check_what_exists() {
    let ctx = ctx();
    let snippet = |action, name: &str| ChangeRequest::Snippet {
        action,
        language: String::from("rust"),
        name: name.to_owned(),
        prefix: Some(String::from("tst")),
        body: Some(String::from("#[test]\nfn $1() {}")),
        description: None,
    };
    assert!(validate(&snippet(EditAction::Create, "test"), &ctx).is_ok());
    assert!(validate(&snippet(EditAction::Create, "main"), &ctx).is_err());
    assert!(validate(&snippet(EditAction::Delete, "missing"), &ctx).is_err());
    let task = |action, name: &str| ChangeRequest::Task {
        action,
        name: name.to_owned(),
        new_name: None,
        command: Some(String::from("cargo test")),
        cwd: None,
    };
    assert!(validate(&task(EditAction::Create, "test"), &ctx).is_ok());
    assert!(validate(&task(EditAction::Create, "Build"), &ctx).is_err());
    assert!(validate(&task(EditAction::Change, "build"), &ctx).is_ok());
}

#[test]
fn routines_always_carry_the_full_auto_note() -> TestResult {
    let ctx = ctx();
    let request = ChangeRequest::Routine {
        action: EditAction::Create,
        id: None,
        name: Some(String::from("Nightly review")),
        prompt: Some(String::from("Review yesterday's commits.")),
        schedule: Some(json!({ "repeat": "daily", "time": "09:00" })),
        folder: None,
        catch_up: None,
        agent: None,
    };
    let change = validate(&request, &ctx)?;
    assert!(change.note.is_some());
    assert!(matches!(change.edit, Edit::Routine(_)));
    Ok(())
}

#[test]
fn one_invalid_change_refuses_the_whole_proposal() -> TestResult {
    let ctx = ctx();
    let requests = vec![
        Ok(setting("terminal.font_size", json!(15))),
        Ok(setting("remote.enabled", json!(true))),
        Err(String::from("bad shape")),
    ];
    let results = plan(&requests, &ctx)
        .err()
        .ok_or("the proposal must be refused")?;
    let statuses: Vec<ChangeStatus> = results.iter().map(|result| result.status).collect();
    assert_eq!(
        statuses,
        vec![
            ChangeStatus::Rejected,
            ChangeStatus::Invalid,
            ChangeStatus::Invalid
        ]
    );
    Ok(())
}

#[test]
fn unchecked_rows_are_rejected_and_checked_ones_report_their_result() -> TestResult {
    let ctx = ctx();
    let requests = vec![
        Ok(setting("terminal.font_size", json!(15))),
        Ok(setting("tab_size", json!(2))),
        Ok(extension("python", ExtensionAction::Disable)),
    ];
    let mut proposal = Proposal::new(
        String::from("Claude Code"),
        None,
        plan(&requests, &ctx).map_err(|_| "invalid")?,
    );
    proposal.toggle(1);
    assert_eq!(proposal.selected_count(), 2);
    let selected: Vec<usize> = proposal
        .selected()
        .into_iter()
        .map(|(row, _)| row)
        .collect();
    assert_eq!(selected, vec![0, 2]);
    let results = BTreeMap::from([(0, Ok(())), (2, Err(String::from("busy")))]);
    let statuses: Vec<ChangeStatus> =
        outcomes(&proposal.checked(), &proposal.applied_notes(), &results)
            .iter()
            .map(|outcome| outcome.status)
            .collect();
    assert_eq!(
        statuses,
        vec![
            ChangeStatus::Applied,
            ChangeStatus::Rejected,
            ChangeStatus::Failed
        ]
    );
    Ok(())
}

#[test]
fn config_edits_apply_settings_and_shortcuts() -> TestResult {
    let mut config = AppConfig::default();
    apply_config(
        &mut config,
        &ConfigEdit::Setting {
            key: String::from("terminal.font_size"),
            value: json!(17),
        },
    )?;
    apply_config(
        &mut config,
        &ConfigEdit::Keybinding {
            action: String::from("quick_open"),
            keys: Some(vec![String::from("cmd-p")]),
        },
    )?;
    assert!((config.terminal.font_size - 17.0).abs() < f32::EPSILON);
    assert_eq!(
        config.keybindings.get("quick_open"),
        Some(&vec![String::from("cmd-p")])
    );
    Ok(())
}

#[test]
fn snippet_files_keep_other_snippets() -> TestResult {
    let current =
        "{\n  // comment\n  \"main\": { \"prefix\": \"main\", \"body\": [\"fn main() {}\"] }\n}";
    let add = SnippetEdit {
        language: String::from("rust"),
        name: String::from("test"),
        entry: Some(SnippetEntry {
            prefix: String::from("tst"),
            body: String::from("#[test]\nfn $1() {}"),
            description: None,
        }),
    };
    let text = apply_snippet(Some(current), &add)?;
    let parsed: Value = serde_json::from_str(&jsonc_to_json(&text))?;
    assert!(parsed.get("main").is_some());
    assert_eq!(
        parsed.pointer("/test/body"),
        Some(&json!(["#[test]", "fn $1() {}"]))
    );
    let delete = SnippetEdit { entry: None, ..add };
    let removed: Value =
        serde_json::from_str(&jsonc_to_json(&apply_snippet(Some(&text), &delete)?))?;
    assert!(removed.get("test").is_none());
    assert!(apply_snippet(None, &delete).is_err());
    assert!(apply_snippet(Some("[1]"), &delete).is_err());
    Ok(())
}

#[test]
fn task_edits_replace_by_name_and_stay_valid() -> TestResult {
    let tasks = vec![task("build", "cargo build")];
    let added = apply_task(
        &tasks,
        &TaskEdit {
            replaces: None,
            task: task("test", "cargo test"),
        },
    )?;
    assert_eq!(added.len(), 2);
    let replaced = apply_task(
        &added,
        &TaskEdit {
            replaces: Some(String::from("build")),
            task: task("build", "cargo build --release"),
        },
    )?;
    assert_eq!(
        replaced.first().map(|task| task.command.as_str()),
        Some("cargo build --release")
    );
    let duplicate = TaskEdit {
        replaces: None,
        task: task("Build", "make"),
    };
    assert!(apply_task(&tasks, &duplicate).is_err());
    let gone = TaskEdit {
        replaces: Some(String::from("deploy")),
        task: task("deploy", "make deploy"),
    };
    assert!(apply_task(&tasks, &gone).is_err());
    Ok(())
}

#[test]
fn reads_leave_out_secrets_and_unknown_sections() -> TestResult {
    let ctx = ctx();
    let tasks = read(Some("tasks"), &[], &ctx, &[])?.to_string();
    assert!(tasks.contains("TOKEN"));
    assert!(!tasks.contains("secret-value"));
    let all = read(None, &[], &ctx, &[])?.to_string();
    assert!(!all.contains("\"remote\""));
    assert!(read(Some("nope"), &[], &ctx, &[]).is_err());
    let snippets = read(Some("snippets"), &[], &ctx, &[])?;
    assert!(snippets.to_string().contains("main"));
    let extensions = read(Some("extensions"), &[], &ctx, &[])?;
    let ids: BTreeSet<&str> = extensions
        .pointer("/catalog")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("id").and_then(Value::as_str))
        .collect();
    assert!(ids.contains("lsp-bridge"));
    Ok(())
}

#[test]
fn settings_pages_map_by_name() {
    assert_eq!(category("agents"), Some(SettingsCategory::Agents));
    assert_eq!(category("delegation"), Some(SettingsCategory::Delegation));
    assert_eq!(category("MCP servers"), Some(SettingsCategory::McpServers));
    assert_eq!(category("keybindings"), Some(SettingsCategory::Shortcuts));
    assert_eq!(category("pilot"), Some(SettingsCategory::Pilot));
    assert_eq!(category("Creso Pilot"), Some(SettingsCategory::Pilot));
    assert_eq!(category("routines"), Some(SettingsCategory::Agents));
    assert_eq!(category("nope"), None);
}

#[test]
fn snippet_edits_keep_comments_and_order() -> TestResult {
    let current = "{\n  // Entry points\n  \"zeta\": { \"prefix\": \"z\", \"body\": [\"z\"] }, // last\n  \"alpha\": { \"prefix\": \"a\", \"body\": [\"a\"] }\n}\n";
    let entry = |name: &str, prefix: &str| SnippetEdit {
        language: String::from("rust"),
        name: name.to_owned(),
        entry: Some(SnippetEntry {
            prefix: prefix.to_owned(),
            body: String::from("body"),
            description: None,
        }),
    };
    let added = apply_snippet(Some(current), &entry("beta", "b"))?;
    assert!(added.contains("// Entry points") && added.contains("// last"));
    let order: Vec<usize> = ["\"zeta\"", "\"alpha\"", "\"beta\""]
        .iter()
        .filter_map(|key| added.find(key))
        .collect();
    assert_eq!(order.len(), 3);
    assert!(order.windows(2).all(|pair| pair.first() < pair.get(1)));

    let changed = apply_snippet(Some(&added), &entry("zeta", "zz"))?;
    assert!(changed.contains("\"zz\"") && changed.contains("// last"));
    assert!(changed.find("\"zeta\"") < changed.find("\"alpha\""));

    let delete = |name: &str| SnippetEdit {
        entry: None,
        ..entry(name, "")
    };
    let without_last = apply_snippet(Some(&changed), &delete("beta"))?;
    let without_first = apply_snippet(Some(&without_last), &delete("zeta"))?;
    assert!(without_first.contains("// Entry points"));
    let parsed: Value = serde_json::from_str(&jsonc_to_json(&without_first))?;
    assert_eq!(
        parsed
            .as_object()
            .map(|map| map.keys().cloned().collect::<Vec<_>>()),
        Some(vec![String::from("alpha")])
    );
    assert!(apply_snippet(Some("{}"), &delete("alpha")).is_err());
    assert!(apply_snippet(Some("{}"), &entry("one", "o"))?.contains("\"one\""));
    Ok(())
}

#[test]
fn new_routines_in_one_proposal_get_their_own_ids() -> TestResult {
    let ctx = ctx();
    let routine = |name: &str| {
        Ok(ChangeRequest::Routine {
            action: EditAction::Create,
            id: None,
            name: Some(name.to_owned()),
            prompt: Some(String::from("Check the build.")),
            schedule: Some(json!({ "repeat": "daily", "time": "09:00" })),
            folder: None,
            catch_up: None,
            agent: None,
        })
    };
    let changes = plan(&[routine("A"), routine("B")], &ctx).map_err(|_| "invalid")?;
    let ids: BTreeSet<String> = changes
        .iter()
        .filter_map(|change| match &change.edit {
            Edit::Routine(routine) => Some(routine.id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(ids.len(), 2);
    Ok(())
}

#[test]
fn a_new_account_keeps_the_active_one() -> TestResult {
    let mut profiles = AgentProfilesConfig::default();
    let provider = creso_agents::ProviderId::Claude;
    let before = profiles.active_profiles.get(&provider).cloned();
    let root = std::env::temp_dir().join("creso-agent-setup-test-profiles");
    super::edits::apply_profile(
        &mut profiles,
        &super::plan::ProfileEdit::Create {
            provider,
            label: String::from("Work"),
        },
        &root,
    )?;
    assert_eq!(profiles.active_profiles.get(&provider).cloned(), before);
    assert!(
        profiles
            .profiles
            .iter()
            .any(|profile| profile.label == "Work")
    );
    Ok(())
}

#[test]
fn a_phone_chooses_rows_but_never_an_mcp_server() -> TestResult {
    let mut ctx = ctx();
    ctx.config.agent_setup_mcp_servers = true;
    let server = ChangeRequest::McpServer {
        key: String::from("docs"),
        command: String::from("npx"),
        args: Vec::new(),
        env: Vec::new(),
        scope: McpServerScope::Global,
    };
    let requests = [
        Ok(setting("terminal.font_size", json!(15))),
        Ok(setting("tab_size", json!(2))),
        Ok(server),
    ];
    let changes = plan(&requests, &ctx).map_err(|_| "invalid")?;
    let proposal = Proposal::new(String::from("Claude Code"), None, changes);
    let on_computer = proposal.rows.iter().map(|row| row.for_phones().on_computer);
    assert_eq!(on_computer.collect::<Vec<_>>(), [false, false, true]);

    let chosen = proposal.chosen_on_phone(&[1]).ok_or("allowed")?;
    assert_eq!(chosen.checked(), [false, true, false]);
    for (name, checked) in [
        ("nothing", vec![]),
        ("a row that does not exist", vec![0, 3]),
        ("the MCP server", vec![0, 2]),
    ] {
        assert!(proposal.chosen_on_phone(&checked).is_none(), "{name}");
    }

    let results = BTreeMap::from([(1, Ok(()))]);
    let mut outcomes = outcomes(&chosen.checked(), &chosen.applied_notes(), &results);
    chosen.explain_left_out(&mut outcomes);
    let details: Vec<_> = outcomes.iter().map(|o| o.detail.as_deref()).collect();
    assert!(
        matches!(details.as_slice(), [_, None, Some(why)] if why.contains("on the computer")),
        "{details:?}"
    );
    Ok(())
}
