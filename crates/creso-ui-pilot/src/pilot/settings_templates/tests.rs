use creso_pilot::{
    AppliedTemplate, EnvTemplate, EnvVar, PilotSettings, UserTemplates, apply_template,
    builtin_templates,
};

use creso_pilot::templates::TEMPLATE_RUST;

use super::{
    can_save_as, link_saved, linked_own_template, select_label, template_choices, unlink_deleted,
};

fn var(key: &str, value: &str) -> EnvVar {
    EnvVar {
        key: key.to_owned(),
        value: value.to_owned(),
    }
}

fn own(id: &str, name: &str, env: Vec<EnvVar>) -> EnvTemplate {
    EnvTemplate {
        id: id.to_owned(),
        name: name.to_owned(),
        env,
    }
}

fn user_with(templates: Vec<EnvTemplate>) -> UserTemplates {
    UserTemplates {
        templates,
        next_seq: 0,
    }
}

#[test]
fn choices_list_builtins_first_then_own_templates() {
    let builtins = builtin_templates();
    let user = user_with(vec![own("user-a", "Mine", Vec::new())]);
    let choices = template_choices(&builtins, &user);
    assert_eq!(choices.len(), builtins.len() + 1);
    assert!(choices.iter().take(builtins.len()).all(|c| c.builtin));
    let last = choices
        .last()
        .map(|c| (c.id.as_str(), c.name.as_str(), c.builtin));
    assert_eq!(last, Some(("user-a", "Mine", false)));
    assert_eq!(choices.first().map(|c| c.id.as_str()), Some(TEMPLATE_RUST));
}

#[test]
fn select_label_names_the_template_or_custom() {
    let builtins = builtin_templates();
    let user = UserTemplates::default();
    let mut settings = PilotSettings::default();
    assert_eq!(select_label(&settings, &builtins, &user), "Custom");
    let rust = builtins.first().cloned().unwrap_or_default();
    apply_template(&mut settings, &rust);
    assert_eq!(select_label(&settings, &builtins, &user), "Rust");
    settings.env.push(var("A", "1"));
    assert_eq!(select_label(&settings, &builtins, &user), "Rust (modified)");
}

#[test]
fn save_as_is_offered_for_edited_or_custom_variables_only() {
    let builtins = builtin_templates();
    let user = UserTemplates::default();
    let mut settings = PilotSettings::default();
    assert!(!can_save_as(&settings, &builtins, &user), "nothing to save");
    settings.env = vec![var("A", "1")];
    assert!(can_save_as(&settings, &builtins, &user), "custom variables");
    let rust = builtins.first().cloned().unwrap_or_default();
    apply_template(&mut settings, &rust);
    assert!(
        !can_save_as(&settings, &builtins, &user),
        "unchanged template"
    );
    settings.env.push(var("B", "2"));
    assert!(can_save_as(&settings, &builtins, &user), "edited template");
    settings.template = Some(AppliedTemplate {
        id: String::from("user-gone"),
        applied_env: settings.env.clone(),
    });
    assert!(can_save_as(&settings, &builtins, &user), "deleted template");
}

#[test]
fn only_existing_own_templates_are_linked() {
    let user = user_with(vec![own("user-a", "Mine", Vec::new())]);
    let mut settings = PilotSettings::default();
    assert!(linked_own_template(&settings, &user).is_none());
    link_saved(&mut settings, String::from(TEMPLATE_RUST), Vec::new());
    assert!(linked_own_template(&settings, &user).is_none(), "built-in");
    link_saved(&mut settings, String::from("user-a"), Vec::new());
    assert_eq!(
        linked_own_template(&settings, &user).map(|t| t.name.as_str()),
        Some("Mine")
    );
    link_saved(&mut settings, String::from("user-b"), Vec::new());
    assert!(linked_own_template(&settings, &user).is_none(), "missing");
}

#[test]
fn saving_links_the_saved_variables_and_deleting_unlinks() {
    let mut settings = PilotSettings {
        env: vec![var("A", "1")],
        ..PilotSettings::default()
    };
    let env = settings.env.clone();
    link_saved(&mut settings, String::from("user-a"), env);
    assert!(!creso_pilot::is_modified(&settings));
    unlink_deleted(&mut settings, "user-other");
    assert!(settings.template.is_some());
    unlink_deleted(&mut settings, "user-a");
    assert!(settings.template.is_none());
    assert_eq!(settings.env, vec![var("A", "1")], "variables stay");
}
