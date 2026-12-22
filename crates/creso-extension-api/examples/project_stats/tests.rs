use std::error::Error;
use std::io::Cursor;

use creso_extension_api::session::{ExtensionMessage, HostMessage, VERSION};

use super::*;

fn request(id: u64, method: &str, params: Value) -> HostMessage {
    HostMessage::Request {
        id,
        method: method.into(),
        deadline_ms: 10_000,
        handle: None,
        revision: None,
        params,
    }
}

fn run(events: Vec<Event>) -> Result<Vec<ExtensionMessage>, Box<dyn Error>> {
    run_with(Settings::new(), events, None)
}

/// Runs a session with `settings` in the handshake and `changed` sent after the events.
fn run_with(
    settings: Settings,
    events: Vec<Event>,
    changed: Option<Settings>,
) -> Result<Vec<ExtensionMessage>, Box<dyn Error>> {
    let mut messages = vec![
        HostMessage::Hello {
            api_version: VERSION,
            purpose: session::PURPOSE.into(),
            capabilities: vec![ui::CAPABILITY.into()],
            settings,
        },
        request(
            1,
            method::EVENTS,
            serde_json::to_value(EventBatch {
                events,
                dropped: false,
            })?,
        ),
    ];
    messages.extend(changed.map(|settings| HostMessage::SettingsChanged { settings }));
    messages.push(request(
        2,
        method::RENDER,
        serde_json::json!({"view": "count"}),
    ));
    messages.push(request(
        3,
        method::RENDER,
        serde_json::json!({"view": "types"}),
    ));
    let mut input = Vec::new();
    for message in &messages {
        input.extend(serde_json::to_vec(message)?);
        input.push(b'\n');
    }
    let mut output = Vec::new();
    session::serve_io(
        Cursor::new(input),
        &mut output,
        &[ui::CAPABILITY],
        Stats::default(),
    )?;
    Ok(output
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(serde_json::from_slice)
        .collect::<Result<_, _>>()?)
}

fn model(message: Option<&ExtensionMessage>) -> Result<ViewModel, Box<dyn Error>> {
    let Some(ExtensionMessage::Result { value, .. }) = message else {
        return Err(format!("expected a result, got {message:?}").into());
    };
    let model: ViewModel = serde_json::from_value(value.clone())?;
    model.validate()?;
    Ok(model)
}

#[test]
fn counts_local_files_by_type() -> Result<(), Box<dyn Error>> {
    let dir = tempfile_dir("types")?;
    std::fs::create_dir_all(dir.join("src"))?;
    std::fs::create_dir_all(dir.join("target"))?;
    std::fs::write(dir.join("src/main.rs"), "")?;
    std::fs::write(dir.join("src/lib.rs"), "")?;
    std::fs::write(dir.join("README.md"), "")?;
    std::fs::write(dir.join("target/skipped.rs"), "")?;
    let replies = run(vec![Event::Project {
        root: Some(dir.to_string_lossy().into_owned()),
        remote: false,
    }])?;
    assert!(
        matches!(model(replies.get(2))?, ViewModel::Status { label, .. } if label == "3 files")
    );
    let ViewModel::Tree { items, .. } = model(replies.get(3))? else {
        return Err("expected a tree".into());
    };
    let rows: Vec<(&str, Option<&str>)> = items
        .iter()
        .map(|item| (item.label.as_str(), item.description.as_deref()))
        .collect();
    assert_eq!(rows, [(".rs", Some("2")), (".md", Some("1"))]);
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn the_skip_generated_setting_changes_the_count() -> Result<(), Box<dyn Error>> {
    let dir = tempfile_dir("setting")?;
    std::fs::create_dir_all(dir.join("target"))?;
    std::fs::write(dir.join("main.rs"), "")?;
    std::fs::write(dir.join("target/built.rs"), "")?;
    let project = || {
        vec![Event::Project {
            root: Some(dir.to_string_lossy().into_owned()),
            remote: false,
        }]
    };
    let skip = |value: bool| {
        let mut settings = Settings::new();
        settings.insert(SKIP_GENERATED, Value::Bool(value));
        settings
    };
    let label = |replies: &[ExtensionMessage]| -> Result<String, Box<dyn Error>> {
        match model(replies.get(2))? {
            ViewModel::Status { label, .. } => Ok(label),
            other => Err(format!("expected a status, got {other:?}").into()),
        }
    };
    assert_eq!(label(&run_with(skip(false), project(), None)?)?, "2 files");
    assert_eq!(label(&run_with(skip(true), project(), None)?)?, "1 files");
    assert_eq!(
        label(&run_with(skip(true), project(), Some(skip(false)))?)?,
        "2 files"
    );
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn remote_projects_list_saved_files() -> Result<(), Box<dyn Error>> {
    let replies = run(vec![
        Event::Project {
            root: Some("ssh://build/srv/app".into()),
            remote: true,
        },
        Event::Saved {
            path: "ssh://build/srv/app/main.rs".into(),
        },
    ])?;
    assert!(
        matches!(model(replies.get(2))?, ViewModel::Status { label, .. } if label == "1 saved")
    );
    let ViewModel::Tree { items, .. } = model(replies.get(3))? else {
        return Err("expected a tree".into());
    };
    assert_eq!(
        items.first().map(|item| item.label.as_str()),
        Some("ssh://build/srv/app/main.rs")
    );
    let none = run(vec![Event::Project {
        root: None,
        remote: false,
    }])?;
    assert_eq!(model(none.get(2))?, ViewModel::Hidden);
    Ok(())
}

fn tempfile_dir(name: &str) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("project-stats-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}
