use std::error::Error;
use std::path::Path;

use super::{Changes, Integrations, UNINSTALL_KEY, apply, register_uninstall, remove_all};
use crate::registry::{FileRegistry, Registry, Value};

const DIR: &str = r"C:\Users\Ünïcode User\AppData\Local\Programs\CresoEdit";
const FOLDER_COMMAND: &str = r"Software\Classes\Directory\shell\CresoEdit\command";

fn path_of(registry: &dyn Registry) -> Result<Option<String>, Box<dyn Error>> {
    Ok(registry
        .get("Environment", "Path")?
        .and_then(|value| value.text().map(str::to_owned)))
}

#[test]
fn opt_ins_are_added_and_removed_without_touching_other_entries() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let mut registry = FileRegistry::open(&temp.path().join("registry.json"))?;
    registry.set(
        "Environment",
        "Path",
        &Value::ExpandSz(r"%USERPROFILE%\go\bin;C:\Tools".into()),
    )?;
    let dir = Path::new(DIR);
    let mut changes = Changes::default();
    register_uninstall(&mut registry, &mut changes, dir, "3.6.0")?;
    apply(
        &mut registry,
        &mut changes,
        dir,
        Integrations {
            explorer: true,
            path: true,
        },
    )?;
    assert_eq!(
        path_of(&registry)?.as_deref(),
        Some(
            r"%USERPROFILE%\go\bin;C:\Tools;C:\Users\Ünïcode User\AppData\Local\Programs\CresoEdit\bin"
        )
    );
    assert_eq!(
        registry
            .get(FOLDER_COMMAND, "")?
            .as_ref()
            .and_then(Value::text),
        Some(r#""C:\Users\Ünïcode User\AppData\Local\Programs\CresoEdit\cresoedit.exe" "%1""#)
    );
    assert_eq!(
        registry
            .get(UNINSTALL_KEY, "UninstallString")?
            .as_ref()
            .and_then(Value::text),
        Some(
            r#""C:\Users\Ünïcode User\AppData\Local\Programs\CresoEdit\uninstall.exe" uninstall --pause"#
        )
    );

    // The user edits PATH afterwards; removal keeps that edit.
    let edited = format!("D:\\New;{}", path_of(&registry)?.unwrap_or_default());
    registry.set("Environment", "Path", &Value::ExpandSz(edited))?;
    remove_all(&mut registry, &mut Changes::default(), dir)?;
    assert_eq!(
        path_of(&registry)?.as_deref(),
        Some(r"D:\New;%USERPROFILE%\go\bin;C:\Tools")
    );
    assert_eq!(registry.get(FOLDER_COMMAND, "")?, None);
    assert_eq!(registry.get(UNINSTALL_KEY, "DisplayName")?, None);
    Ok(())
}

#[test]
fn entries_of_another_install_folder_are_left_alone() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let mut registry = FileRegistry::open(&temp.path().join("registry.json"))?;
    let other = Path::new(r"D:\Portable\CresoEdit");
    register_uninstall(&mut registry, &mut Changes::default(), other, "3.5.0")?;
    apply(
        &mut registry,
        &mut Changes::default(),
        other,
        Integrations {
            explorer: true,
            path: true,
        },
    )?;
    let before = std::fs::read_to_string(temp.path().join("registry.json"))?;
    remove_all(&mut registry, &mut Changes::default(), Path::new(DIR))?;
    assert_eq!(
        std::fs::read_to_string(temp.path().join("registry.json"))?,
        before
    );
    Ok(())
}

#[test]
fn restoring_puts_every_value_back() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("registry.json");
    let mut registry = FileRegistry::open(&file)?;
    let old = Path::new(r"D:\Old\CresoEdit");
    register_uninstall(&mut registry, &mut Changes::default(), old, "3.5.0")?;
    apply(
        &mut registry,
        &mut Changes::default(),
        old,
        Integrations {
            explorer: true,
            path: false,
        },
    )?;
    registry.set("Environment", "Path", &Value::Sz(r"C:\Only".into()))?;
    let before = std::fs::read_to_string(&file)?;

    let mut changes = Changes::default();
    let dir = Path::new(DIR);
    register_uninstall(&mut registry, &mut changes, dir, "3.6.0")?;
    apply(
        &mut registry,
        &mut changes,
        dir,
        Integrations {
            explorer: true,
            path: true,
        },
    )?;
    assert_ne!(std::fs::read_to_string(&file)?, before);
    assert_eq!(
        registry.get("Environment", "Path")?,
        Some(Value::Sz(
            r"C:\Only;C:\Users\Ünïcode User\AppData\Local\Programs\CresoEdit\bin".into()
        )),
        "a REG_SZ PATH keeps its kind"
    );
    changes.restore(&mut registry)?;
    assert_eq!(std::fs::read_to_string(&file)?, before);
    Ok(())
}
