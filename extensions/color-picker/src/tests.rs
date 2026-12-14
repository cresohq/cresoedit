use creso_extension_api::language::{ColorDecoration, FormatColorParams, method};
use creso_extension_api::session::{Handle, Incoming, Reply};
use serde_json::{Value, json};

use super::{ColorPicker, format_color};

fn request(method: &str, handle: Option<u64>, params: Value) -> Incoming {
    Incoming {
        id: 1,
        method: method.into(),
        handle: handle.map(Handle),
        revision: None,
        params,
        deadline: std::time::Instant::now(),
    }
}

fn colors(reply: Result<Reply, String>) -> Result<Vec<ColorDecoration>, String> {
    let Reply::Value(value) = reply? else {
        return Err("expected a value".into());
    };
    let colors = value.get("colors").cloned().ok_or("expected colors")?;
    serde_json::from_value(colors).map_err(|error| error.to_string())
}

#[test]
fn opened_and_changed_files_report_their_colors() -> Result<(), String> {
    let mut picker = ColorPicker::default();
    let opened = json!({"tool": "colors", "path": "/a.css", "language": "css", "length": 9,
                        "text": "a: #fff;\n"});
    let found = colors(picker.answer(&request(method::OPENED, Some(1), opened)))?;
    assert_eq!(found.first().map(|color| color.range.clone()), Some(3..7));
    let changed = json!({"changes": [{"range": {"start": 0, "end": 0}, "new_len": 2, "text": "  "}],
                         "length": 11});
    let found = colors(picker.answer(&request(method::CHANGED, Some(1), changed)))?;
    assert_eq!(found.first().map(|color| color.range.clone()), Some(5..9));
    let Reply::Value(saved) =
        picker.answer(&request(method::SAVED, Some(1), json!({"path": "/a.css"})))?
    else {
        return Err("expected a value".into());
    };
    assert_eq!(saved, json!({}), "a save keeps the colors");
    picker.answer(&request(method::CLOSED, Some(1), Value::Null))?;
    assert!(picker.documents.is_empty());
    assert!(
        picker
            .answer(&request(
                method::CHANGED,
                Some(1),
                json!({"changes": [], "length": 0})
            ))
            .is_err()
    );
    Ok(())
}

#[test]
fn picked_colors_keep_the_literal_notation() {
    let format = |literal: &str, rgba| {
        format_color(&FormatColorParams {
            tool: "colors".into(),
            literal: literal.into(),
            rgba,
        })
        .map(|formatted| formatted.text)
    };
    assert_eq!(
        format("#FFF", [0x11, 0x22, 0x33, 255]).as_deref(),
        Some("#123")
    );
    assert_eq!(
        format("#ffffff", [1, 2, 3, 255]).as_deref(),
        Some("#010203")
    );
    assert_eq!(
        format("rgb(0, 0, 0)", [1, 2, 3, 128]).as_deref(),
        Some("rgba(1, 2, 3, 0.502)")
    );
    // Not exactly one literal: nothing to replace.
    assert_eq!(format("#fff ", [0, 0, 0, 255]), None);
    assert_eq!(format("plain", [0, 0, 0, 255]), None);
}

#[test]
fn format_color_needs_no_handle() -> Result<(), String> {
    let mut picker = ColorPicker::default();
    let params = json!({"tool": "colors", "literal": "#000", "rgba": [255, 255, 255, 255]});
    let Reply::Value(value) = picker.answer(&request(method::FORMAT_COLOR, None, params))? else {
        return Err("expected a value".into());
    };
    assert_eq!(value, json!({"text": "#fff"}));
    Ok(())
}
