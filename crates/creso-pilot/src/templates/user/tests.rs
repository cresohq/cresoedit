use std::error::Error;

use super::{TemplateError, TemplateOp, UserTemplates};
use crate::settings::EnvVar;

fn var(key: &str, value: &str) -> EnvVar {
    EnvVar {
        key: key.to_owned(),
        value: value.to_owned(),
    }
}

fn save_as(name: &str) -> TemplateOp {
    TemplateOp::SaveAs {
        name: name.to_owned(),
        env: vec![var("A", "1")],
    }
}

#[test]
fn save_as_makes_unique_ids_and_refuses_taken_names() -> Result<(), Box<dyn Error>> {
    let mut user = UserTemplates::default();
    let first = user.apply(save_as("  My Rust! "))?;
    assert_eq!(first.as_deref(), Some("user-my-rust-1"));
    assert_eq!(
        user.templates.first().map(|t| t.name.as_str()),
        Some("My Rust!")
    );
    let second = user.apply(save_as("My Rust?"))?;
    assert_eq!(second.as_deref(), Some("user-my-rust-2"));
    let odd = user.apply(save_as("!!!"))?;
    assert_eq!(odd.as_deref(), Some("user-template-3"));
    assert!(matches!(
        user.apply(save_as("my rust!")),
        Err(TemplateError::NameTaken(_))
    ));
    // Built-in names are taken too.
    assert!(matches!(
        user.apply(save_as("rust")),
        Err(TemplateError::NameTaken(_))
    ));
    assert!(matches!(
        user.apply(save_as("  ")),
        Err(TemplateError::EmptyName)
    ));
    Ok(())
}

#[test]
fn overwrite_rename_delete_only_touch_own_templates() -> Result<(), Box<dyn Error>> {
    let mut user = UserTemplates::default();
    let id = user.apply(save_as("Mine"))?.unwrap_or_default();
    user.apply(TemplateOp::Overwrite {
        id: id.clone(),
        env: vec![var("B", "2")],
    })?;
    assert_eq!(
        user.templates.first().map(|t| t.env.clone()),
        Some(vec![var("B", "2")])
    );
    // Renaming to its own name (other case) is fine; to a built-in name is not.
    user.apply(TemplateOp::Rename {
        id: id.clone(),
        name: String::from("MINE"),
    })?;
    assert!(matches!(
        user.apply(TemplateOp::Rename {
            id: id.clone(),
            name: String::from("Go"),
        }),
        Err(TemplateError::NameTaken(_))
    ));
    for op in [
        TemplateOp::Overwrite {
            id: String::from("rust"),
            env: Vec::new(),
        },
        TemplateOp::Delete {
            id: String::from("empty"),
        },
    ] {
        assert!(matches!(user.apply(op), Err(TemplateError::BuiltIn)));
    }
    assert!(matches!(
        user.apply(TemplateOp::Delete {
            id: String::from("user-missing"),
        }),
        Err(TemplateError::NotFound)
    ));
    user.apply(TemplateOp::Delete { id })?;
    assert_eq!(user.templates.len(), 0);
    Ok(())
}

#[test]
fn update_reads_changes_and_writes_the_file() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("nested").join("templates.json");
    assert_eq!(UserTemplates::load(&path)?, UserTemplates::default());
    let (saved, id) = UserTemplates::update(&path, save_as("Mine"))?;
    assert_eq!(id.as_deref(), Some("user-mine-1"));
    assert_eq!(UserTemplates::load(&path)?, saved);
    // A refused change leaves the file alone.
    assert!(UserTemplates::update(&path, save_as("Mine")).is_err());
    assert_eq!(UserTemplates::load(&path)?, saved);
    assert!(UserTemplates::default_path().ends_with("templates.json"));
    Ok(())
}

#[test]
fn a_deleted_id_is_never_given_out_again() -> Result<(), Box<dyn Error>> {
    let mut user = UserTemplates::default();
    let first = user.apply(save_as("Foo"))?.unwrap_or_default();
    user.apply(TemplateOp::Delete { id: first.clone() })?;
    let second = user.apply(save_as("Foo"))?.unwrap_or_default();
    assert_ne!(first, second);
    // Ids already in older files are skipped.
    let mut old: UserTemplates =
        serde_json::from_str(r#"{"templates":[{"id":"user-foo-1","name":"Old","env":[]}]}"#)?;
    let id = old.apply(save_as("Foo"))?;
    assert_eq!(id.as_deref(), Some("user-foo-2"));
    Ok(())
}
