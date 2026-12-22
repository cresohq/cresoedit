//! The bridge between a scripted host and a scripted language server.

use std::error::Error;
use std::io::{BufRead as _, BufReader, Write as _, pipe};
use std::os::unix::fs::PermissionsExt as _;

use creso_extension_api::language::Change;
use creso_extension_api::session::{ExtensionMessage, HostMessage, VERSION};
use creso_extension_api::settings::Settings;

use super::*;

/// Answers `initialize`, waits for the opened file and reports one problem in it. Every line the
/// script reads ends with the header of the message after it.
const SERVER: &str = r#"#!/bin/sh
send() { printf 'Content-Length: %s\r\n\r\n%s' "${#1}" "$1"; }
read -r header; read -r empty
send '{"jsonrpc":"2.0","id":1,"result":{"capabilities":{}}}'
read -r initialize; read -r empty; read -r initialized
send '{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///p/a.c","version":4,"diagnostics":[{"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":3}},"severity":2,"message":"unused","code":"W1"}]}}'
cat > /dev/null
"#;

#[test]
fn problems_arrive_without_a_request() -> Result<(), Box<dyn Error>> {
    let script = std::env::temp_dir().join(format!("creso-lsp-bridge-{}.sh", std::process::id()));
    std::fs::write(&script, SERVER)?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;
    let mut settings = Settings::new();
    settings.insert("server", script.to_string_lossy().into_owned().into());
    let (host_reads, output) = pipe()?;
    let (input, mut host_writes) = pipe()?;
    let served = std::thread::spawn(move || {
        session::serve_io(
            BufReader::new(input),
            output,
            &[language::CAPABILITY, language::PUBLISH_CAPABILITY],
            Bridge::default(),
        )
    });
    for message in [
        HostMessage::Hello {
            api_version: VERSION,
            purpose: session::PURPOSE.into(),
            capabilities: vec![
                language::CAPABILITY.into(),
                language::PUBLISH_CAPABILITY.into(),
            ],
            settings,
        },
        HostMessage::Request {
            id: 1,
            method: method::OPENED.into(),
            deadline_ms: 10_000,
            handle: Some(Handle(7)),
            revision: Some(4),
            params: json!({
                "tool": "lsp", "path": "/p/a.c", "project": "/p", "language": "c",
                "length": 11, "text": "// ü\nint x;"
            }),
        },
    ] {
        writeln!(host_writes, "{}", serde_json::to_string(&message)?)?;
    }
    let mut lines = BufReader::new(host_reads).lines();
    let published = loop {
        let line = lines.next().ok_or("the bridge ended")??;
        if let ExtensionMessage::Notify {
            handle,
            revision,
            params,
            ..
        } = serde_json::from_str(&line)?
        {
            break (handle, revision, serde_json::from_value::<Report>(params)?);
        }
    };
    drop(host_writes);
    std::fs::remove_file(&script)?;
    let (handle, revision, report) = published;
    assert_eq!((handle, revision), (Some(Handle(7)), Some(4)));
    let problems = report.diagnostics.ok_or("no problems")?;
    let [problem] = problems.as_slice() else {
        return Err(format!("one problem expected: {problems:?}").into());
    };
    assert_eq!(
        (problem.range.clone(), problem.severity),
        (6..9, Severity::Warning)
    );
    assert_eq!(problem.code.as_deref(), Some("W1"));
    served.join().map_err(|_| "the bridge panicked")??;
    Ok(())
}

#[test]
fn answers_are_translated() {
    let answer = json!({"contents": {"kind": "markdown", "value": "**int**"}});
    assert!(hover(&answer).is_some_and(|hover| hover.markdown && hover.text == "**int**"));
    assert_eq!(hover(&json!({"contents": {"value": " "}})), None);

    let answer = json!({"isIncomplete": false, "items": [
        {"label": " printf(…)", "detail": "int", "textEdit": {
            "newText": "printf",
            "range": {"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 2}}
        }},
        {"label": "puts"}
    ]});
    let items = completions("x\npr", &answer).items;
    let found: Vec<_> = items
        .iter()
        .map(|item| (item.label.as_str(), item.text(), item.replace.clone()))
        .collect();
    assert_eq!(
        found,
        [("printf(…)", "printf", Some(2..4)), ("puts", "puts", None)]
    );
    for item in &items {
        assert_eq!(item.validate(4, 4), Ok(()));
    }
}

#[test]
fn locations_use_the_open_text() {
    let documents = Documents::default();
    let mut document = Document {
        handle: Handle(1),
        texts: VecDeque::new(),
    };
    document.push(1, "old");
    document.push(2, "ä = 1;\n");
    documents.lock().insert("file:///p/a.c".into(), document);
    let range = json!({"start": {"line": 0, "character": 4}, "end": {"line": 0, "character": 5}});
    let found = Locations::new(vec![Location {
        path: "/p/a.c".into(),
        range: 5..6,
    }]);
    let location = json!({"uri": "file:///p/a.c", "range": range});
    assert_eq!(locations(&documents, &location), found);
    let link = json!([{"targetUri": "file:///p/a.c", "targetSelectionRange": range}]);
    assert_eq!(locations(&documents, &link), found);
    assert_eq!(
        locations(&documents, &Value::Null),
        Locations::new(Vec::new())
    );
}

#[test]
fn changes_apply_in_order() {
    let change = |range: std::ops::Range<usize>, text: &str| Change {
        range,
        new_len: text.len(),
        text: Some(text.into()),
    };
    let changed = |changes| ChangedParams {
        changes,
        length: 0,
        text: None,
        visible: None,
    };
    let applied = apply("abc", changed(vec![change(0..1, "xy"), change(3..4, "")]));
    assert_eq!(applied.as_deref(), Ok("xyb"));
    assert!(apply("abc", changed(vec![change(2..9, "")])).is_err());
}
