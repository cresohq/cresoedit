use serde_json::json;

use super::{
    CellText, Changed, Column, Effect, Input, Layout, Row, Rows, Selection, Style, Tone, Tool,
};

fn layout() -> Layout {
    Layout {
        rows: 10,
        columns: vec![Column {
            title: "A".into(),
            width: 8,
            align: super::Align::Start,
            gap: 0,
        }],
        ..Layout::default()
    }
}

#[test]
fn layouts_keep_their_limits() {
    assert_eq!(layout().validate(), Ok(()));
    let mut recoverable = layout();
    recoverable.recovery_format = Some("grid.v1".into());
    assert_eq!(recoverable.validate(), Ok(()));
    recoverable.recovery_format = Some("missing version!".into());
    assert!(recoverable.validate().is_err());
    let mut no_columns = layout();
    no_columns.columns.clear();
    assert!(no_columns.validate().is_err());
    let mut zero_width = layout();
    if let Some(column) = zero_width.columns.first_mut() {
        column.width = 0;
    }
    assert!(zero_width.validate().is_err());
    let mut duplicate = layout();
    let tool = Tool {
        id: "x".into(),
        label: "X".into(),
        tooltip: None,
        toggled: false,
        disabled: false,
        prompt: None,
    };
    duplicate.toolbar = vec![tool.clone(), tool];
    assert!(duplicate.validate().is_err());
    let find = |id: &str| Tool {
        id: id.into(),
        label: "Find".into(),
        tooltip: None,
        toggled: false,
        disabled: false,
        prompt: Some(super::Prompt {
            placeholder: "Find".into(),
            shortcut: Some(super::Shortcut::Find),
            keep_open: true,
        }),
    };
    let mut one_find = layout();
    one_find.toolbar = vec![find("a")];
    assert_eq!(one_find.validate(), Ok(()));
    let mut two_finds = layout();
    two_finds.toolbar = vec![find("a"), find("b")];
    assert!(two_finds.validate().is_err());
    let mut multiline = layout();
    multiline.status = Some("a\nb".into());
    assert!(multiline.validate().is_err());
}

#[test]
fn rows_stay_within_the_request() {
    let rows = Rows {
        rows: vec![Row::default(); 3],
    };
    assert_eq!(rows.validate(3), Ok(()));
    assert!(rows.validate(2).is_err());
    let broken = Rows {
        rows: vec![Row {
            header: None,
            cells: vec![CellText::plain("a\nb")],
        }],
    };
    assert!(broken.validate(1).is_err());
    let mut formula = CellText::plain("42");
    formula.edit_text = Some("=A1\n+2".into());
    let invalid_edit = Rows {
        rows: vec![Row {
            header: None,
            cells: vec![formula],
        }],
    };
    assert!(invalid_edit.validate(1).is_err());
}

#[test]
fn messages_keep_their_wire_format() -> Result<(), serde_json::Error> {
    let input: Input = serde_json::from_value(json!({"type": "key", "key": "left"}))?;
    assert!(matches!(input, Input::Key { key, .. } if key == "left"));
    let effect: Effect = serde_json::from_value(json!({
        "changed": {"type": "rows", "start": 4, "count": 1},
        "dirty": true
    }))?;
    assert_eq!(effect.changed, Changed::Rows { start: 4, count: 1 });
    assert_eq!(effect.dirty, Some(true));
    assert!(effect.recovery.is_none());
    assert!(serde_json::to_value(&effect)?.get("recovery").is_none());
    assert_eq!(effect.selection, None::<Selection>);
    let plain = serde_json::to_value(CellText::plain("ff"))?;
    assert_eq!(plain, json!({"text": "ff"}));
    let styled = CellText {
        edit_text: None,
        text: "x".into(),
        style: Style {
            color: Some(Tone::Accent),
            ..Style::default()
        },
    };
    // Only the set parts of a style go over the wire: grids send thousands of styled cells.
    assert_eq!(
        serde_json::to_value(&styled)?,
        json!({"text": "x", "style": {"color": "accent"}})
    );
    let full: CellText = serde_json::from_value(json!({"text": "x", "style": {
        "bold": false, "italic": false, "underline": false,
        "color": "accent", "background": null
    }}))?;
    assert_eq!(full, styled);
    Ok(())
}

#[test]
fn inputs_that_may_read_the_whole_file_get_more_time() {
    use super::{FILE_DEADLINE, QUICK_DEADLINE};
    assert_eq!(super::Input::Copy.deadline(), FILE_DEADLINE);
    assert_eq!(super::Input::command("sort").deadline(), FILE_DEADLINE);
    assert_eq!(super::Input::Select.deadline(), QUICK_DEADLINE);
}
