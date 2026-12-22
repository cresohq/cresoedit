use std::error::Error;
use std::io::Cursor;

use creso_extension_api::language::{Change, Excerpt};
use creso_extension_api::session::{ExtensionMessage, HostMessage, VERSION};
use serde_json::json;

use super::*;

fn request(id: u64, method: &str, revision: u64, params: Value) -> HostMessage {
    HostMessage::Request {
        id,
        method: method.into(),
        deadline_ms: 10_000,
        handle: Some(Handle(1)),
        revision: Some(revision),
        params,
    }
}

/// Runs a session with the given requests and returns the reports in order.
fn run(requests: Vec<HostMessage>) -> Result<Vec<Value>, Box<dyn Error>> {
    let mut messages = vec![HostMessage::Hello {
        api_version: VERSION,
        purpose: session::PURPOSE.into(),
        capabilities: vec![
            language::CAPABILITY.into(),
            language::HOVER_CAPABILITY.into(),
        ],
        settings: creso_extension_api::settings::Settings::new(),
    }];
    messages.extend(requests);
    let mut input = Vec::new();
    for message in &messages {
        input.extend(serde_json::to_vec(message)?);
        input.push(b'\n');
    }
    let mut output = Vec::new();
    session::serve_io(
        Cursor::new(input),
        &mut output,
        &[language::CAPABILITY, language::HOVER_CAPABILITY],
        TodoLint::default(),
    )?;
    let mut values = Vec::new();
    for line in output
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        match serde_json::from_slice(line)? {
            ExtensionMessage::Result { value, .. } => values.push(value),
            ExtensionMessage::Error { message, .. } => return Err(message.into()),
            _ => {}
        }
    }
    Ok(values)
}

fn opened(text: &str) -> Result<HostMessage, Box<dyn Error>> {
    let params = OpenedParams {
        tool: "todo-lint".into(),
        path: "/tmp/notes.md".into(),
        language: "markdown".into(),
        length: text.len(),
        text: Some(text.into()),
        visible: None::<Excerpt>,
        project: Some("/tmp".into()),
        decorations: true,
        hidden_decorations: Vec::new(),
    };
    Ok(request(1, method::OPENED, 1, serde_json::to_value(params)?))
}

fn report(value: Option<&Value>) -> Result<Vec<Diagnostic>, Box<dyn Error>> {
    let report: Report = serde_json::from_value(value.cloned().ok_or("missing reply")?)?;
    report
        .diagnostics
        .ok_or_else(|| "a report without problems".into())
}

#[test]
fn reports_notes_and_trailing_whitespace_with_a_fix() -> Result<(), Box<dyn Error>> {
    let text = "# Plan  \nTODO: write tests\nsafe\n";
    let values = run(vec![opened(text)?])?;
    let problems = report(values.first())?;
    Report::new(problems.clone()).validate(text.len())?;
    assert_eq!(problems.len(), 2);
    let whitespace = problems.first().ok_or("no whitespace problem")?;
    assert_eq!(whitespace.range, 6..8);
    let fix = whitespace.fixes.first().ok_or("no fix")?;
    assert_eq!(fix.edits.first().map(|edit| edit.range.clone()), Some(6..8));
    let note = problems.get(1).ok_or("no note")?;
    assert_eq!(note.range, 9..13);
    assert_eq!(note.message, "TODO: write tests");
    assert_eq!(note.severity, Severity::Info);
    Ok(())
}

#[test]
fn follows_changes_and_answers_hover() -> Result<(), Box<dyn Error>> {
    let changed = ChangedParams {
        // "a\n" → "a \nFIXME\n": insert a space, then the note after the line break.
        changes: vec![
            Change {
                range: 1..1,
                new_len: 1,
                text: Some(" ".into()),
            },
            Change {
                range: 3..3,
                new_len: 6,
                text: Some("FIXME\n".into()),
            },
        ],
        length: 9,
        text: None,
        visible: None,
    };
    let values = run(vec![
        opened("a\n")?,
        request(2, method::CHANGED, 2, serde_json::to_value(changed)?),
        request(3, method::HOVER, 2, json!({ "offset": 4 })),
        request(4, method::HOVER, 2, json!({ "offset": 0 })),
    ])?;
    assert_eq!(report(values.first())?.len(), 0);
    let problems = report(values.get(1))?;
    let ranges: Vec<_> = problems
        .iter()
        .map(|problem| problem.range.clone())
        .collect();
    assert_eq!(ranges, vec![1..2, 3..8]);
    let hover: Option<Hover> = serde_json::from_value(values.get(2).cloned().ok_or("no hover")?)?;
    assert_eq!(
        hover.map(|hover| hover.text),
        Some("**1** notes in this file".into())
    );
    assert_eq!(values.get(3), Some(&Value::Null));
    Ok(())
}

#[test]
fn rejects_changes_that_do_not_fit() {
    let mut text = String::from("abc");
    let changed = ChangedParams {
        changes: vec![Change {
            range: 2..9,
            new_len: 0,
            text: Some(String::new()),
        }],
        length: 2,
        text: None,
        visible: None,
    };
    assert!(apply(&mut text, changed).is_err());
}

#[test]
fn completes_notes_after_an_at_sign_and_formats_lines() {
    let params = |line: &str| CompleteParams {
        tool: "todo-lint".into(),
        path: "/a.md".into(),
        language: "markdown".into(),
        offset: 4 + line.len(),
        length: 4 + line.len(),
        line_start: 4,
        line: line.into(),
        trigger: Some("@".into()),
    };
    let items = complete(&params("x @")).map(|answer| answer.items);
    let items = items.unwrap_or_default();
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|item| item.replace == Some(6..7)));
    assert_eq!(items.first().map(CompletionItem::text), Some("TODO: "));
    assert!(complete(&params("x")).is_none());

    let format_params = |text: &str| FormatParams {
        tool: "todo-lint".into(),
        path: "/a.md".into(),
        language: "markdown".into(),
        text: text.into(),
        tab_size: 4,
        hard_tabs: false,
    };
    assert_eq!(
        format(&format_params("a  \r\nb\t\nc ")),
        Some(Formatted::text("a\r\nb\nc"))
    );
    assert_eq!(format(&format_params("a\nb")), None);
}
