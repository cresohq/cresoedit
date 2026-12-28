use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use super::super::tests::archive;
use super::super::{
    AddonError, AddonRuntime, AddonStore, CommandOutcome, InstalledAddon, host_platform,
};
use crate::editor_api::{CommandEffect, CommandRequest};

const ID: &str = "your-name.hello";

fn manifest(label: &str, keybinding: &str) -> String {
    format!(
        "id = \"{ID}\"\nname = \"Hello\"\ndescription = \"Says hello.\"\nversion = \"0.1.0\"\n\
         api_version = 1\nkind = \"extension\"\nplatform = \"macos-aarch64\"\n\
         dev_binary = \"target/debug/hello\"\n\n\
         [[commands]]\nid = \"first\"\nlabel = \"First\"\n\n\
         [[commands]]\nid = \"second\"\nlabel = \"Second\"\n\n\
         [[commands]]\nid = \"hello\"\nlabel = \"{label}\"\nkeybinding = \"{keybinding}\"\n"
    )
}

/// Writes a folder with `manifest` and, when `reply` is given, a built executable answering
/// every command with that message (and a line on stderr).
fn folder(root: &Path, manifest: &str, reply: Option<&str>) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(root.join("target/debug"))?;
    fs::write(root.join("extension.toml"), manifest)?;
    if let Some(reply) = reply {
        let binary = root.join("target/debug/hello");
        fs::write(
            &binary,
            format!(
                "#!/bin/sh\ncat > /dev/null\necho 'debug: {reply}' >&2\n\
                 echo '{{\"api_version\":1,\"payload\":{{\"type\":\"message\",\"text\":\"{reply}\"}}}}'\n"
            ),
        )?;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn store(root: &Path) -> AddonStore {
    AddonStore {
        directory: root.join("store"),
        bundled_color: None,
    }
}

fn find(store: &AddonStore) -> Result<Option<InstalledAddon>, AddonError> {
    Ok(store
        .inventory()?
        .installed
        .into_iter()
        .find(|addon| addon.manifest.id == ID))
}

fn run(addon: &InstalledAddon) -> Result<String, Box<dyn Error>> {
    let Some(AddonRuntime::Extension(runtime)) = &addon.runtime else {
        return Err("no runtime".into());
    };
    let request = CommandRequest {
        command: "hello",
        ..CommandRequest::default()
    };
    match runtime.run(&request)? {
        CommandOutcome::Editor(CommandEffect::Message { text }) => Ok(text),
        other => Err(format!("unexpected outcome {other:?}").into()),
    }
}

#[test]
fn development_folders_load_reload_and_are_remembered_until_removed() -> Result<(), Box<dyn Error>>
{
    let dir = tempfile::tempdir()?;
    let extension = dir.path().join("hello");
    folder(
        &extension,
        &manifest("Say Hello", "cmd-shift-h"),
        Some("hi"),
    )?;
    let store = store(dir.path());
    let added = store.add_development_folder(&extension)?;
    // The folder always runs on this machine, whatever the manifest's platform says.
    assert_eq!(added.platform, Some(host_platform()));

    let addon = find(&store)?.ok_or("not loaded")?;
    assert_eq!(addon.development, Some(extension.canonicalize()?));
    assert_eq!(run(&addon)?, "hi");
    let log = crate::logs::entries(ID);
    assert!(log.iter().any(|entry| entry.text == "debug: hi"), "{log:?}");

    // Reload: a new manifest and a new build are picked up by the next inventory.
    folder(
        &extension,
        &manifest("Say Hi", "cmd-shift-h"),
        Some("hello again"),
    )?;
    let reloaded = find(&store)?.ok_or("not reloaded")?;
    assert_eq!(
        reloaded.manifest.commands.get(2).map(|c| c.label.as_str()),
        Some("Say Hi")
    );
    assert_eq!(run(&reloaded)?, "hello again");

    // Adding it again changes nothing; a fresh store (a restart) still knows it.
    store.add_development_folder(&extension)?;
    assert_eq!(store.development_folders()?.len(), 1);
    assert!(find(&self::store(dir.path()))?.is_some());

    store.set_enabled(ID, false)?;
    assert!(find(&store)?.is_some_and(|addon| addon.runtime.is_none()));

    store.remove_development_folder(&extension.canonicalize()?)?;
    assert!(find(&store)?.is_none());
    assert!(extension.join("extension.toml").exists(), "files stay");
    crate::logs::clear(ID);
    Ok(())
}

#[test]
fn broken_folders_name_the_field_on_load_and_in_the_list() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let extension = dir.path().join("hello");
    let store = store(dir.path());

    folder(&extension, &manifest("Say Hello", "cmdd"), Some("hi"))?;
    let error = store
        .add_development_folder(&extension)
        .err()
        .map(|e| e.to_string());
    assert_eq!(
        error.as_deref(),
        Some("Invalid add-on: commands[2].keybinding: unknown key `cmdd`")
    );
    assert!(store.development_folders()?.is_empty(), "not remembered");

    // Not built yet.
    let unbuilt = dir.path().join("unbuilt");
    folder(&unbuilt, &manifest("Say Hello", "cmd-h"), None)?;
    let error = store
        .add_development_folder(&unbuilt)
        .err()
        .map(|e| e.to_string());
    assert!(
        error
            .as_deref()
            .is_some_and(|e| e.contains("dev_binary:") && e.contains("cargo build")),
        "{error:?}"
    );

    // A remembered folder that breaks later is listed with its error, so it can be fixed.
    folder(&extension, &manifest("Say Hello", "cmd-h"), Some("hi"))?;
    store.add_development_folder(&extension)?;
    folder(&extension, &manifest(" ", "cmd-h"), Some("hi"))?;
    let inventory = store.inventory()?;
    assert!(inventory.installed.is_empty());
    let broken = inventory.development_errors.first().ok_or("no error")?;
    assert_eq!(broken.folder, extension.canonicalize()?);
    assert_eq!(
        broken.error,
        "Invalid add-on: commands[2].label: use 1 to 100 bytes"
    );
    Ok(())
}

#[test]
fn an_installed_package_keeps_its_id() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let extension = dir.path().join("hello");
    let text = manifest("Say Hello", "cmd-h");
    folder(&extension, &text, Some("hi"))?;
    let store = store(dir.path());
    let package = text.replace("macos-aarch64", &host_platform());
    let zip = dir.path().join("hello.zip");
    fs::write(&zip, archive(&package, Some(("plugin", b"#!/bin/sh\n")))?)?;
    store.install_trusted_local(&zip)?;
    let error = store
        .add_development_folder(&extension)
        .err()
        .map(|e| e.to_string());
    assert!(
        error
            .as_deref()
            .is_some_and(|e| e.starts_with("Invalid add-on: id:")),
        "{error:?}"
    );
    Ok(())
}

#[test]
fn development_folders_only_load_extensions() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let extension = dir.path().join("hello");
    let text = manifest("Say Hello", "cmd-h").replace("kind = \"extension\"", "kind = \"editor\"");
    folder(&extension, &text, Some("hi"))?;
    let error = store(dir.path())
        .add_development_folder(&extension)
        .err()
        .map(|e| e.to_string());
    assert!(
        error
            .as_deref()
            .is_some_and(|e| e.starts_with("Invalid add-on: kind:")),
        "{error:?}"
    );
    Ok(())
}

/// The trust step cannot be skipped: reading a package for the trust dialog stores nothing,
/// and native code is stored only through the trusted paths.
#[test]
fn trust_comes_before_storing() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path());
    let package = manifest("Say Hello", "cmd-h").replace("macos-aarch64", &host_platform());
    let zip = dir.path().join("hello.zip");
    fs::write(&zip, archive(&package, Some(("plugin", b"#!/bin/sh\n")))?)?;

    let pending = store.prepare_local(&zip)?;
    assert_eq!(pending.manifest().id, ID);
    assert!(pending.source().is_none());
    assert!(
        find(&store)?.is_none(),
        "nothing is installed before the user trusts it"
    );
    assert!(matches!(
        store.install_local(&zip),
        Err(AddonError::NativeTrustRequired)
    ));
    assert!(find(&store)?.is_none());

    store.install_pending(pending)?;
    let installed = find(&store)?.ok_or("not installed")?;
    assert!(installed.source.is_none() && installed.development.is_none());

    // A package from a release remembers its repository until it is replaced or removed.
    let source = super::super::ReleaseSource {
        owner: "some-one".into(),
        repository: "creso-hello".into(),
    };
    store.store_archive(&fs::read(&zip)?, None, true, Some(&source))?;
    assert_eq!(find(&store)?.and_then(|addon| addon.source), Some(source));
    store.install_trusted_local(&zip)?;
    assert_eq!(find(&store)?.and_then(|addon| addon.source), None);
    assert!(matches!(
        store.prepare_update(ID),
        Err(AddonError::Invalid(_))
    ));
    store.remove(ID)?;
    assert!(find(&store)?.is_none());
    Ok(())
}

#[test]
fn a_damaged_release_source_only_stops_updates() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path());
    let package = manifest("Say Hello", "cmd-h").replace("macos-aarch64", &host_platform());
    let bytes = archive(&package, Some(("plugin", b"#!/bin/sh\n")))?;
    let source = super::super::ReleaseSource {
        owner: "some-one".into(),
        repository: "creso-hello".into(),
    };
    store.store_archive(&bytes, None, true, Some(&source))?;
    fs::write(store.marker(ID, "source"), "{\"owner\": \"some")?;

    let inventory = store.inventory()?;
    assert_eq!(inventory.errors, Vec::<String>::new());
    let addon = find(&store)?.ok_or("not loaded")?;
    assert!(addon.runtime.is_some());
    assert_eq!(addon.source, None);
    assert!(matches!(
        store.prepare_update(ID),
        Err(AddonError::Invalid("not installed from a GitHub release"))
    ));
    // Installing the release again repairs it.
    store.store_archive(&bytes, None, true, Some(&source))?;
    assert_eq!(find(&store)?.and_then(|addon| addon.source), Some(source));
    Ok(())
}
