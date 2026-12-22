//! The constructors and `with_…` methods build the same JSON as the struct literals did.

use serde::Serialize;
use serde_json::{Value, json};

use crate::dialog::{Button, Field, FieldKind, Level, Notification, Pick, PickItem};
use crate::editors::Replacement;
use crate::editors::{
    Align, CanvasUpdate, CellText, Changed, Column, Effect, Layout, Prompt, Region, Row, Shortcut,
    Style, Tone, Tool,
};
use crate::language::decorations::{HintSide, InlineHint, Tone as DecorationTone};
use crate::language::{
    CompletionItem, DecorationItems, DecorationSet, Diagnostic, Fix, Location, Locations, Severity,
};
use crate::ui::panel::{
    Action, Detail, Icon, KeyValue, PanelModel, Row as PanelRow, Tone as PanelTone,
};
use crate::ui::{Activation, HostAction, TreeItem};

fn wire(value: &impl Serialize) -> Result<Value, serde_json::Error> {
    serde_json::to_value(value)
}

#[test]
fn dialogs() -> Result<(), serde_json::Error> {
    let pick = Pick::new(
        "t",
        "Choose",
        vec![PickItem::new("a", "A").with_detail("first")],
    )
    .with_placeholder("Filter")
    .with_multiple(true);
    assert_eq!(
        wire(&pick)?,
        json!({"token": "t", "title": "Choose", "placeholder": "Filter", "multiple": true,
               "items": [{"id": "a", "label": "A", "detail": "first"}]})
    );
    let notification = Notification::new("Saved")
        .with_token("n")
        .with_level(Level::Warning)
        .with_buttons(vec![Button::new("ok", "OK")]);
    assert_eq!(
        wire(&notification)?,
        json!({"token": "n", "level": "warning", "text": "Saved",
               "buttons": [{"id": "ok", "label": "OK"}]})
    );
    assert_eq!(
        wire(&Notification::new("Hi"))?,
        json!({"level": "info", "text": "Hi"})
    );
    let field = Field::new(
        "n",
        "Count",
        FieldKind::Number {
            min: Some(1.0),
            max: None,
        },
    )
    .with_default(3)
    .with_error("Too small");
    assert_eq!(
        wire(&field)?,
        json!({"id": "n", "label": "Count", "type": "number", "min": 1.0, "default": 3,
               "error": "Too small"})
    );
    Ok(())
}

#[test]
fn editors() -> Result<(), serde_json::Error> {
    let tool = Tool::new("find", "Find")
        .with_tooltip("Search")
        .with_toggled(true)
        .with_prompt(
            Prompt::new("Text")
                .with_shortcut(Shortcut::Find)
                .with_keep_open(true),
        );
    assert_eq!(
        wire(&tool)?,
        json!({"id": "find", "label": "Find", "tooltip": "Search", "toggled": true,
               "disabled": false,
               "prompt": {"placeholder": "Text", "shortcut": "find", "keep_open": true}})
    );
    let layout = Layout::new(
        10,
        vec![Column::new("A", 4).with_align(Align::End).with_gap(1)],
    )
    .with_status("10 rows")
    .with_read_only(true);
    let expected = json!({"rows": 10,
        "columns": [{"title": "A", "width": 4, "align": "end", "gap": 1}],
        "row_header_width": 0, "toolbar": [], "status": "10 rows",
        "cursor": {"cursor": {"row": 0, "column": 0}, "anchor": null}, "dirty": false,
        "own_navigation": false, "own_save_conflicts": false, "read_only": true,
        "selection_events": false});
    assert_eq!(wire(&layout)?, expected);
    let row = Row::new(vec![
        CellText::new("x").with_style(Style::new().with_bold(true).with_color(Tone::Accent)),
        CellText::plain("y").with_edit_text("why"),
    ])
    .with_header("1");
    assert_eq!(
        wire(&row)?,
        json!({"header": "1", "cells": [
            {"text": "x", "style": {"bold": true, "color": "accent"}},
            {"text": "y", "edit_text": "why"}]})
    );
    let region = Region {
        page: 0,
        x: 1.0,
        y: 2.0,
        width: 3.0,
        height: 4.0,
    };
    let effect = Effect::new()
        .with_changed(Changed::All)
        .with_canvas(
            CanvasUpdate::new()
                .with_redraw(vec![region])
                .with_overlays(Vec::new()),
        )
        .with_dirty(true)
        .with_message("Done");
    assert_eq!(
        wire(&effect)?,
        json!({"changed": {"type": "all"}, "layout": null, "selection": null, "status": null,
               "dirty": true, "clipboard": null, "message": "Done", "prompt_message": null,
               "canvas": {"redraw": [{"page": 0, "x": 1.0, "y": 2.0, "width": 3.0,
                                      "height": 4.0}], "overlays": []}})
    );
    Ok(())
}

#[test]
fn language_tools() -> Result<(), serde_json::Error> {
    let diagnostic = Diagnostic::new(0..2, Severity::Warning, "Bad")
        .with_code("rule")
        .with_fixes(vec![Fix::new("Fix it", vec![Replacement::new(0..2, "ok")])]);
    assert_eq!(
        wire(&diagnostic)?,
        json!({"range": {"start": 0, "end": 2}, "severity": "warning", "message": "Bad",
               "code": "rule", "fixes": [{"title": "Fix it",
               "edits": [{"range": {"start": 0, "end": 2}, "text": "ok"}]}]})
    );
    let item = CompletionItem::new("print")
        .with_detail("fn")
        .with_insert("print()")
        .with_cursor(6)
        .with_replace(1..3);
    assert_eq!(
        wire(&item)?,
        json!({"label": "print", "detail": "fn", "insert": "print()", "cursor": 6,
               "replace": {"start": 1, "end": 3}})
    );
    let hint = InlineHint::new(4, ": u8", DecorationTone::Muted)
        .with_side(HintSide::Before)
        .with_tooltip("type")
        .with_id("h");
    let set = DecorationSet::new("types", DecorationItems::InlineHint(vec![hint]))
        .with_title("Types")
        .with_command("show");
    assert_eq!(
        wire(&set)?,
        json!({"id": "types", "title": "Types", "command": "show", "kind": "inline_hint",
               "items": [{"offset": 4, "text": ": u8", "side": "before", "tone": "muted",
                          "tooltip": "type", "id": "h"}]})
    );
    let locations = Locations::new(vec![Location::new("/a", 1..2)]).with_origin(0..1);
    assert_eq!(
        wire(&locations)?,
        json!({"items": [{"path": "/a", "range": {"start": 1, "end": 2}}],
               "origin": {"start": 0, "end": 1}})
    );
    Ok(())
}

#[test]
fn views_panels_and_mcp_tools() -> Result<(), serde_json::Error> {
    let tree = TreeItem::new("a", "A")
        .with_description("first")
        .with_children(vec![TreeItem::new("b", "B")])
        .with_expanded(true);
    assert_eq!(
        wire(&tree)?,
        json!({"id": "a", "label": "A", "description": "first", "expanded": true, "children": [
            {"id": "b", "label": "B", "description": null, "children": [], "expanded": false}]})
    );
    let activation = Activation::new()
        .with_message("Opened")
        .with_refresh(true)
        .with_action(HostAction::OpenFile {
            path: "a.rs".into(),
        });
    assert_eq!(
        wire(&activation)?,
        json!({"message": "Opened", "refresh": true,
               "action": {"type": "open_file", "path": "a.rs"}})
    );
    let model = PanelModel::new()
        .with_actions(vec![Action::new("r", "Reload").with_icon(Icon::Refresh)])
        .with_total(2)
        .with_detail(
            Detail::new()
                .with_title("T")
                .with_mono(true)
                .with_rows(vec![KeyValue::new("k", "v").with_tone(PanelTone::Muted)]),
        );
    assert_eq!(
        wire(&model)?,
        json!({"actions": [{"id": "r", "label": "Reload", "icon": "refresh"}], "search": null,
               "total": 2, "empty": null, "selected": null, "form": null,
               "detail": {"title": "T", "text": null, "mono": true, "table": null,
                          "rows": [{"key": "k", "value": "v", "tone": "muted"}]}})
    );
    let row = PanelRow::new("1", "One")
        .with_subtitle("sub")
        .with_tone(PanelTone::Error);
    assert_eq!(
        wire(&row)?,
        json!({"id": "1", "title": "One", "subtitle": "sub", "icon": null, "tone": "error"})
    );
    let tool = crate::mcp::Tool::new("echo", "Echo", json!({"type": "object"}));
    assert_eq!(
        wire(&tool)?,
        json!({"name": "echo", "description": "Echo", "inputSchema": {"type": "object"}})
    );
    Ok(())
}

#[test]
fn host_variants() -> Result<(), serde_json::Error> {
    use crate::editors::{Cell, Input, Modifiers, Selection};
    use crate::extension::{Event, FocusedFile};
    use crate::session::{Handle, HostMessage};
    let event = Event::command("open")
        .with_file(FocusedFile::new("/p/a.rs", "rust"))
        .with_project("/p")
        .with_selection(None);
    assert_eq!(
        wire(&event)?,
        json!({"type": "command", "id": "open", "selection": null,
            "file": {"path": "/p/a.rs", "language": "rust"}, "project": "/p"})
    );
    let click = Input::click(
        Cell { row: 2, column: 1 },
        2,
        Modifiers::new().with_shift(true),
    );
    assert_eq!(
        wire(&click)?,
        json!({"type": "click", "cell": {"row": 2, "column": 1}, "count": 2,
            "modifiers": {"shift": true, "control": false, "alt": false, "platform": false}})
    );
    let selection = Selection::new(Cell { row: 3, column: 0 }).with_anchor(Cell::default());
    assert_eq!(
        wire(&selection)?,
        json!({"cursor": {"row": 3, "column": 0}, "anchor": {"row": 0, "column": 0}})
    );
    let request =
        HostMessage::request(4, "ui.render", 500, json!({})).with_resource(Some(Handle(7)), None);
    assert_eq!(
        wire(&request)?,
        json!({"type": "request", "id": 4, "method": "ui.render", "deadline_ms": 500,
            "handle": 7, "params": {}})
    );
    Ok(())
}
