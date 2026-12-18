use super::{
    TEMPLATE_EMPTY, TEMPLATE_GO, TEMPLATE_NODE, TEMPLATE_PYTHON, TEMPLATE_RUST, UserTemplates,
    apply_template, builtin_templates, detect_template, find_template, is_builtin, is_modified,
    sync_template, template_label,
};
use crate::settings::{AppliedTemplate, EnvVar, PilotSettings};

fn var(key: &str, value: &str) -> EnvVar {
    EnvVar {
        key: key.to_owned(),
        value: value.to_owned(),
    }
}

fn rust_env() -> Vec<EnvVar> {
    vec![var("CARGO_TARGET_DIR", "{project}/target/pilot-{slot}")]
}

fn sync(settings: &mut PilotSettings, user: &UserTemplates, first_open: bool) -> bool {
    sync_template(
        settings,
        &builtin_templates(),
        user,
        Some(TEMPLATE_NODE),
        first_open,
    )
}

#[test]
fn builtins_are_stable_and_rust_has_one_folder_per_slot() {
    let builtins = builtin_templates();
    let ids: Vec<&str> = builtins.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            TEMPLATE_RUST,
            TEMPLATE_NODE,
            TEMPLATE_PYTHON,
            TEMPLATE_GO,
            TEMPLATE_EMPTY
        ]
    );
    let user = UserTemplates::default();
    assert_eq!(
        find_template(&builtins, &user, TEMPLATE_RUST).map(|t| t.env.clone()),
        Some(rust_env())
    );
    assert!(is_builtin(TEMPLATE_GO) && !is_builtin("user-go"));
}

#[test]
fn detection_prefers_rust_then_go_python_node() {
    assert_eq!(
        detect_template(&["package.json", "Cargo.toml"]),
        TEMPLATE_RUST
    );
    assert_eq!(detect_template(&["package.json", "go.mod"]), TEMPLATE_GO);
    assert_eq!(
        detect_template(&["package.json", "requirements.txt"]),
        TEMPLATE_PYTHON
    );
    assert_eq!(detect_template(&["setup.py"]), TEMPLATE_PYTHON);
    assert_eq!(detect_template(&["pyproject.toml"]), TEMPLATE_PYTHON);
    assert_eq!(detect_template(&["package.json"]), TEMPLATE_NODE);
    assert_eq!(detect_template(&["README.md"]), TEMPLATE_EMPTY);
    assert_eq!(detect_template(&[]), TEMPLATE_EMPTY);
}

#[test]
fn applying_copies_the_variables_and_editing_marks_it_modified() {
    let builtins = builtin_templates();
    let user = UserTemplates::default();
    let mut settings = PilotSettings::default();
    assert!(!is_modified(&settings));
    assert_eq!(template_label(&settings, &builtins, &user), None);
    if let Some(rust) = find_template(&builtins, &user, TEMPLATE_RUST) {
        apply_template(&mut settings, rust);
    }
    assert_eq!(settings.env, rust_env());
    assert!(!is_modified(&settings));
    assert_eq!(
        template_label(&settings, &builtins, &user).as_deref(),
        Some("Rust")
    );
    settings.env.push(var("RUST_LOG", "info"));
    assert!(is_modified(&settings));
    assert_eq!(
        template_label(&settings, &builtins, &user).as_deref(),
        Some("Rust (modified)")
    );
}

#[test]
fn first_open_applies_the_detected_template() {
    let mut settings = PilotSettings {
        env: vec![var("A", "b")],
        ..PilotSettings::default()
    };
    assert!(sync(&mut settings, &UserTemplates::default(), true));
    assert_eq!(
        settings.template.as_ref().map(|t| t.id.as_str()),
        Some(TEMPLATE_NODE)
    );
    assert_eq!(settings.env.len(), 0);
}

#[test]
fn existing_projects_without_a_template() {
    let user = UserTemplates::default();
    // Empty variables get the detected template.
    let mut empty = PilotSettings::default();
    assert!(sync(&mut empty, &user, false));
    assert_eq!(
        empty.template.map(|t| t.id),
        Some(String::from(TEMPLATE_NODE))
    );
    // The old recommendation becomes the Rust template (whatever was detected).
    let mut legacy = PilotSettings {
        env: vec![var(" CARGO_TARGET_DIR ", " {project}/target ")],
        ..PilotSettings::default()
    };
    assert!(sync(&mut legacy, &user, false));
    assert_eq!(legacy.env, rust_env());
    assert_eq!(
        legacy.template.map(|t| t.id),
        Some(String::from(TEMPLATE_RUST))
    );
    // Anything else is custom and stays untouched.
    for env in [
        vec![var("CARGO_TARGET_DIR", "{project}/target2")],
        vec![var("CARGO_TARGET_DIR", "{project}/target"), var("A", "b")],
    ] {
        let mut custom = PilotSettings {
            env: env.clone(),
            ..PilotSettings::default()
        };
        assert!(!sync(&mut custom, &user, false));
        assert_eq!(custom.env, env);
        assert_eq!(custom.template, None);
    }
}

#[test]
fn unmodified_templates_follow_updates_and_edited_ones_stay() {
    let user = UserTemplates::default();
    let old = vec![var("CARGO_TARGET_DIR", "{project}/target")];
    let outdated = || PilotSettings {
        env: old.clone(),
        template: Some(AppliedTemplate {
            id: String::from(TEMPLATE_RUST),
            applied_env: old.clone(),
        }),
        ..PilotSettings::default()
    };
    let mut follows = outdated();
    assert!(sync(&mut follows, &user, false));
    assert_eq!(follows.env, rust_env());
    // Up to date: nothing to save.
    assert!(!sync(&mut follows, &user, false));
    let mut edited = outdated();
    edited.env.push(var("A", "b"));
    let before = edited.clone();
    assert!(!sync(&mut edited, &user, false));
    assert_eq!(edited, before);
    // A deleted template leaves the variables as they are.
    let mut gone = outdated();
    if let Some(applied) = gone.template.as_mut() {
        applied.id = String::from("user-deleted");
    }
    let before = gone.clone();
    assert!(!sync(&mut gone, &user, false));
    assert_eq!(gone, before);
}

#[test]
fn user_templates_are_followed_too() {
    let mut user = UserTemplates::default();
    user.templates.push(super::EnvTemplate {
        id: String::from("user-mine"),
        name: String::from("Mine"),
        env: vec![var("X", "2")],
    });
    let mut settings = PilotSettings {
        env: vec![var("X", "1")],
        template: Some(AppliedTemplate {
            id: String::from("user-mine"),
            applied_env: vec![var("X", "1")],
        }),
        ..PilotSettings::default()
    };
    assert!(sync(&mut settings, &user, false));
    assert_eq!(settings.env, vec![var("X", "2")]);
}

#[test]
fn a_project_linked_to_a_deleted_template_keeps_its_variables() -> Result<(), super::TemplateError>
{
    let mut user = UserTemplates::default();
    let foo = |value: &str| super::TemplateOp::SaveAs {
        name: String::from("Foo"),
        env: vec![var("FOO", value)],
    };
    let first = user.apply(foo("old"))?.unwrap_or_default();
    let mut settings = PilotSettings::default();
    if let Some(template) = find_template(&builtin_templates(), &user, &first).cloned() {
        apply_template(&mut settings, &template);
    }
    user.apply(super::TemplateOp::Delete { id: first })?;
    // A new template with the same name gets another id: the project is not re-applied.
    user.apply(foo("new"))?;
    let before = settings.clone();
    assert!(!sync(&mut settings, &user, false));
    assert_eq!(settings, before);
    assert_eq!(settings.env, vec![var("FOO", "old")]);
    Ok(())
}

#[test]
fn without_detection_new_and_empty_settings_stay_unlinked() {
    let builtins = builtin_templates();
    let user = UserTemplates::default();
    let mut fresh = PilotSettings::default();
    assert!(!sync_template(&mut fresh, &builtins, &user, None, true));
    assert!(!sync_template(&mut fresh, &builtins, &user, None, false));
    assert_eq!(fresh, PilotSettings::default());
    // The old Cargo recommendation still moves to the Rust template.
    let mut legacy = PilotSettings {
        env: vec![var("CARGO_TARGET_DIR", "{project}/target")],
        ..PilotSettings::default()
    };
    assert!(sync_template(&mut legacy, &builtins, &user, None, false));
    assert_eq!(legacy.env, rust_env());
}
