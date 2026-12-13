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
    let messages = [
        HostMessage::Hello {
            api_version: VERSION,
            purpose: ui::PURPOSE.into(),
            capabilities: vec![ui::CAPABILITY.into()],
        },
        request(
            1,
            method::EVENTS,
            serde_json::to_value(EventBatch {
                events,
                dropped: false,
            })?,
        ),
        request(2, method::RENDER, serde_json::json!({"view": "count"})),
        request(3, method::RENDER, serde_json::json!({"view": "types"})),
    ];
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
    let dir = tempfile_dir()?;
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

fn tempfile_dir() -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("project-stats-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}
