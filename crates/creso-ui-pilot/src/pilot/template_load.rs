//! Brings a project's environment template up to date when its Pilot settings are loaded.
//!
//! Runs once per project, on the background executor, the first time the Pilot is opened or
//! started: it lists the project root's file names, picks the matching built-in template, and
//! applies [`sync_template`]'s rules (new projects get the detected template, unchanged
//! templates follow their newest version). Edited variables are never touched.
//!
//! A project without a settings file gets the template in memory only: nothing is written
//! until the first real save, so opening the Pilot (or a Companion sync) leaves projects that
//! never used it alone.

use std::path::Path;

use creso_pilot::{
    PilotSettings, PilotStore, StoreError, UserTemplates, builtin_templates, detect_template,
    sync_template,
};

/// Loads the project's settings (defaults when there are none yet) and syncs their template
/// with the user's templates at `templates`; saves them when the sync changed an existing
/// settings file. Runs on the background executor.
pub(super) fn load_synced_settings(
    store: &PilotStore,
    project: &Path,
    templates: &Path,
) -> Result<PilotSettings, StoreError> {
    let loaded = store.load_settings()?;
    let first_open = loaded.is_none();
    let mut settings = loaded.unwrap_or_default();
    // `None` when the folder cannot be listed (e.g. a remote project): detect on a later load.
    let names = root_file_names(project);
    let detected = names.as_ref().map(|names| {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        detect_template(&names)
    });
    let user = UserTemplates::load(templates).unwrap_or_else(|err| {
        tracing::warn!(%err, "Creso Pilot could not read the templates");
        UserTemplates::default()
    });
    let changed = sync_template(
        &mut settings,
        &builtin_templates(),
        &user,
        detected,
        first_open,
    );
    if changed
        && !first_open
        && let Err(err) = store.save_settings(&settings)
    {
        tracing::warn!(%err, "Creso Pilot could not save the synced template");
    }
    Ok(settings)
}

/// File and folder names directly in `project`, or `None` when it cannot be listed.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn root_file_names(project: &Path) -> Option<Vec<String>> {
    let entries = std::fs::read_dir(project).ok()?;
    Some(
        entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use creso_pilot::templates::TEMPLATE_RUST;
    use creso_pilot::{EnvVar, PilotSettings, PilotStore};

    use super::load_synced_settings;

    #[test]
    fn a_new_rust_project_gets_the_rust_template() -> Result<(), Box<dyn Error>> {
        let project = tempfile::tempdir()?;
        std::fs::write(project.path().join("Cargo.toml"), "[package]\n")?;
        let pilot = tempfile::tempdir()?;
        let store = PilotStore::in_base(pilot.path(), project.path());
        let templates = pilot.path().join("templates.json");
        let settings = load_synced_settings(&store, project.path(), &templates)?;
        assert_eq!(
            settings.template.as_ref().map(|t| t.id.as_str()),
            Some(TEMPLATE_RUST)
        );
        assert_eq!(
            store.load_settings()?,
            None,
            "not written before the first save"
        );
        Ok(())
    }

    #[test]
    fn an_unreadable_project_gets_no_template_yet() -> Result<(), Box<dyn Error>> {
        let pilot = tempfile::tempdir()?;
        let project = pilot.path().join("missing");
        let store = PilotStore::in_base(pilot.path(), &project);
        let settings = load_synced_settings(&store, &project, &pilot.path().join("t.json"))?;
        assert_eq!(settings, PilotSettings::default());
        Ok(())
    }

    #[test]
    #[expect(
        clippy::literal_string_with_formatting_args,
        reason = "`{project}` is a settings placeholder, not a format argument"
    )]
    fn an_existing_legacy_file_is_migrated_and_saved() -> Result<(), Box<dyn Error>> {
        let project = tempfile::tempdir()?;
        let pilot = tempfile::tempdir()?;
        let store = PilotStore::in_base(pilot.path(), project.path());
        let legacy = PilotSettings {
            env: vec![EnvVar {
                key: String::from("CARGO_TARGET_DIR"),
                value: String::from("{project}/target"),
            }],
            ..PilotSettings::default()
        };
        store.save_settings(&legacy)?;
        let settings = load_synced_settings(&store, project.path(), &pilot.path().join("t.json"))?;
        assert_eq!(
            settings.template.as_ref().map(|t| t.id.as_str()),
            Some(TEMPLATE_RUST)
        );
        assert_eq!(store.load_settings()?, Some(settings));
        Ok(())
    }

    #[test]
    fn edited_variables_stay_untouched() -> Result<(), Box<dyn Error>> {
        let project = tempfile::tempdir()?;
        std::fs::write(project.path().join("Cargo.toml"), "[package]\n")?;
        let pilot = tempfile::tempdir()?;
        let store = PilotStore::in_base(pilot.path(), project.path());
        let templates = pilot.path().join("templates.json");
        let custom = PilotSettings {
            env: vec![EnvVar {
                key: String::from("MY_VAR"),
                value: String::from("1"),
            }],
            ..PilotSettings::default()
        };
        store.save_settings(&custom)?;
        let settings = load_synced_settings(&store, project.path(), &templates)?;
        assert_eq!(settings, custom);
        Ok(())
    }
}
