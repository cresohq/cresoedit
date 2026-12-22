use std::error::Error;
use std::fs;

use super::package::{Package, parse_manifest};
use super::tests::archive;
use super::{
    AddonError, AddonRuntime, AddonStore, CommandOutcome, EditorAccess, Incompatibility,
    OLDEST_EXTENSION_API, SUPPORTED_EXTENSION_APIS, host_platform,
};
use crate::editor_api::{CommandEffect, CommandRequest};
use crate::protocol::{Action, Response};
use crate::{ExtensionError, ExtensionStore};

const EXAMPLE: &str =
    include_str!("../../../creso-extension-api/examples/text_tools/extension.toml");

#[test]
fn target_example_and_invalid_contributions() -> Result<(), AddonError> {
    let text = include_str!("../../../creso-extension-api/examples/worktree_target/extension.toml")
        .replace("linux-x86_64", &host_platform());
    assert_eq!(parse_manifest(&text)?.execution_targets.len(), 1);
    for bad in [
        text.replace("id = \"worktree\"", "id = \"bad id\""),
        text.replace("Temporary worktree", ""),
        format!("{text}\n[[execution_targets]]\nid='worktree'\nname='N'\ndescription='D'"),
    ] {
        assert!(parse_manifest(&bad).is_err());
    }
    Ok(())
}

fn manifest() -> String {
    EXAMPLE.replace("macos-aarch64", &host_platform())
}

fn request(command: &str) -> CommandRequest<'_> {
    CommandRequest {
        command,
        language: Some("rs"),
        selection: Some("hidden"),
        ..CommandRequest::default()
    }
}

#[test]
fn native_contributions_require_identity_platform_and_code() -> Result<(), AddonError> {
    let text = manifest();
    assert_eq!(
        parse_manifest(&text)?.maximum_access(),
        EditorAccess::EditDocument
    );
    for invalid in [
        text.replace(&host_platform(), "missing"),
        text.replace("Count words", " "),
        text.replace("Search reference…", ""),
        text.replace("kind = \"extension\"", "kind = \"editor\""),
        text.replace("uppercase", "count"),
        format!(
            "{}\n",
            text.split("document_search").next().unwrap_or_default()
        ),
    ] {
        assert!(parse_manifest(&invalid).is_err(), "{invalid}");
    }
    for payload in [
        None,
        Some(("plugin", b"".as_slice())),
        Some(("plugin.wasm", b"x".as_slice())),
    ] {
        assert!(Package::read(&archive(&text, payload)?).is_err());
    }
    Ok(())
}

#[test]
fn trusted_zip_is_lazy_and_can_be_replaced_without_changing_the_host() -> Result<(), Box<dyn Error>>
{
    let dir = tempfile::tempdir()?;
    let store = AddonStore {
        directory: dir.path().join("store"),
        bundled_color: None,
    };
    let path = dir.path().join("package.zip");
    let marker = dir.path().join("ran");
    let script = format!(
        r#"#!/bin/sh
echo ran > '{}'
input=$(cat)
case "$input" in
    *hidden*) exit 1 ;;
    *list*) echo '{{"api_version":1,"payload":{{"type":"documents","response":{{"type":"list","items":[]}}}}}}' ;;
    *) echo '{{"api_version":1,"payload":{{"type":"message","text":"first"}}}}' ;;
esac"#,
        marker.display()
    );
    let id = "third-party.custom";
    let text = manifest().replace("example.text-tools", id);
    for version in ["first", "second"] {
        fs::write(
            &path,
            archive(
                &text,
                Some(("plugin", script.replace("first", version).as_bytes())),
            )?,
        )?;
        assert!(matches!(
            store.install_local(&path),
            Err(AddonError::NativeTrustRequired)
        ));
        store.install_trusted_local(&path)?;
        let Some(AddonRuntime::Extension(plugin)) = store
            .inventory()?
            .installed
            .into_iter()
            .find_map(|addon| addon.runtime)
        else {
            return Err("extension not registered".into());
        };
        assert!(!marker.exists());
        assert!(plugin.run(&request("missing")).is_err());
        assert!(!marker.exists());
        assert!(
            matches!(plugin.run(&request("about"))?, CommandOutcome::Editor(CommandEffect::Message {text}) if text == version)
        );
        let sidebar = plugin.sidebar().ok_or("missing sidebar")?;
        let documents = ExtensionStore::for_user()?;
        assert!(matches!(
            documents.call(
                sidebar,
                Action::List {
                    parent: None,
                    query: String::new(),
                    page: 1
                }
            )?,
            Response::List { .. }
        ));
        assert!(
            documents
                .call(sidebar, Action::Open { id: "list".into() })
                .is_err()
        );
        fs::remove_file(&marker)?;
    }
    store.set_enabled(id, false)?;
    assert!(
        store
            .inventory()?
            .installed
            .iter()
            .all(|addon| addon.runtime.is_none())
    );
    assert!(!marker.exists());
    Ok(())
}

#[test]
fn only_declared_commands_can_edit_or_set_their_own_label() -> Result<(), Box<dyn Error>> {
    let run = |command: &str, version: u32, payload: &str| -> Result<_, Box<dyn Error>> {
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' '{{\"api_version\":{version},\"payload\":{payload}}}'"
        );
        let package = Package::read(&archive(&manifest(), Some(("plugin", script.as_bytes())))?)?;
        let AddonRuntime::Extension(plugin) = package.activate(None)? else {
            return Err("missing runtime".into());
        };
        Ok(plugin.run(&request(command)))
    };
    let edit = r#"{"type":"replace_selection","text":"changed"}"#;
    let status = r#"{"type":"status","label":"2 words"}"#;
    assert!(matches!(
        run("uppercase", 1, edit)?,
        Ok(CommandOutcome::Editor(
            CommandEffect::ReplaceSelection { .. }
        ))
    ));
    assert!(
        matches!(run("count", 1, status)?, Ok(CommandOutcome::Status(label)) if label == "2 words")
    );
    for result in [
        run("count", 1, edit)?,
        run("about", 1, edit)?,
        run("about", 1, status)?,
        run("count", 1, r#"{"type":"status","label":"multi\nline"}"#)?,
    ] {
        assert!(matches!(result, Err(ExtensionError::InvalidResponse)));
    }
    assert!(matches!(
        run("uppercase", 2, edit)?,
        Err(ExtensionError::Incompatible(_))
    ));
    assert!(run("about", 1, "garbage")?.is_err());
    Ok(())
}

const STATS: &str =
    include_str!("../../../creso-extension-api/examples/project_stats/extension.toml");

#[test]
fn view_contributions_are_validated_with_the_manifest() -> Result<(), AddonError> {
    let text = STATS.replace("linux-x86_64", &host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(manifest.views.len(), 2);
    assert_eq!(manifest.events.len(), 2);
    for invalid in [
        text.replace("id = \"types\"", "id = \"count\""),
        text.replace("kind = \"tree\"", "kind = \"dock\""),
        text.replace(
            "when = [\"project\"]\n\n[[views]]",
            "when = [\"often\"]\n\n[[views]]",
        ),
        text.replace(
            "when = [\"project\"]\n\n[[views]]",
            "when = [\"folder\"]\n\n[[views]]",
        ),
        text.replace(
            "events = [\"project\", \"saved\"]",
            "events = [\"project\", \"project\"]",
        ),
        text.replace(
            "events = [\"project\", \"saved\"]",
            "events = [\"keystrokes\"]",
        ),
        text.replace("title = \"Files\"", "title = \"\""),
        text.replace("kind = \"extension\"", "kind = \"editor\""),
        // Events without views have nobody to receive them.
        format!("{}\n", text.split("[[views]]").next().unwrap_or_default()),
    ] {
        assert!(parse_manifest(&invalid).is_err(), "{invalid}");
    }
    Ok(())
}

#[test]
fn extensions_name_the_environment_they_receive() -> Result<(), AddonError> {
    let text = STATS.replace("linux-x86_64", &host_platform());
    let with = |list: &str| text.replace("events =", &format!("environment = {list}\nevents ="));
    let manifest = parse_manifest(&with("[\"HOME\", \"PATH\"]"))?;
    assert_eq!(manifest.environment, ["HOME", "PATH"]);
    assert_eq!(parse_manifest(&text)?.environment, Vec::<String>::new());
    for invalid in [
        with("[\"home\"]"),
        with("[\"HOME\", \"HOME\"]"),
        with("[\"A=B\"]"),
        with("[\"HOME\"]").replace("kind = \"extension\"", "kind = \"editor\""),
    ] {
        assert!(parse_manifest(&invalid).is_err(), "{invalid}");
    }
    Ok(())
}

#[test]
fn commands_and_answers_may_show_valid_dialogs() -> Result<(), Box<dyn Error>> {
    use creso_extension_api::dialog::{Answer, Response as Reply};

    let plugin = |payload: &str| -> Result<_, Box<dyn Error>> {
        let script =
            format!("#!/bin/sh\nprintf '%s\\n' '{{\"api_version\":1,\"payload\":{payload}}}'");
        let package = Package::read(&archive(&manifest(), Some(("plugin", script.as_bytes())))?)?;
        let AddonRuntime::Extension(plugin) = package.activate(None)? else {
            return Err("missing runtime".into());
        };
        Ok(plugin)
    };
    let pick = r#"{"type":"dialog","dialog":{"kind":"pick","token":"t","title":"Choose","items":[{"id":"a","label":"A"}]}}"#;
    let empty =
        r#"{"type":"dialog","dialog":{"kind":"pick","token":"t","title":"Choose","items":[]}}"#;
    let answer = || Answer {
        token: "t".into(),
        response: Reply::Cancelled,
    };
    let shows = plugin(pick)?;
    assert!(matches!(
        shows.run(&request("about"))?,
        CommandOutcome::Dialog(_)
    ));
    assert!(matches!(
        shows.answer(&request("about"), answer())?,
        CommandOutcome::Dialog(_)
    ));
    assert!(shows.answer(&request("undeclared"), answer()).is_err());
    let invalid = plugin(empty)?;
    assert!(matches!(
        invalid.run(&request("about")),
        Err(ExtensionError::Provider(message)) if message.contains("invalid dialog")
    ));
    let edits = plugin(r#"{"type":"replace_selection","text":"x"}"#)?;
    assert!(matches!(
        edits.answer(&request("about"), answer()),
        Err(ExtensionError::InvalidResponse)
    ));
    // An answer may do what its command may do.
    assert!(matches!(
        edits.answer(&request("uppercase"), answer())?,
        CommandOutcome::Editor(CommandEffect::ReplaceSelection { .. })
    ));
    Ok(())
}

const TODO_LINT: &str =
    include_str!("../../../creso-extension-api/examples/todo_lint/extension.toml");

#[test]
fn language_tool_contributions_are_validated_with_the_manifest() -> Result<(), AddonError> {
    let text = TODO_LINT.replace("linux-x86_64", &host_platform());
    let manifest = parse_manifest(&text)?;
    assert_eq!(manifest.language_tools.len(), 1);
    for invalid in [
        text.replace("id = \"todo-lint\"", "id = \"\""),
        text.replace("files = [\"md\", \"txt\", \"language:rust\"]", "files = []"),
        text.replace("language:rust", "language:"),
        text.replace("text = \"full\"", "text = \"some\""),
        text.replace("kind = \"extension\"", "kind = \"editor\""),
        format!("{text}\n[[language_tools]]\nid = \"todo-lint\"\nfiles = [\"md\"]\n"),
    ] {
        assert!(parse_manifest(&invalid).is_err(), "{invalid}");
    }
    Ok(())
}

#[test]
fn every_supported_api_version_loads_and_others_say_why_not() -> Result<(), AddonError> {
    let with_api = |version: u32| {
        parse_manifest(&manifest().replace("api_version = 1", &format!("api_version = {version}")))
    };
    for version in SUPPORTED_EXTENSION_APIS {
        let manifest = with_api(version)?;
        assert_eq!(manifest.incompatibility(), None);
        manifest.check_compatibility()?;
    }
    let newer = with_api(SUPPORTED_EXTENSION_APIS.end() + 1)?;
    assert_eq!(newer.incompatibility(), Some(Incompatibility::NewerApi));
    assert!(matches!(
        newer.check_compatibility(),
        Err(AddonError::NeedsNewerEditor(_))
    ));
    assert_eq!(
        Incompatibility::NewerApi.message(),
        "Needs a newer CresoEdit."
    );
    let older = with_api(OLDEST_EXTENSION_API - 1)?;
    assert_eq!(older.incompatibility(), Some(Incompatibility::OlderApi));
    assert!(matches!(
        older.check_compatibility(),
        Err(AddonError::UnsupportedApi(0))
    ));
    assert!(
        Incompatibility::OlderApi
            .message()
            .contains("no longer supports")
    );
    Ok(())
}

const BROWSER: &str =
    include_str!("../../../creso-extension-api/examples/data_browser/extension.toml");

fn executable_checksum() -> Result<String, Box<dyn Error>> {
    use sha2::{Digest, Sha256};
    let bytes = fs::read(std::env::current_exe()?)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

#[test]
fn panel_packages_are_replaced_under_another_id_without_changing_the_app()
-> Result<(), Box<dyn Error>> {
    use crate::views::ViewKind;

    let dir = tempfile::tempdir()?;
    let store = AddonStore {
        directory: dir.path().join("store"),
        bundled_color: None,
    };
    let path = dir.path().join("panels.zip");
    let id = "third-party.panels";
    let text = BROWSER
        .replace("example.data-browser", id)
        .replace("linux-x86_64", &host_platform());
    let app = executable_checksum()?;
    for version in ["1.0.0", "1.1.0"] {
        let text = text.replace("version = \"1.0.0\"", &format!("version = \"{version}\""));
        fs::write(&path, archive(&text, Some(("plugin", version.as_bytes())))?)?;
        store.install_trusted_local(&path)?;
        let inventory = store.inventory()?;
        let addon = inventory
            .installed
            .iter()
            .find(|addon| addon.manifest.id == id)
            .ok_or("package not installed")?;
        assert_eq!(addon.manifest.version.to_string(), version);
        let Some(AddonRuntime::Extension(runtime)) = &addon.runtime else {
            return Err("extension not registered".into());
        };
        let kinds: Vec<(&str, ViewKind)> = runtime
            .views()
            .iter()
            .map(|view| (view.id.as_str(), view.kind))
            .collect();
        assert_eq!(
            kinds,
            [
                ("records", ViewKind::Panel),
                ("tasks", ViewKind::Panel),
                ("query", ViewKind::Panel)
            ]
        );
        assert_eq!(executable_checksum()?, app);
    }
    Ok(())
}
