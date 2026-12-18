//! Environment templates: ready-made run variables per kind of project.
//!
//! The user picks a template in the Pilot settings; its variables are copied into the project's
//! [`PilotSettings::env`]. From then on only that field counts: nothing is detected or switched
//! per run. While the field still equals what the template wrote ([`AppliedTemplate`]), the
//! project follows the template's updates ([`sync_template`]); once the user edits it, it is
//! never touched again. Edited variables can be saved as a global user template
//! ([`UserTemplates`]).

mod user;

pub use user::{TemplateError, TemplateOp, UserTemplates};

use serde::{Deserialize, Serialize};

use crate::settings::{AppliedTemplate, EnvVar, PilotSettings};

/// Built-in template for Rust: one Cargo build folder per slot, kept between runs.
pub const TEMPLATE_RUST: &str = "rust";
/// Built-in template for Node / TypeScript (nothing needed today).
pub const TEMPLATE_NODE: &str = "node";
/// Built-in template for Python (nothing needed today).
pub const TEMPLATE_PYTHON: &str = "python";
/// Built-in template for Go (nothing needed today).
pub const TEMPLATE_GO: &str = "go";
/// Built-in template without variables.
pub const TEMPLATE_EMPTY: &str = "empty";

/// Ids of the built-in templates, in the order the settings list them.
pub const BUILTIN_TEMPLATE_IDS: [&str; 5] = [
    TEMPLATE_RUST,
    TEMPLATE_NODE,
    TEMPLATE_PYTHON,
    TEMPLATE_GO,
    TEMPLATE_EMPTY,
];

/// Variables the docs recommended before templates existed; treated as the Rust template.
const LEGACY_RUST_ENV: (&str, &str) = ("CARGO_TARGET_DIR", "{project}/target");

/// A named set of run variables.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnvTemplate {
    /// Stable id (built-in ids are the `TEMPLATE_*` constants; user ids start with `user-`).
    pub id: String,
    /// Name shown in the settings.
    pub name: String,
    /// Variables copied into the project's settings.
    pub env: Vec<EnvVar>,
}

/// The built-in templates, in [`BUILTIN_TEMPLATE_IDS`] order.
pub fn builtin_templates() -> Vec<EnvTemplate> {
    let template = |id: &str, name: &str, env: Vec<EnvVar>| EnvTemplate {
        id: id.to_owned(),
        name: name.to_owned(),
        env,
    };
    vec![
        template(
            TEMPLATE_RUST,
            "Rust",
            vec![EnvVar {
                key: String::from("CARGO_TARGET_DIR"),
                value: String::from("{project}/target/pilot-{slot}"),
            }],
        ),
        template(TEMPLATE_NODE, "Node / TypeScript", Vec::new()),
        template(TEMPLATE_PYTHON, "Python", Vec::new()),
        template(TEMPLATE_GO, "Go", Vec::new()),
        template(TEMPLATE_EMPTY, "Empty", Vec::new()),
    ]
}

/// `true` for the id of a built-in template.
pub fn is_builtin(id: &str) -> bool {
    BUILTIN_TEMPLATE_IDS.contains(&id)
}

/// The built-in template that fits a project, from the file names in its root folder.
///
/// Rust wins over Go, Python, and Node when several match; no match is [`TEMPLATE_EMPTY`].
pub fn detect_template(file_names_in_project_root: &[&str]) -> &'static str {
    let has = |names: &[&str]| {
        file_names_in_project_root
            .iter()
            .any(|file| names.contains(file))
    };
    if has(&["Cargo.toml"]) {
        TEMPLATE_RUST
    } else if has(&["go.mod"]) {
        TEMPLATE_GO
    } else if has(&["pyproject.toml", "requirements.txt", "setup.py"]) {
        TEMPLATE_PYTHON
    } else if has(&["package.json"]) {
        TEMPLATE_NODE
    } else {
        TEMPLATE_EMPTY
    }
}

/// The template with `id`: built-ins first, then the user's templates.
pub fn find_template<'a>(
    builtins: &'a [EnvTemplate],
    user: &'a UserTemplates,
    id: &str,
) -> Option<&'a EnvTemplate> {
    builtins
        .iter()
        .chain(user.templates.iter())
        .find(|template| template.id == id)
}

/// Copies `template`'s variables into `settings.env` and remembers what was written.
pub fn apply_template(settings: &mut PilotSettings, template: &EnvTemplate) {
    settings.env.clone_from(&template.env);
    settings.template = Some(AppliedTemplate {
        id: template.id.clone(),
        applied_env: template.env.clone(),
    });
}

/// `true` when the user changed the variables after applying a template (`false` without one).
pub fn is_modified(settings: &PilotSettings) -> bool {
    settings
        .template
        .as_ref()
        .is_some_and(|applied| applied.applied_env != settings.env)
}

/// Label for the template select, e.g. "Rust" or "Rust (modified)"; `None` without a template
/// (custom variables) or when the template no longer exists.
pub fn template_label(
    settings: &PilotSettings,
    builtins: &[EnvTemplate],
    user: &UserTemplates,
) -> Option<String> {
    let applied = settings.template.as_ref()?;
    let template = find_template(builtins, user, &applied.id)?;
    Some(if is_modified(settings) {
        format!("{} (modified)", template.name)
    } else {
        template.name.clone()
    })
}

/// Brings a project's template up to date when its settings are loaded; `true` when `settings`
/// changed (save them).
///
/// - `first_open` (no settings file existed): applies `detected_id`.
/// - No template yet: empty variables get `detected_id`; exactly the old recommendation
///   `CARGO_TARGET_DIR={project}/target` gets the Rust template; anything else stays custom.
/// - `detected_id` is `None` when the project folder could not be listed (e.g. a remote
///   project): the rules that need it do nothing, so detection can happen on a later load.
/// - An unmodified template whose variables changed (an app update, or the user overwrote
///   their template) is applied again. Edited variables and deleted templates are left alone.
pub fn sync_template(
    settings: &mut PilotSettings,
    builtins: &[EnvTemplate],
    user: &UserTemplates,
    detected_id: Option<&str>,
    first_open: bool,
) -> bool {
    let target = match &settings.template {
        _ if first_open => detected_id,
        None if settings.env.is_empty() => detected_id,
        None if is_legacy_rust_env(&settings.env) => Some(TEMPLATE_RUST),
        None => None,
        Some(applied) if applied.applied_env != settings.env => None,
        Some(applied) => Some(applied.id.as_str()),
    };
    let Some(template) = target.and_then(|id| find_template(builtins, user, id)) else {
        return false;
    };
    let up_to_date = settings.env == template.env
        && settings.template.as_ref()
            == Some(&AppliedTemplate {
                id: template.id.clone(),
                applied_env: template.env.clone(),
            });
    if up_to_date {
        return false;
    }
    let template = template.clone();
    apply_template(settings, &template);
    true
}

fn is_legacy_rust_env(env: &[EnvVar]) -> bool {
    let (key, value) = LEGACY_RUST_ENV;
    matches!(env, [var] if var.key.trim() == key && var.value.trim() == value)
}

#[cfg(test)]
mod tests;
