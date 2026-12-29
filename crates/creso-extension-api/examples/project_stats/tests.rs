use std::error::Error;
use std::io::Cursor;

use creso_extension_api::session::{ExtensionMessage, HostMessage, VERSION};

use super::*;

/// The requests that render the views `count` and `types`.
const COUNT: u64 = 2;
const TYPES: u64 = 3;

fn request(id: u64, method: &str, params: Value) -> HostMessage {
    HostMessage::request(id, method, 10_000, params)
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
        HostMessage::hello(
            VERSION,
            session::PURPOSE,
            vec![ui::CAPABILITY.into()],
            settings,
        ),
        request(
            1,
            method::EVENTS,
            serde_json::to_value(EventBatch::new(events))?,
        ),
    ];
    messages.extend(changed.map(HostMessage::settings_changed));
    messages.push(request(
        COUNT,
        method::RENDER,
        serde_json::json!({"view": "count"}),
    ));
    messages.push(request(
        TYPES,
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

/// The view model that answers request `id`. A `Refresh` may land anywhere among the replies,
/// so their positions say nothing.
fn model(replies: &[ExtensionMessage], id: u64) -> Result<ViewModel, Box<dyn Error>> {
    let value = replies
        .iter()
        .find_map(|reply| match reply {
            ExtensionMessage::Result {
                id: answered,
                value,
            } if *answered == id => Some(value),
            _ => None,
        })
        .ok_or_else(|| format!("no result for request {id} in {replies:?}"))?;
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
    let replies = run(vec![Event::project(
        Some(dir.to_string_lossy().into_owned()),
        false,
    )])?;
    assert!(
        matches!(model(&replies, COUNT)?, ViewModel::Status { label, .. } if label == "3 files")
    );
    let ViewModel::Tree { items, .. } = model(&replies, TYPES)? else {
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
        vec![Event::project(
            Some(dir.to_string_lossy().into_owned()),
            false,
        )]
    };
    let skip = |value: bool| {
        let mut settings = Settings::new();
        settings.insert(SKIP_GENERATED, Value::Bool(value));
        settings
    };
    let label = |replies: &[ExtensionMessage]| -> Result<String, Box<dyn Error>> {
        match model(replies, COUNT)? {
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
        Event::project(Some("ssh://build/srv/app".into()), true),
        Event::saved("ssh://build/srv/app/main.rs"),
    ])?;
    assert!(
        matches!(model(&replies, COUNT)?, ViewModel::Status { label, .. } if label == "1 saved")
    );
    let ViewModel::Tree { items, .. } = model(&replies, TYPES)? else {
        return Err("expected a tree".into());
    };
    assert_eq!(
        items.first().map(|item| item.label.as_str()),
        Some("ssh://build/srv/app/main.rs")
    );
    let none = run(vec![Event::project(None, false)])?;
    assert_eq!(model(&none, COUNT)?, ViewModel::Hidden);
    Ok(())
}

fn tempfile_dir(name: &str) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("project-stats-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}
