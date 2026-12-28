use std::os::unix::fs::{PermissionsExt, symlink};

use super::*;

/// A document sidebar with `credential_help` whose executable is `script`.
fn credential_sidebar(script: &'static str) -> Result<Extension, Box<dyn std::error::Error>> {
    let manifest: crate::addons::AddonManifest = toml::from_str(
        r#"
id = "creso.joplin"
name = "Joplin"
description = "Notes"
version = "2.0.0"
api_version = 1
kind = "extension"
platform = "macos-aarch64"
document_search = "Search notes"
document_icon = "notebook"
credential_help = "Copy the token from Joplin."
"#,
    )?;
    let binary = NativeBinary::new(crate::native_binary::Source::Bytes(Arc::from(
        script.as_bytes(),
    )));
    Ok(Extension::sidebar(
        &manifest,
        "Search notes".into(),
        Arc::new(Runner::new(&manifest, Arc::new(binary), None)),
    ))
}

fn list() -> Action {
    Action::list(None, String::new(), 1)
}

/// Answers a listing only when the request carries `existing-token`.
const NEEDS_TOKEN: &str = r#"#!/bin/sh
case "$(cat)" in
  *'"secret":"existing-token"'*) printf '%s' '{"api_version":1,"payload":{"type":"documents","response":{"type":"list","items":[],"has_more":false}}}' ;;
  *) printf '%s' '{"api_version":1,"payload":{"type":"documents","response":{"type":"error","message":"Enter your token","needs_credentials":true}}}' ;;
esac
"#;

#[test]
fn document_sidebars_receive_the_stored_credential() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let store = ExtensionStore::new(dir.path());
    let extension = credential_sidebar(NEEDS_TOKEN)?;
    assert_eq!(extension.icon, ExtensionIcon::Notebook);
    assert!(matches!(
        store.call(&extension, list()),
        Err(ExtensionError::Credentials(_))
    ));
    // A token stored by an earlier version keeps working.
    fs::create_dir(&store.credentials)?;
    fs::write(store.credentials.join(&extension.id), "existing-token")?;
    assert!(matches!(
        store.call(&extension, list())?,
        Response::List { .. }
    ));
    Ok(())
}

#[test]
fn rejected_credentials_ask_again_and_accepted_ones_are_stored()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let store = ExtensionStore::new(dir.path());
    let extension = credential_sidebar(NEEDS_TOKEN)?;
    assert!(matches!(
        store.connect(&extension, "wrong"),
        Err(ExtensionError::Credentials(message)) if message == "Enter your token"
    ));
    assert!(!store.credentials.join(&extension.id).exists());
    assert!(matches!(
        store.connect(&extension, "existing-token")?,
        Response::List { .. }
    ));
    assert_eq!(
        fs::read_to_string(store.credentials.join(&extension.id))?,
        "existing-token"
    );
    // The token is a secret: other users of this machine must not read it.
    let mode = fs::metadata(store.credentials.join(&extension.id))?
        .permissions()
        .mode();
    assert_eq!(mode & 0o077, 0, "{mode:o}");
    Ok(())
}

#[test]
fn discovers_and_runs_a_package_while_reporting_invalid_packages()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let store = ExtensionStore::new(dir.path());
    let package = store.ensure_folder()?.join("example.notes");
    fs::create_dir(&package)?;
    fs::write(
        package.join(MANIFEST),
        "id = 'example.notes'\nname = 'Notes'\napi_version = 1\nexecutable = 'run'",
    )?;
    let executable = package.join("run");
    fs::write(
        &executable,
        "#!/bin/sh\ncat >/dev/null\nprintf '%s' '{\"type\":\"list\",\"items\":[]}'\n",
    )?;
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700))?;
    let invalid = store.ensure_folder()?.join("example.invalid");
    fs::create_dir(&invalid)?;
    fs::write(
        invalid.join(MANIFEST),
        "id = 'example.invalid'\nname = 'Invalid'\napi_version = 1\nexecutable = 'run'",
    )?;
    symlink(&executable, invalid.join("run"))?;
    let catalog = store.discover()?;
    assert_eq!(catalog.errors.len(), 1);
    let [extension] = catalog.extensions.as_slice() else {
        return Err("Expected one valid extension".into());
    };
    let response = store.call(extension, Action::list(None, String::new(), 1))?;
    assert!(matches!(response, Response::List { items, has_more: false } if items.is_empty()));
    Ok(())
}
