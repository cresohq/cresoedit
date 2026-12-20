use std::error::Error;
use std::fs;

use serde_json::{Value, json};

use super::super::package::{Package, parse_manifest};
use super::super::tests::archive;
use super::super::{AddonError, AddonRuntime, host_platform};
use super::{LiveSettings, SecretStore, SettingContribution, StoredValues, resolve};
use crate::editor_api::{CommandEffect, CommandRequest};

type TestResult = Result<(), Box<dyn Error>>;

const STATS: &str =
    include_str!("../../../../creso-extension-api/examples/project_stats/extension.toml");

fn manifest() -> String {
    STATS.replace("linux-x86_64", &host_platform())
}

fn with_settings(settings: &str) -> String {
    format!("{}\n{settings}\n", manifest())
}

fn schema(value: &Value) -> Result<Vec<SettingContribution>, serde_json::Error> {
    serde_json::from_value(value.clone())
}

fn values(pairs: &[(&str, Value)]) -> StoredValues {
    pairs
        .iter()
        .map(|(id, value)| ((*id).to_owned(), value.clone()))
        .collect()
}

#[test]
fn the_example_declares_valid_settings() -> Result<(), AddonError> {
    let manifest = parse_manifest(&manifest())?;
    assert_eq!(manifest.settings.len(), 1);
    Ok(())
}

#[test]
fn invalid_schemas_are_rejected_with_the_setting_and_reason() {
    let cases = [
        (r#"id = "Bad Id""#, "type = \"boolean\"", "ids use"),
        (
            r#"id = "a""#,
            "type = \"boolean\"\ndefault = 3",
            "the default",
        ),
        (
            r#"id = "a""#,
            "type = \"secret\"\ndefault = \"x\"",
            "secrets cannot have",
        ),
        (
            r#"id = "a""#,
            "type = \"secret\"\nscope = \"project\"",
            "always global",
        ),
        (r#"id = "a""#, "type = \"choice\"", "a choice needs"),
        (
            r#"id = "a""#,
            "type = \"choice\"\noptions = [\"x\", \"x\"]",
            "a choice needs",
        ),
        (
            r#"id = "a""#,
            "type = \"choice\"\noptions = [\"x\"]\ndefault = \"y\"",
            "the default",
        ),
        (
            r#"id = "a""#,
            "type = \"string\"\noptions = [\"x\"]",
            "only choice",
        ),
        (r#"id = "a""#, "type = \"string\"\nmin = 1", "only number"),
        (
            r#"id = "a""#,
            "type = \"number\"\nmin = 5\nmax = 1",
            "min is larger",
        ),
        (
            r#"id = "a""#,
            "type = \"number\"\nmax = 1\ndefault = 2",
            "the default",
        ),
    ];
    for (id, rest, reason) in cases {
        let text = with_settings(&format!("[[settings]]\n{id}\ntitle = \"A\"\n{rest}"));
        let message = parse_manifest(&text)
            .map(|_| ())
            .err()
            .map(|error| error.to_string());
        assert!(
            message
                .as_deref()
                .is_some_and(|message| message.contains(reason)),
            "{rest}: {message:?}"
        );
    }
    let twice = "[[settings]]\nid = \"a\"\ntitle = \"A\"\ntype = \"boolean\"\n";
    let message = parse_manifest(&with_settings(&format!("{twice}{twice}"))).err();
    assert!(message.is_some_and(|error| error.to_string().contains("used twice")));
    let many = (0..33)
        .map(|index| {
            format!("[[settings]]\nid = \"s{index}\"\ntitle = \"S\"\ntype = \"boolean\"\n")
        })
        .collect::<Vec<_>>()
        .concat();
    assert!(parse_manifest(&with_settings(&many)).is_err());
    let secret = "[[settings]]\nid = \"token\"\ntitle = \"Token\"\ntype = \"secret\"\n";
    let credential = manifest().replace(
        "kind = \"extension\"",
        "kind = \"extension\"\ndocument_search = \"Search\"\ncredential_help = \"Paste it\"",
    );
    assert!(parse_manifest(&format!("{credential}\n{secret}")).is_err());
    let editor = format!(
        "{}\n{twice}",
        manifest().replace("kind = \"extension\"", "kind = \"editor\"")
    );
    assert!(parse_manifest(&editor).is_err());
}

#[test]
fn effective_values_prefer_project_then_global_then_default() -> TestResult {
    let schema = schema(&json!([
        {"id": "limit", "title": "Limit", "type": "number", "min": 1, "max": 50, "default": 10, "scope": "project"},
        {"id": "mode", "title": "Mode", "type": "choice", "options": ["fast", "slow"], "default": "fast"},
        {"id": "label", "title": "Label", "type": "string"},
        {"id": "token", "title": "Token", "type": "secret"},
    ]))?;
    let none = |_: &str| None;
    let defaults = resolve(&schema, None, None, none);
    assert_eq!(defaults.number("limit"), Some(10.0));
    assert_eq!(defaults.string("mode"), Some("fast"));
    // No default and nothing stored: missing.
    assert!(defaults.get("label").is_none() && defaults.get("token").is_none());
    let global = values(&[
        ("limit", json!(20)),
        ("mode", json!("slow")),
        ("label", json!("x")),
    ]);
    // `mode` is global, so a project value for it is ignored.
    let project = values(&[("limit", json!(30)), ("mode", json!("fast"))]);
    let settings = resolve(&schema, Some(&global), Some(&project), |id| {
        (id == "token").then(|| "token-123".to_owned())
    });
    assert_eq!(settings.number("limit"), Some(30.0));
    assert_eq!(settings.string("mode"), Some("slow"));
    assert_eq!(settings.string("label"), Some("x"));
    assert_eq!(settings.string("token"), Some("token-123"));
    assert!(!format!("{settings:?}").contains("token-123"));
    // Stored values that no longer fit fall back.
    let stale = values(&[
        ("limit", json!(500)),
        ("mode", json!("turbo")),
        ("label", json!(true)),
    ]);
    let settings = resolve(&schema, Some(&stale), None, none);
    assert_eq!(settings.number("limit"), Some(10.0));
    assert_eq!(settings.string("mode"), Some("fast"));
    assert!(settings.get("label").is_none());
    Ok(())
}

#[test]
fn secrets_are_stored_per_setting_and_removed_with_the_extension() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = SecretStore::new(dir.path());
    assert_eq!(store.read("example.stats", "token")?, None);
    store.store("example.stats", "token", "token-123")?;
    store.store("example.stats", "token", "token-456")?;
    assert_eq!(
        store.read("example.stats", "token")?.as_deref(),
        Some("token-456")
    );
    let file = dir.path().join("extension-credentials/example.stats/token");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o077, 0);
    }
    assert!(store.stored("example.stats")?.contains("token"));
    for (extension, setting) in [("../x", "token"), ("example.stats", "../token")] {
        assert!(store.store(extension, setting, "v").is_err());
    }
    assert!(store.store("example.stats", "token", " ").is_err());
    let schema = schema(&json!([{"id": "token", "title": "Token", "type": "secret"}]))?;
    let live = LiveSettings::new("example.stats", &schema, Some(store.clone())).ok_or("none")?;
    assert_eq!(live.resolve().string("token"), Some("token-456"));
    assert!(!format!("{live:?}").contains("token-456"));
    store.clear("example.stats", "token")?;
    store.clear("example.stats", "token")?;
    assert!(live.resolve().is_empty());
    store.store("example.stats", "token", "token-789")?;
    // A credential file of a `credential_help` package stays.
    fs::write(dir.path().join("extension-credentials/example.joplin"), "x")?;
    store.remove_extension("example.stats")?;
    store.remove_extension("example.joplin")?;
    assert!(
        !file.exists()
            && dir
                .path()
                .join("extension-credentials/example.joplin")
                .exists()
    );
    assert!(store.stored("example.joplin")?.is_empty());
    Ok(())
}

#[test]
fn every_action_carries_the_current_values() -> TestResult {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("requests");
    #[cfg(windows)]
    let bytes = super::super::tests::windows_plugin(Some((&log, true)))?;
    #[cfg(not(windows))]
    let script = format!(
        "#!/bin/sh\ncat >> '{}'\necho >> '{}'\nprintf '%s' '{{\"api_version\":1,\"payload\":{{\"type\":\"none\"}}}}'",
        log.display(),
        log.display()
    );
    let text = include_str!("../../../../creso-extension-api/examples/text_tools/extension.toml")
        .replace("macos-aarch64", &host_platform());
    let text = format!(
        "{text}\n[[settings]]\nid = \"verbose\"\ntitle = \"Verbose\"\ntype = \"boolean\"\ndefault = true\n"
    );
    #[cfg(not(windows))]
    let bytes = script.into_bytes();
    let package = Package::read(&archive(&text, Some(("plugin", &bytes)))?)?;
    let AddonRuntime::Extension(plugin) = package.activate(None)? else {
        return Err("missing runtime".into());
    };
    let live = plugin.settings().ok_or("missing settings")?;
    let request = CommandRequest {
        command: "about",
        language: None,
        selection: None,
        target: None,
        item: None,
        file: None,
    };
    let none = |outcome| {
        matches!(
            outcome,
            super::super::CommandOutcome::Editor(CommandEffect::None)
        )
    };
    assert!(none(plugin.run(&request)?));
    assert!(live.set_stored(values(&[("verbose", json!(false))]), StoredValues::new()));
    assert!(!live.set_stored(values(&[("verbose", json!(false))]), StoredValues::new()));
    assert!(none(plugin.run(&request)?));
    let requests: Vec<Value> = fs::read_to_string(&log)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let hidden: Vec<_> = requests
        .iter()
        .map(|request| request.pointer("/settings/verbose").cloned())
        .collect();
    assert_eq!(hidden, vec![Some(json!(true)), Some(json!(false))]);
    Ok(())
}
