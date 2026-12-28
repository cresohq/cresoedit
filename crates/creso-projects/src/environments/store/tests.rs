use std::error::Error;
use std::fs;
use std::path::Path;

use super::*;
use crate::environments::LaunchTarget;

type TestResult = Result<(), Box<dyn Error>>;

fn sample() -> (EnvironmentSet, String) {
    let mut set = EnvironmentSet::default();
    let staging = set.add_with_vars(
        "Staging",
        vec![
            EnvVar::new("API_URL", "https://staging"),
            EnvVar::secret("TOKEN", "hunter2"),
        ],
    );
    set.add("Production");
    set.select(Some(&staging)).ok();
    (set, staging)
}

#[test]
fn round_trips_definitions_secrets_and_selection() -> TestResult {
    let base = tempfile::tempdir()?;
    let store = EnvironmentStore::in_base(base.path(), Path::new("/work/app"));
    assert_eq!(store.load()?, EnvironmentSet::default());

    let (set, staging) = sample();
    store.save(&set)?;
    let restored = store.load()?;
    assert_eq!(restored, set);
    assert_eq!(restored.active.as_deref(), Some(staging.as_str()));
    assert_eq!(
        restored.launch_vars(LaunchTarget::Terminal),
        vec![
            ("API_URL".to_owned(), "https://staging".to_owned()),
            ("TOKEN".to_owned(), "hunter2".to_owned()),
        ]
    );
    Ok(())
}

#[test]
fn secret_values_stay_out_of_the_definitions_file() -> TestResult {
    let base = tempfile::tempdir()?;
    let store = EnvironmentStore::in_base(base.path(), Path::new("/work/app"));
    store.save(&sample().0)?;
    let definitions = fs::read_to_string(store.dir().join(DEFINITIONS_FILE))?;
    assert!(!definitions.contains("hunter2"));
    assert!(definitions.contains("TOKEN"));
    let secrets = fs::read_to_string(store.dir().join(SECRETS_FILE))?;
    assert!(secrets.contains("hunter2"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(store.dir().join(SECRETS_FILE))?
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0, "secrets file must be owner-only");
        let dir_mode = fs::metadata(store.dir())?.permissions().mode();
        assert_eq!(dir_mode & 0o077, 0, "folder must be owner-only");
    }

    // Without secrets the secrets file is removed.
    let mut set = sample().0;
    for env in &mut set.environments {
        env.vars.retain(|var| !var.secret);
    }
    store.save(&set)?;
    assert!(!store.dir().join(SECRETS_FILE).exists());
    Ok(())
}

#[test]
fn projects_are_isolated() -> TestResult {
    let base = tempfile::tempdir()?;
    let first = EnvironmentStore::in_base(base.path(), Path::new("/work/app"));
    let second = EnvironmentStore::in_base(base.path(), Path::new("/other/app"));
    assert_ne!(first.dir(), second.dir());
    first.save(&sample().0)?;
    assert!(second.load()?.is_empty());
    assert!(!first.load()?.is_empty());
    Ok(())
}

#[test]
fn unknown_selection_falls_back_to_inherited_and_invalid_sets_are_refused() -> TestResult {
    let base = tempfile::tempdir()?;
    let store = EnvironmentStore::in_base(base.path(), Path::new("/work/app"));
    fs::create_dir_all(store.dir())?;
    fs::write(
        store.dir().join(DEFINITIONS_FILE),
        r##"{"active":"env-9","environments":[{"id":"env-1","name":"Dev","color":"#3B82F6","vars":[{"key":"A","value":"1"}]}]}"##,
    )?;
    let set = store.load()?;
    assert!(set.active.is_none());
    let dev = set.get("env-1").ok_or("missing")?;
    assert_eq!(dev.targets, LaunchTargets::default());

    let mut invalid = set.clone();
    if let Some(env) = invalid.environments.first_mut() {
        env.vars.push(EnvVar::new("A", "dup"));
    }
    assert!(matches!(
        store.save(&invalid),
        Err(StoreError::Invalid(EnvironmentError::DuplicateKey(_)))
    ));
    assert_eq!(store.load()?, set);

    fs::write(store.dir().join(DEFINITIONS_FILE), "not json")?;
    assert!(matches!(store.load(), Err(StoreError::Parse(_))));
    Ok(())
}

#[test]
fn definitions_stay_as_they_were_when_the_secrets_cannot_be_written() -> TestResult {
    let base = tempfile::tempdir()?;
    let store = EnvironmentStore::in_base(base.path(), Path::new("/work/app"));
    let (mut set, staging) = sample();
    store.save(&set)?;
    let before = fs::read(store.dir().join(DEFINITIONS_FILE))?;

    // A folder in place of the file: it cannot be replaced.
    fs::remove_file(store.dir().join(SECRETS_FILE))?;
    fs::create_dir(store.dir().join(SECRETS_FILE))?;
    assert_eq!(set.remove(&staging), Ok(()));
    set.add_with_vars("Other", vec![EnvVar::secret("KEY", "new")]);
    assert!(matches!(store.save(&set), Err(StoreError::Io(_))));
    assert_eq!(fs::read(store.dir().join(DEFINITIONS_FILE))?, before);
    Ok(())
}

/// Empty secrets instead of an error would be saved over the real ones.
#[test]
fn a_damaged_secrets_file_is_an_error_and_not_a_set_without_secrets() -> TestResult {
    let base = tempfile::tempdir()?;
    let store = EnvironmentStore::in_base(base.path(), Path::new("/work/app"));
    store.save(&sample().0)?;
    fs::write(store.dir().join(SECRETS_FILE), "{\"env-1\": ")?;
    assert!(matches!(store.load(), Err(StoreError::Parse(_))));
    Ok(())
}
