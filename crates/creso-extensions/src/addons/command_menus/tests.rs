use std::error::Error;
use std::fs;

use creso_extension_api::extension::{FocusedFile, Target};

use super::super::package::{Package, parse_manifest};
use super::super::tests::archive;
use super::super::{AddonError, AddonRuntime, host_platform};
use super::{CommandPlacement, MenuLocation, binding};
use crate::editor_api::CommandRequest;
use crate::views::{ActiveFile, MenuTarget, WindowContext};

const EXAMPLE: &str =
    include_str!("../../../../creso-extension-api/examples/text_tools/extension.toml");

fn manifest() -> String {
    EXAMPLE.replace("macos-aarch64", &host_platform())
}

#[test]
fn shortcuts_map_cmd_to_the_main_modifier() {
    for (text, expected) in [
        ("cmd-shift-m", "secondary-shift-m"),
        ("ctrl-alt-up", "ctrl-alt-up"),
        ("alt-,", "alt-,"),
        ("cmd--", "secondary--"),
        ("f5", "f5"),
        ("shift-f12", "shift-f12"),
        ("cmd-k m", "secondary-k m"),
        ("cmd-k shift-enter", "secondary-k shift-enter"),
    ] {
        assert_eq!(binding(text).as_deref(), Ok(expected), "{text}");
    }
}

#[test]
fn invalid_shortcuts_are_rejected() {
    for text in [
        "",
        "m",
        "shift-m",
        "cmd-M",
        "cmd-ctrl-m",
        "cmd-cmd-m",
        "super-m",
        "cmd-",
        "cmd-shift",
        "cmd-k m n",
        "cmd-k  m",
        " cmd-m",
        "f0",
        "f25",
        "f05",
        "cmd-ü",
    ] {
        assert!(binding(text).is_err(), "{text:?}");
    }
}

#[test]
fn the_example_declares_menus_conditions_and_a_shortcut() -> Result<(), AddonError> {
    let manifest = parse_manifest(&manifest())?;
    let placements: Vec<_> = manifest.commands.iter().map(CommandPlacement::of).collect();
    let [count, uppercase, about, greet] = placements.as_slice() else {
        return Err(AddonError::Invalid("four commands expected"));
    };
    assert!(greet.keybinding.is_none() && !greet.in_menu(MenuLocation::Editor));
    assert!(count.in_menu(MenuLocation::Editor) && !count.in_menu(MenuLocation::Tab));
    assert_eq!(count.keybinding.as_deref(), Some("secondary-shift-alt-w"));
    assert!(about.in_menu(MenuLocation::Explorer) && about.in_menu(MenuLocation::Tab));

    let mut editor = WindowContext {
        active_file: Some(ActiveFile {
            path: "/p/a.md".into(),
            language: "markdown".into(),
        }),
        ..WindowContext::default()
    };
    assert!(!count.applies(&editor));
    editor.selection = true;
    assert!(count.applies(&editor) && !uppercase.applies(&editor));
    editor.target = Some(MenuTarget {
        path: "/p/a.rs".into(),
        is_folder: false,
        language: "rust".into(),
    });
    assert!(uppercase.applies(&editor));
    Ok(())
}

#[test]
fn invalid_placements_name_the_command() {
    let text = manifest();
    for (invalid, reason) in [
        (
            text.replace(
                "menus = [\"editor\"]\nwhen = [\"selection\"]",
                "menus = [\"sidebar\"]",
            ),
            "unknown variant",
        ),
        (
            text.replace(
                "menus = [\"explorer\", \"tab\"]",
                "menus = [\"tab\", \"tab\"]",
            ),
            "listed twice",
        ),
        (
            text.replace("cmd-shift-alt-w", "shift-w"),
            "needs cmd, ctrl, or alt",
        ),
        (
            text.replace("when = [\"selection\"]", "when = [\"selected\"]"),
            "unknown view condition",
        ),
        (
            text.replace(
                "when = [\"selection\"]",
                &format!("when = [{}]", ["\"file\""; 9].join(", ")),
            ),
            "too many conditions",
        ),
    ] {
        let error = parse_manifest(&invalid)
            .map(drop)
            .err()
            .map(|e| e.to_string());
        assert!(
            error.as_deref().is_some_and(|error| error.contains(reason)),
            "{reason}: {error:?}"
        );
    }
}

#[test]
fn only_extensions_place_commands() {
    let editor = "id = \"x.y\"\nname = \"Y\"\ndescription = \"d\"\nkind = \"editor\"\n\
        version = \"1.0.0\"\napi_version = 1\n\n[[commands]]\nid = \"a\"\nlabel = \"A\"\n";
    assert!(parse_manifest(editor).is_ok());
    for extra in [
        "menus = [\"tab\"]",
        "when = [\"file\"]",
        "keybinding = \"cmd-k\"",
    ] {
        assert!(
            parse_manifest(&format!("{editor}{extra}\n")).is_err(),
            "{extra}"
        );
    }
}

#[test]
fn the_menu_target_reaches_the_command() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let seen = dir.path().join("seen.json");
    #[cfg(windows)]
    let bytes = super::super::tests::windows_plugin(Some((&seen, false)))?;
    #[cfg(not(windows))]
    let script = format!(
        "#!/bin/sh\ncat > '{}'\nprintf '%s' '{{\"api_version\":1,\"payload\":{{\"type\":\"none\"}}}}'",
        seen.display()
    );
    #[cfg(not(windows))]
    let bytes = script.into_bytes();
    let package = Package::read(&archive(&manifest(), Some(("plugin", &bytes)))?)?;
    let AddonRuntime::Extension(plugin) = package.activate(None)? else {
        return Err("missing runtime".into());
    };
    plugin.run(&CommandRequest {
        command: "about",
        language: None,
        selection: None,
        target: Some(Target {
            path: "/p/notes".into(),
            is_folder: true,
        }),
        item: None,
        file: None,
    })?;
    let request: serde_json::Value = serde_json::from_slice(&fs::read(&seen)?)?;
    assert_eq!(
        request.pointer("/payload/target"),
        Some(&serde_json::json!({"path": "/p/notes", "is_folder": true}))
    );
    plugin.run(&CommandRequest {
        command: "about",
        language: None,
        selection: None,
        target: None,
        item: None,
        file: None,
    })?;
    let request: serde_json::Value = serde_json::from_slice(&fs::read(&seen)?)?;
    assert_eq!(request.pointer("/payload/target"), None);
    Ok(())
}

fn with_command(extra: &str) -> String {
    format!(
        "{}\n[[commands]]\nid = \"extra\"\nlabel = \"Extra\"\n{extra}\n",
        manifest()
    )
}

fn extra_placement(extra: &str) -> Result<CommandPlacement, AddonError> {
    let manifest = parse_manifest(&with_command(extra))?;
    manifest
        .commands
        .iter()
        .find(|command| command.id == "extra")
        .map(CommandPlacement::of)
        .ok_or(AddonError::Invalid("extra command missing"))
}

fn on_file(path: &str) -> WindowContext {
    WindowContext {
        active_file: Some(ActiveFile {
            path: path.into(),
            language: "plaintext".into(),
        }),
        ..WindowContext::default()
    }
}

#[test]
fn when_any_needs_one_of_its_conditions() -> Result<(), AddonError> {
    let sqlite = extra_placement(
        "menus = [\"explorer\"]\nwhen_any = [\"extension:sqlite\", \"extension:sqlite3\", \
         \"extension:db\", \"extension:db3\"]",
    )?;
    for name in ["/p/a.sqlite", "/p/a.sqlite3", "/p/a.DB", "/p/a.db3"] {
        assert!(sqlite.applies(&on_file(name)), "{name}");
    }
    assert!(!sqlite.applies(&on_file("/p/a.txt")));
    assert!(!sqlite.applies(&WindowContext::default()));
    assert!(sqlite.is_conditional());

    let both = extra_placement("when = [\"file\"]\nwhen_any = [\"extension:db\", \"selection\"]")?;
    assert!(both.applies(&on_file("/p/a.db")));
    assert!(!both.applies(&on_file("/p/a.txt")));
    assert!(!both.applies(&WindowContext {
        selection: true,
        ..WindowContext::default()
    }));
    assert!(!extra_placement("")?.is_conditional());
    Ok(())
}

#[test]
fn palette_and_when_any_are_checked() -> Result<(), AddonError> {
    let hidden = parse_manifest(&with_command("menus = [\"tab\"]\npalette = false"))?;
    assert!(
        hidden
            .commands
            .iter()
            .any(|c| c.id == "extra" && !c.palette)
    );
    assert!(
        parse_manifest(&manifest())?
            .commands
            .iter()
            .all(|c| c.palette)
    );
    for (extra, reason) in [
        ("palette = false", "needs menus"),
        ("when_any = [\"selected\"]", "unknown view condition"),
        (
            &format!("when_any = [{}]", ["\"file\""; 9].join(", ")),
            "too many conditions",
        ),
    ] {
        let error = parse_manifest(&with_command(extra))
            .err()
            .map(|e| e.to_string());
        assert!(
            error.as_deref().is_some_and(|error| error.contains(reason)),
            "{extra}: {error:?}"
        );
    }
    Ok(())
}

#[test]
fn only_extensions_use_the_new_command_keys() {
    let editor = "id = \"x.y\"\nname = \"Y\"\ndescription = \"d\"\nkind = \"editor\"\n\
        version = \"1.0.0\"\napi_version = 1\n\n[[commands]]\nid = \"a\"\nlabel = \"A\"\n";
    for extra in [
        "when_any = [\"file\"]",
        "palette = false",
        "focused_file = true",
    ] {
        assert!(
            parse_manifest(&format!("{editor}{extra}\n")).is_err(),
            "{extra}"
        );
    }
}

#[test]
fn the_focused_file_reaches_only_commands_that_declare_it() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let seen = dir.path().join("seen.json");
    #[cfg(windows)]
    let bytes = super::super::tests::windows_plugin(Some((&seen, false)))?;
    #[cfg(not(windows))]
    let script = format!(
        "#!/bin/sh\ncat > '{}'\nprintf '%s' '{{\"api_version\":1,\"payload\":{{\"type\":\"none\"}}}}'",
        seen.display()
    );
    let text = format!("{}focused_file = true\n", with_command("")).replace(
        "label = \"Extra\"\n\nfocused_file",
        "label = \"Extra\"\nfocused_file",
    );
    #[cfg(not(windows))]
    let bytes = script.into_bytes();
    let package = Package::read(&archive(&text, Some(("plugin", &bytes)))?)?;
    let AddonRuntime::Extension(plugin) = package.activate(None)? else {
        return Err("missing runtime".into());
    };
    for (command, expected) in [
        (
            "extra",
            Some(serde_json::json!({"path": "/p/a.db", "language": "plaintext"})),
        ),
        ("about", None),
    ] {
        plugin.run(&CommandRequest {
            command,
            language: None,
            selection: None,
            target: None,
            item: None,
            file: Some(FocusedFile {
                path: "/p/a.db".into(),
                language: "plaintext".into(),
            }),
        })?;
        let request: serde_json::Value = serde_json::from_slice(&fs::read(&seen)?)?;
        assert_eq!(
            request.pointer("/payload/file"),
            expected.as_ref(),
            "{command}"
        );
    }
    Ok(())
}
