use creso_extension_api::language::{
    COLORS_CAPABILITY, ColorDecoration, FormatColorParams, FormattedColor, Report, method,
};
use creso_extension_api::protocol::{self, Action, Item, ItemKind, Request, Response};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

fn assert_wire<T: Serialize + DeserializeOwned>(
    value: &T,
    expected: &Value,
) -> Result<(), serde_json::Error> {
    let encoded = serde_json::to_value(value)?;
    assert_eq!(encoded, *expected);
    let decoded: T = serde_json::from_value(expected.clone())?;
    assert_eq!(serde_json::to_value(decoded)?, encoded);
    Ok(())
}

#[test]
fn target_messages_match_the_session_contract() -> Result<(), serde_json::Error> {
    use creso_extension_api::targets::{Phase, Prepared, Status};
    assert_wire(
        &Prepared {
            location: "ssh://vm/work".into(),
            url: "ssh://vm/git".into(),
            branch: "result".into(),
        },
        &json!({"location":"ssh://vm/work","url":"ssh://vm/git","branch":"result"}),
    )?;
    assert_wire(
        &Status {
            state: Phase::Lost,
            message: "offline".into(),
        },
        &json!({"state":"lost","message":"offline"}),
    )
}

#[test]
fn document_requests_keep_their_version_one_format() -> Result<(), serde_json::Error> {
    assert_eq!(protocol::VERSION, 1);
    let list = Request {
        action: Action::List {
            parent: None,
            query: "café".into(),
            page: 2,
        },
        secret: None,
    };
    assert_wire(
        &list,
        &json!({"action": {
            "type": "list", "parent": null, "query": "café", "page": 2
        }}),
    )?;
    let open = Request {
        action: Action::Open { id: "note".into() },
        secret: Some("test-credential".into()),
    };
    assert_wire(
        &open,
        &json!({"action": {"type": "open", "id": "note"}, "secret": "test-credential"}),
    )?;
    assert!(!format!("{open:?}").contains("test-credential"));
    assert_wire(
        &Request {
            action: Action::Save {
                id: "note".into(),
                revision: "r1".into(),
                text: "erste\nzweite\n".into(),
            },
            secret: None,
        },
        &json!({"action": {
            "type": "save", "id": "note", "revision": "r1", "text": "erste\nzweite\n"
        }}),
    )
}

#[test]
fn document_responses_keep_their_version_one_format() -> Result<(), serde_json::Error> {
    assert_wire(
        &Response::List {
            items: vec![
                Item {
                    id: "folder".into(),
                    label: "Notes".into(),
                    kind: ItemKind::Folder,
                },
                Item {
                    id: "note".into(),
                    label: "Example".into(),
                    kind: ItemKind::Document,
                },
            ],
            has_more: true,
        },
        &json!({"type": "list", "has_more": true, "items": [
            {"id": "folder", "label": "Notes", "kind": "folder"},
            {"id": "note", "label": "Example", "kind": "document"}
        ]}),
    )?;
    assert_wire(
        &Response::Document {
            title: "Example".into(),
            language: "md".into(),
            text: "# Example\n".into(),
            revision: "r1".into(),
        },
        &json!({"type": "document", "title": "Example", "language": "md",
        "text": "# Example\n", "revision": "r1"}),
    )?;
    assert_wire(
        &Response::Saved {
            revision: "r2".into(),
        },
        &json!({"type": "saved", "revision": "r2"}),
    )?;
    assert_wire(
        &Response::Error {
            message: "Please sign in".into(),
            needs_credentials: true,
        },
        &json!({"type": "error", "message": "Please sign in", "needs_credentials": true}),
    )
}

#[test]
fn omitted_document_response_flags_default_to_false() -> Result<(), serde_json::Error> {
    assert!(matches!(
        serde_json::from_value::<Response>(json!({"type": "list", "items": []}))?,
        Response::List {
            has_more: false,
            ..
        }
    ));
    assert!(matches!(
        serde_json::from_value::<Response>(json!({"type": "error", "message": "oops"}))?,
        Response::Error {
            needs_credentials: false,
            ..
        }
    ));
    Ok(())
}

#[test]
fn language_tool_colors_use_the_documented_wire_format() -> Result<(), serde_json::Error> {
    assert_wire(
        &Report::colors(vec![ColorDecoration {
            range: 3..7,
            rgba: [170, 187, 204, 255],
        }]),
        &json!({"colors": [{"range": {"start": 3, "end": 7}, "rgba": [170, 187, 204, 255]}]}),
    )?;
    assert_wire(
        &FormatColorParams {
            tool: "colors".into(),
            literal: "#abc".into(),
            rgba: [0, 1, 2, 255],
        },
        &json!({"tool": "colors", "literal": "#abc", "rgba": [0, 1, 2, 255]}),
    )?;
    assert_wire(
        &FormattedColor {
            text: "#010203".into(),
        },
        &json!({"text": "#010203"}),
    )?;
    assert_eq!(method::FORMAT_COLOR, "language.format-color");
    assert_eq!(COLORS_CAPABILITY, "language.colors");
    Ok(())
}

#[test]
fn session_messages_keep_their_version_one_format() -> Result<(), serde_json::Error> {
    use creso_extension_api::session::{ExtensionMessage, Handle, HostMessage};
    assert_wire(
        &HostMessage::Hello {
            api_version: 1,
            purpose: "documents".into(),
            capabilities: vec!["words".into()],
            settings: creso_extension_api::settings::Settings::new(),
        },
        &json!({"type": "hello", "api_version": 1, "purpose": "documents", "capabilities": ["words"]}),
    )?;
    let mut settings = creso_extension_api::settings::Settings::new();
    settings.insert("limit", json!(5));
    assert_wire(
        &HostMessage::SettingsChanged { settings },
        &json!({"type": "settings_changed", "settings": {"limit": 5}}),
    )?;
    assert_wire(
        &HostMessage::Request {
            id: 3,
            method: "count".into(),
            deadline_ms: 500,
            handle: Some(Handle(9)),
            revision: Some(2),
            params: json!({"q": 1}),
        },
        &json!({"type": "request", "id": 3, "method": "count", "deadline_ms": 500, "handle": 9, "revision": 2, "params": {"q": 1}}),
    )?;
    assert_wire(
        &HostMessage::Cancel { id: 3 },
        &json!({"type": "cancel", "id": 3}),
    )?;
    assert_wire(
        &HostMessage::Release { handle: Handle(9) },
        &json!({"type": "release", "handle": 9}),
    )?;
    assert_wire(&HostMessage::Shutdown, &json!({"type": "shutdown"}))?;
    assert_wire(
        &ExtensionMessage::Ready {
            api_version: 1,
            capabilities: Vec::new(),
        },
        &json!({"type": "ready", "api_version": 1, "capabilities": []}),
    )?;
    assert_wire(
        &ExtensionMessage::Result {
            id: 3,
            value: json!(7),
        },
        &json!({"type": "result", "id": 3, "value": 7}),
    )?;
    assert_wire(
        &ExtensionMessage::Error {
            id: 3,
            message: "No".into(),
        },
        &json!({"type": "error", "id": 3, "message": "No"}),
    )?;
    assert_wire(
        &ExtensionMessage::Cancelled { id: 3 },
        &json!({"type": "cancelled", "id": 3}),
    )?;
    // Optional request fields may be omitted by older hosts.
    let minimal: HostMessage = serde_json::from_value(
        json!({"type": "request", "id": 1, "method": "count", "deadline_ms": 5}),
    )?;
    assert!(matches!(
        minimal,
        HostMessage::Request {
            handle: None,
            revision: None,
            params: Value::Null,
            ..
        }
    ));
    Ok(())
}

#[test]
fn command_targets_are_optional_on_the_wire() -> Result<(), serde_json::Error> {
    use creso_extension_api::extension::{Event, Target};

    let plain = serde_json::to_value(Event::Command {
        id: "about".into(),
        selection: None,
        target: None,
        item: None,
        file: None,
    })?;
    assert_eq!(
        plain,
        json!({"type": "command", "id": "about", "selection": null})
    );
    assert_wire(
        &Event::Command {
            id: "about".into(),
            selection: None,
            target: Some(Target {
                path: "/p/README.md".into(),
                is_folder: false,
            }),
            item: None,
            file: None,
        },
        &json!({
            "type": "command",
            "id": "about",
            "selection": null,
            "target": {"path": "/p/README.md", "is_folder": false}
        }),
    )?;
    // The focused file is sent only to commands that ask for it.
    assert_wire(
        &Event::Command {
            id: "open".into(),
            selection: None,
            target: None,
            item: None,
            file: Some(creso_extension_api::extension::FocusedFile {
                path: "/p/a.db".into(),
                language: "plaintext".into(),
            }),
        },
        &json!({
            "type": "command",
            "id": "open",
            "selection": null,
            "file": {"path": "/p/a.db", "language": "plaintext"}
        }),
    )?;
    // Hosts before menus sent no target.
    let old: Event =
        serde_json::from_value(json!({"type": "command", "id": "x", "selection": null}))?;
    assert!(matches!(old, Event::Command { target: None, .. }));
    Ok(())
}

#[test]
fn navigation_and_decorations_use_the_documented_wire_format() -> Result<(), serde_json::Error> {
    use creso_extension_api::editors::Replacement;
    use creso_extension_api::extension::Event;
    use creso_extension_api::language::decorations::{HintSide, InlineHint, Tone};
    use creso_extension_api::language::{
        DECORATIONS_CAPABILITY, DecorationItems, DecorationSet, FileEdit, Location, Locations,
        RenameParams, WorkspaceEdit,
    };
    assert_wire(
        &Locations {
            items: vec![Location {
                path: "/p/a.rs".into(),
                range: 4..9,
            }],
            origin: Some(1..3),
        },
        &json!({"items": [{"path": "/p/a.rs", "range": {"start": 4, "end": 9}}],
                "origin": {"start": 1, "end": 3}}),
    )?;
    assert_wire(
        &RenameParams {
            tool: "t".into(),
            path: "/p/a.rs".into(),
            offset: 2,
            new_name: "total".into(),
        },
        &json!({"tool": "t", "path": "/p/a.rs", "offset": 2, "new_name": "total"}),
    )?;
    assert_wire(
        &WorkspaceEdit {
            files: vec![FileEdit {
                path: "/p/a.rs".into(),
                revision: Some(3),
                edits: vec![Replacement {
                    range: 0..1,
                    text: "x".into(),
                }],
            }],
        },
        &json!({"files": [{"path": "/p/a.rs", "revision": 3,
                "edits": [{"range": {"start": 0, "end": 1}, "text": "x"}]}]}),
    )?;
    assert_wire(
        &Report::default().with_decorations(vec![DecorationSet {
            id: "types".into(),
            title: None,
            command: None,
            items: DecorationItems::InlineHint(vec![InlineHint {
                offset: 5,
                text: ": i32".into(),
                side: HintSide::After,
                tone: Tone::Muted,
                tooltip: None,
                id: Some("h1".into()),
            }]),
        }]),
        &json!({"decorations": [{"id": "types", "kind": "inline_hint", "items": [
            {"offset": 5, "text": ": i32", "side": "after", "tone": "muted", "id": "h1"}]}]}),
    )?;
    assert_eq!(method::DEFINITION, "language.definition");
    assert_eq!(method::REFERENCES, "language.references");
    assert_eq!(method::RENAME, "language.rename");
    assert_eq!(DECORATIONS_CAPABILITY, "language.decorations");
    assert_wire(
        &Event::Command {
            id: "open-note".into(),
            selection: None,
            target: None,
            item: Some("todo-3".into()),
            file: None,
        },
        &json!({"type": "command", "id": "open-note", "selection": null, "item": "todo-3"}),
    )?;
    Ok(())
}
