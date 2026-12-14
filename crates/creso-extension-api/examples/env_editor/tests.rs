use creso_extension_api::editors::{Cell, Changed, Input, InputParams, Selection};

use super::{EnvFile, Line, parse, serialize};

fn file(text: &str) -> EnvFile {
    let lines = parse(text);
    EnvFile {
        saved: lines.clone(),
        lines,
        ..EnvFile::default()
    }
}

fn at(row: u64, column: u16, input: Input) -> InputParams {
    InputParams {
        input,
        selection: Selection {
            cursor: Cell { row, column },
            anchor: None,
        },
        visible_rows: 20,
        view_page: None,
        clipboard_path: None,
    }
}

#[test]
fn comments_and_blank_lines_survive_a_round_trip() {
    let text = "# database\nHOST=localhost\n\nURL=postgres://a=b\n";
    let lines = parse(text);
    assert_eq!(lines.len(), 4);
    assert_eq!(
        lines.get(3),
        Some(&Line::Variable {
            key: "URL".into(),
            value: "postgres://a=b".into()
        })
    );
    assert_eq!(serialize(&lines), text);
}

#[test]
fn typing_edits_the_cell_and_undo_restores_it() {
    let mut env = file("HOST=local\n# note\n");
    let effect = env.input(at(
        0,
        1,
        Input::Text {
            text: "host".into(),
        },
    ));
    assert_eq!(effect.changed, Changed::Rows { start: 0, count: 1 });
    assert_eq!(effect.dirty, Some(true));
    assert_eq!(serialize(&env.lines), "HOST=localhost\n# note\n");

    // Comments are not editable.
    let effect = env.input(at(1, 0, Input::Text { text: "x".into() }));
    assert_eq!(effect.changed, Changed::Nothing);

    let effect = env.input(at(0, 1, Input::Undo));
    assert_eq!(effect.dirty, Some(false));
    assert_eq!(serialize(&env.lines), "HOST=local\n# note\n");
    env.input(at(0, 1, Input::Redo));
    assert_eq!(serialize(&env.lines), "HOST=localhost\n# note\n");
}

#[test]
fn enter_adds_a_row_below_and_copy_reads_the_cell() {
    let mut env = file("A=1\nB=2\n");
    let effect = env.input(at(
        0,
        0,
        Input::Key {
            key: "enter".into(),
            modifiers: Default::default(),
        },
    ));
    assert_eq!(effect.layout.map(|layout| layout.rows), Some(3));
    assert_eq!(serialize(&env.lines), "A=1\nNEW_VARIABLE=\nB=2\n");
    let copied = env.input(at(2, 1, Input::Copy));
    assert_eq!(copied.clipboard.as_deref(), Some("2"));
    assert_eq!(env.row(2).map(|row| row.cells.len()), Some(2));
}
