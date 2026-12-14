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

#[test]
fn image_resize_extends_the_crop_wire_format() -> Result<(), serde_json::Error> {
    use creso_extension_api::image::{ImageRequest, ImageSelection, RasterFormat, ResizeSettings};

    assert_wire(
        &ImageRequest::Transform {
            command: "crop".into(),
            source: "source".into(),
            output: "output".into(),
            format: RasterFormat::Png,
            selection: ImageSelection {
                x: 1,
                y: 2,
                width: 3,
                height: 4,
            },
        },
        &json!({
            "type": "transform", "command": "crop", "source": "source", "output": "output",
            "format": "png", "selection": {"x": 1, "y": 2, "width": 3, "height": 4}
        }),
    )?;
    assert_wire(
        &ImageRequest::Resize {
            command: "resize".into(),
            source: "source".into(),
            output: "output".into(),
            format: RasterFormat::Jpeg,
            settings: ResizeSettings {
                scale_percent: 60,
                jpeg_quality: Some(84),
            },
        },
        &json!({
            "type": "resize", "command": "resize", "source": "source", "output": "output",
            "format": "jpeg", "settings": {"scale_percent": 60, "jpeg_quality": 84}
        }),
    )
}

#[test]
fn resize_settings_validate_ranges_and_round_oriented_dimensions() {
    use creso_extension_api::image::{ImageSize, RasterFormat, ResizeSettings};

    let source = ImageSize {
        width: 1,
        height: 101,
    };
    let mut settings = ResizeSettings {
        scale_percent: 50,
        jpeg_quality: None,
    };
    assert_eq!(
        settings.output_size(source, RasterFormat::Png),
        Some(ImageSize {
            width: 1,
            height: 51
        })
    );
    assert_eq!(settings.output_size(source, RasterFormat::Jpeg), None);
    settings.jpeg_quality = Some(0);
    assert_eq!(settings.output_size(source, RasterFormat::Jpeg), None);
    settings.jpeg_quality = Some(100);
    assert_eq!(settings.output_size(source, RasterFormat::Png), None);
    assert!(settings.output_size(source, RasterFormat::Jpeg).is_some());
    settings.scale_percent = 101;
    assert_eq!(settings.output_size(source, RasterFormat::Jpeg), None);
}

#[test]
fn annotation_request_has_explicit_shape_and_stroke() -> Result<(), serde_json::Error> {
    use creso_extension_api::image::{
        Annotation, AnnotationColor, AnnotationShape, ImageRequest, RasterFormat,
    };

    assert_wire(
        &ImageRequest::Annotate {
            command: "annotate".into(),
            source: "source".into(),
            output: "output".into(),
            format: RasterFormat::Png,
            annotations: vec![Annotation {
                shape: AnnotationShape::Arrow,
                color: AnnotationColor::Blue,
                start: [3, 5],
                end: [13, 35],
            }],
        },
        &json!({
            "type": "annotate", "command": "annotate", "source": "source", "output": "output",
            "format": "png", "annotations": [{"shape": "arrow", "color": "blue", "start":[3,5], "end":[13,35]}]
        }),
    )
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
        },
        &json!({
            "type": "command",
            "id": "about",
            "selection": null,
            "target": {"path": "/p/README.md", "is_folder": false}
        }),
    )?;
    // Hosts before menus sent no target.
    let old: Event =
        serde_json::from_value(json!({"type": "command", "id": "x", "selection": null}))?;
    assert!(matches!(old, Event::Command { target: None, .. }));
    Ok(())
}
