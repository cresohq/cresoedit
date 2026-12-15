use super::*;

fn row(id: &str) -> Row {
    Row {
        id: id.into(),
        title: id.into(),
        subtitle: None,
        icon: None,
        tone: Tone::Default,
    }
}

fn field(id: &str) -> dialog::Field {
    dialog::Field {
        id: id.into(),
        label: id.into(),
        kind: dialog::FieldKind::Text { placeholder: None },
        default: None,
        error: None,
    }
}

#[test]
fn a_default_model_is_valid_and_limits_hold() {
    assert!(PanelModel::default().validate().is_ok());
    let many = PanelModel {
        actions: (0..=MAX_ACTIONS)
            .map(|id| Action {
                id: id.to_string(),
                label: "Go".into(),
                icon: None,
            })
            .collect(),
        ..PanelModel::default()
    };
    assert!(many.validate().is_err());
    let duplicate = PanelModel {
        actions: vec![
            Action {
                id: "a".into(),
                label: "A".into(),
                icon: Some(Icon::Plus),
            },
            Action {
                id: "a".into(),
                label: "B".into(),
                icon: None,
            },
        ],
        ..PanelModel::default()
    };
    assert!(duplicate.validate().is_err());
    let rows = PanelModel {
        total: MAX_ROWS + 1,
        ..PanelModel::default()
    };
    assert!(rows.validate().is_err());
}

#[test]
fn detail_text_may_break_lines_but_not_hold_control_characters() {
    let detail = |text: &str| PanelModel {
        detail: Some(Detail {
            text: Some(text.into()),
            ..Detail::default()
        }),
        ..PanelModel::default()
    };
    assert!(detail("one\ntwo").validate().is_ok());
    assert!(detail("bell\u{7}").validate().is_err());
    assert!(detail(&"x".repeat(MAX_DETAIL_TEXT + 1)).validate().is_err());
    let rows = PanelModel {
        detail: Some(Detail {
            rows: vec![
                KeyValue {
                    key: "k".into(),
                    value: "two\nlines".into(),
                    tone: Tone::Default,
                };
                1
            ],
            ..Detail::default()
        }),
        ..PanelModel::default()
    };
    assert!(rows.validate().is_err());
}

#[test]
fn forms_reuse_the_dialog_field_rules() {
    let form = |fields| PanelModel {
        form: Some(Form {
            title: None,
            submit: "Save".into(),
            fields,
        }),
        ..PanelModel::default()
    };
    assert!(form(vec![field("name")]).validate().is_ok());
    assert!(form(Vec::new()).validate().is_err());
    assert!(form(vec![field("a"), field("a")]).validate().is_err());
    let too_many = (0..=dialog::MAX_FIELDS).map(|n| field(&n.to_string()));
    assert!(form(too_many.collect()).validate().is_err());
}

#[test]
fn pages_are_checked_against_the_request() {
    let page = |count: usize| Rows {
        rows: (0..count).map(|n| row(&n.to_string())).collect(),
        total: count,
    };
    assert!(page(3).validate(3).is_ok());
    assert!(page(4).validate(3).is_err());
    assert!(page(MAX_PAGE + 1).validate(MAX_PAGE + 10).is_err());
    let twice = Rows {
        rows: vec![row("a"), row("a")],
        total: 2,
    };
    assert!(twice.validate(10).is_err());
    let params = |limit, query: &str| RowsParams {
        view: "v".into(),
        offset: 0,
        limit,
        query: query.into(),
    };
    assert!(params(MAX_PAGE, "x").is_valid());
    assert!(!params(0, "").is_valid());
    assert!(!params(MAX_PAGE + 1, "").is_valid());
    assert!(!params(1, &"q".repeat(MAX_QUERY + 1)).is_valid());
}

#[test]
fn events_use_a_tagged_wire_format() -> Result<(), serde_json::Error> {
    let event: PanelEvent = serde_json::from_str(r#"{"type":"select","row":"r1"}"#)?;
    assert_eq!(event, PanelEvent::Select { row: "r1".into() });
    let model: PanelModel = serde_json::from_str("{}")?;
    assert_eq!(model, PanelModel::default());
    Ok(())
}

#[test]
fn detail_tables_are_bounded_and_mono_text_is_optional() -> Result<(), serde_json::Error> {
    let table = |columns: usize, rows: usize, cell: &str| PanelModel {
        detail: Some(Detail {
            mono: true,
            table: Some(Table {
                columns: (0..columns).map(|index| index.to_string()).collect(),
                rows: vec![vec![cell.to_owned(); columns]; rows],
            }),
            ..Detail::default()
        }),
        ..PanelModel::default()
    };
    assert!(
        table(MAX_TABLE_COLUMNS, MAX_TABLE_ROWS, "x")
            .validate()
            .is_ok()
    );
    assert!(
        table(MAX_TABLE_COLUMNS, MAX_TABLE_ROWS, "")
            .validate()
            .is_ok()
    );
    assert!(table(0, 0, "x").validate().is_err());
    assert!(table(MAX_TABLE_COLUMNS + 1, 1, "x").validate().is_err());
    assert!(table(2, MAX_TABLE_ROWS + 1, "x").validate().is_err());
    assert!(table(2, 1, "a\nb").validate().is_err());
    assert!(
        table(1, 1, &"x".repeat(MAX_TABLE_CELL + 1))
            .validate()
            .is_err()
    );
    let wide = PanelModel {
        detail: Some(Detail {
            table: Some(Table {
                columns: vec!["a".into()],
                rows: vec![vec!["1".into(), "2".into()]],
            }),
            ..Detail::default()
        }),
        ..PanelModel::default()
    };
    assert!(wide.validate().is_err());
    // A detail section from before tables parses.
    let old: Detail = serde_json::from_str(r#"{"title":"T","rows":[]}"#)?;
    assert!(!old.mono && old.table.is_none());
    Ok(())
}
