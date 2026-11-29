use std::borrow::Cow;

use creso_extension_api::color::{self, ColorMatch, ColorRequest, ColorResponse};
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
fn color_messages_keep_their_version_two_format() -> Result<(), serde_json::Error> {
    assert_eq!(color::VERSION, 2);
    assert_wire(
        &ColorRequest::Scan {
            text: Cow::Borrowed("é #abc"),
        },
        &json!({"type": "scan", "text": "é #abc"}),
    )?;
    assert_wire(
        &ColorRequest::Format {
            literal: Cow::Borrowed("#abc"),
            rgba: [0, 1, 2, 255],
        },
        &json!({"type": "format", "literal": "#abc", "rgba": [0, 1, 2, 255]}),
    )?;
    assert_wire(
        &ColorResponse::Matches {
            colors: vec![ColorMatch {
                range: 3..7,
                rgba: [170, 187, 204, 255],
            }],
        },
        &json!({"type": "matches", "colors": [{"range": {"start": 3, "end": 7}, "rgba": [170, 187, 204, 255]}]}),
    )?;
    for replacement in [Some("#010203".into()), None] {
        let expected = json!({"type": "replacement", "text": replacement});
        assert_wire(&ColorResponse::Replacement { text: replacement }, &expected)?;
    }
    Ok(())
}
