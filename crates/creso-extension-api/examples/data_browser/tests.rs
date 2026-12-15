use std::error::Error;

use creso_extension_api::ui::HostAction;

use super::*;

fn rows(browser: &mut Browser, view: &str, offset: usize, limit: usize, query: &str) -> Rows {
    browser.rows(&RowsParams {
        view: view.into(),
        offset,
        limit,
        query: query.into(),
    })
}

#[test]
fn pages_come_from_a_million_records_without_building_them() -> Result<(), Box<dyn Error>> {
    let mut browser = Browser::default();
    let page = rows(&mut browser, "records", 999_950, 100, "");
    assert_eq!(page.total, 1_000_000);
    assert_eq!(page.rows.len(), 50);
    page.validate(100)?;
    assert_eq!(
        page.rows.first().map(|row| row.title.as_str()),
        Some("Record 0999950")
    );
    browser.reversed = true;
    let first = rows(&mut browser, "records", 0, 1, "");
    assert_eq!(
        first.rows.first().map(|row| row.id.as_str()),
        Some("999999")
    );
    Ok(())
}

#[test]
fn searching_filters_and_counts_matches() -> Result<(), Box<dyn Error>> {
    let mut browser = Browser::default();
    let page = rows(&mut browser, "records", 0, 100, "99999");
    page.validate(100)?;
    let ids: Vec<&str> = page.rows.iter().map(|row| row.id.as_str()).collect();
    // 99999, 999990 to 999999 and 199999 to 899999.
    assert_eq!(page.total, 19);
    assert_eq!(ids.first(), Some(&"99999"));
    assert!(
        rows(&mut browser, "records", 0, 10, "nothing")
            .rows
            .is_empty()
    );
    Ok(())
}

#[test]
fn models_stay_within_the_limits_and_follow_the_selection() -> Result<(), Box<dyn Error>> {
    let mut browser = Browser::default();
    ViewModel::Panel(Box::new(browser.records_model())).validate()?;
    ViewModel::Panel(Box::new(browser.tasks_model())).validate()?;
    let select = browser.event(EventParams {
        view: "records".into(),
        event: PanelEvent::Select { row: "42".into() },
    });
    assert!(select.refresh);
    let model = browser.records_model();
    assert_eq!(model.selected.as_deref(), Some("42"));
    assert_eq!(model.detail.map(|detail| detail.rows.len()), Some(3));
    Ok(())
}

#[test]
fn the_form_adds_tasks_and_rows_can_be_marked_done() -> Result<(), Box<dyn Error>> {
    let mut browser = Browser::default();
    let submit = |browser: &mut Browser, title: &str| {
        browser.event(EventParams {
            view: "tasks".into(),
            event: PanelEvent::Submit {
                values: [
                    ("title".to_owned(), Value::from(title)),
                    ("priority".to_owned(), Value::from("high")),
                ]
                .into(),
            },
        })
    };
    assert!(!submit(&mut browser, "  ").refresh);
    assert!(submit(&mut browser, "Write docs").refresh);
    assert_eq!(browser.tasks_model().total, 1);
    browser.event(EventParams {
        view: "tasks".into(),
        event: PanelEvent::Select { row: "0".into() },
    });
    let page = rows(&mut browser, "tasks", 0, 10, "");
    assert_eq!(page.rows.first().map(|row| row.tone), Some(Tone::Success));
    browser.event(EventParams {
        view: "tasks".into(),
        event: PanelEvent::Action {
            action: "clear".into(),
        },
    });
    assert_eq!(browser.tasks_model().total, 0);
    Ok(())
}

fn submit(query: &mut query::Query, table: &str, filter: &str) -> Activation {
    query.event(PanelEvent::Submit {
        values: [
            ("table".to_owned(), Value::from(table)),
            ("filter".to_owned(), Value::from(filter)),
        ]
        .into(),
    })
}

#[test]
fn a_query_shows_a_bounded_table_and_drives_the_open_tab() -> Result<(), Box<dyn Error>> {
    let mut query = query::Query::in_project(Some("/work/app".into()));
    let answer = submit(&mut query, "records", "99999");
    assert!(answer.refresh);
    answer.validate()?;
    assert_eq!(
        answer.action,
        Some(HostAction::EditorInput {
            path: "/work/app/sample.browse".into(),
            input: editors::Input::Command {
                id: "table:records".into()
            },
        })
    );
    let model = query.model();
    ViewModel::Panel(Box::new(model.clone())).validate()?;
    let detail = model.detail.ok_or("no detail")?;
    assert!(detail.mono);
    let table = detail.table.ok_or("no table")?;
    assert_eq!(table.columns, ["Id", "Title", "State"]);
    assert_eq!(table.rows.len(), 19);
    assert_eq!(
        table
            .rows
            .first()
            .and_then(|row| row.first())
            .map(String::as_str),
        Some("99999")
    );
    let all = submit(&mut query, "records", "");
    all.validate()?;
    let detail = query.model().detail.ok_or("no detail")?;
    assert_eq!(detail.table.map(|table| table.rows.len()), Some(100));
    assert!(!submit(&mut query, "nope", "").refresh);
    Ok(())
}

#[test]
fn without_a_local_project_the_panel_does_not_name_a_file() {
    let mut query = query::Query::default();
    assert_eq!(submit(&mut query, "states", "").action, None);
    assert!(
        query
            .event(PanelEvent::Action {
                action: "open".into()
            })
            .message
            .is_some()
    );
    let remote = query::Query::in_project(Some("ssh://host/work".into()));
    assert_eq!(remote.model().actions.len(), 1);
}

#[test]
fn the_grid_switches_tables_by_command() -> Result<(), Box<dyn Error>> {
    let mut grid = grid::Grid::default();
    assert_eq!(grid.layout().rows, 1_000_000);
    let params = |id: &str| editors::InputParams {
        input: editors::Input::Command { id: id.into() },
        selection: editors::Selection::default(),
        visible_rows: 20,
        view_page: None,
        clipboard_path: None,
    };
    let effect = grid.input(&params("table:states"));
    assert_eq!(effect.layout.map(|layout| layout.rows), Some(5));
    assert_eq!(
        grid.input(&params("table:unknown")),
        editors::Effect::default()
    );
    let rows = grid.rows(&editors::RowsParams {
        start: 3,
        count: 10,
    });
    assert_eq!(rows.rows.len(), 2);
    Ok(())
}
