use std::error::Error;

use super::{FileRegistry, Registry, Value};

#[test]
fn values_survive_reopening_and_ignore_case() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("registry.json");
    let mut registry = FileRegistry::open(&file)?;
    assert_eq!(registry.get("Environment", "Path")?, None);
    registry.set(
        r"Software\Classes\*\shell\CresoEdit",
        "",
        &Value::Sz("Open".into()),
    )?;
    registry.set(
        "Environment",
        "Path",
        &Value::ExpandSz(r"%USERPROFILE%\bin".into()),
    )?;
    registry.set(r"Software\X", "NoModify", &Value::Dword(1))?;

    let reopened = FileRegistry::open(&file)?;
    assert_eq!(
        reopened.get("environment", "PATH")?,
        Some(Value::ExpandSz(r"%USERPROFILE%\bin".into()))
    );
    assert_eq!(
        reopened
            .get(r"software\classes\*\SHELL\cresoedit", "")?
            .as_ref()
            .and_then(Value::text),
        Some("Open")
    );
    assert_eq!(
        reopened.get(r"Software\X", "NoModify")?,
        Some(Value::Dword(1))
    );
    Ok(())
}

#[test]
fn only_empty_keys_are_deleted() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let mut registry = FileRegistry::open(&temp.path().join("registry.json"))?;
    let key = r"Software\Classes\Directory\shell\CresoEdit";
    registry.set(key, "", &Value::Sz("a".into()))?;
    registry.set(&format!(r"{key}\command"), "", &Value::Sz("b".into()))?;
    registry.set(&format!("{key}or"), "", &Value::Sz("other".into()))?;
    assert!(registry.key_exists(key)? && registry.key_exists(r"Software\Classes")?);
    assert!(!registry.key_exists(r"Software\Missing")?);

    registry.delete_value(key, "")?;
    registry.delete_empty_key(key)?;
    assert!(registry.key_exists(key)?, "a key with a subkey stays");
    registry.delete_empty_key(&format!(r"{key}\command"))?;
    assert!(
        registry.key_exists(&format!(r"{key}\command"))?,
        "a key with a value stays"
    );
    registry.delete_value(&format!(r"{key}\command"), "")?;
    registry.delete_empty_key(&format!(r"{key}\command"))?;
    registry.delete_empty_key(key)?;
    assert!(!registry.key_exists(key)?);
    registry.delete_empty_key(r"Software\Missing")?;
    registry.delete_value("Environment", "Missing")?;
    assert_eq!(
        registry.get(&format!("{key}or"), "")?,
        Some(Value::Sz("other".into()))
    );
    Ok(())
}

#[test]
fn a_damaged_file_is_an_error_not_an_empty_registry() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("registry.json");
    std::fs::write(&file, "{ not json")?;
    assert!(FileRegistry::open(&file).is_err());
    Ok(())
}

#[test]
fn a_failed_save_keeps_the_values_the_file_has() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("registry.json");
    let mut registry = FileRegistry::open(&file)?;
    registry.set("Environment", "Path", &Value::Sz("before".into()))?;
    // Something takes the file's place: the rename of the new content over it fails.
    std::fs::remove_file(&file)?;
    std::fs::create_dir(&file)?;
    std::fs::write(file.join("keep"), "")?;
    assert!(
        registry
            .set("Environment", "Path", &Value::Sz("after".into()))
            .is_err()
    );
    assert!(registry.delete_value("Environment", "Path").is_err());
    assert_eq!(
        registry.get("Environment", "Path")?,
        Some(Value::Sz("before".into()))
    );
    Ok(())
}
