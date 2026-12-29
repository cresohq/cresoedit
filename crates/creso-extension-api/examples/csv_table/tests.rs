use creso_extension_api::editors::{
    Cell, Changed, Effect, Input, InputParams, MAX_COLUMNS, Modifiers, Replacement, RowsParams,
    Selection, TextUpdate, method, transfer, valid_text,
};
use creso_extension_api::session::Reply;
use creso_extension_api::testing;

use super::{Grid, column_name};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// CresoEdit's side: the text, and the table that follows it.
struct Host {
    text: String,
    revision: u64,
    grid: Grid,
}

fn open(text: &str) -> Host {
    let mut grid = Grid::default();
    let edits = vec![Replacement::new(0..0, text)];
    grid.update(TextUpdate::new(1, true, true, edits));
    Host {
        text: text.to_owned(),
        revision: 1,
        grid,
    }
}

const fn cell(row: u64, column: u16) -> Cell {
    Cell { row, column }
}

impl Host {
    /// Sends an input and applies the transaction it answers with.
    fn input(&mut self, input: Input, selection: Selection) -> Result<Effect, String> {
        let effect = self.grid.input(&InputParams::new(input, selection))?;
        if let Some(transaction) = &effect.transaction {
            let edits = testing::apply(transaction, self.revision, &mut self.text)
                .map_err(|error| error.to_string())?;
            self.revision += 1;
            let update = TextUpdate::new(self.revision, false, true, edits);
            return Ok(self.grid.update(update));
        }
        Ok(effect)
    }

    /// The table after the edits must equal one that reads the text for the first time.
    fn check(&self) {
        let count = RowsParams::new(0, 512);
        let fresh = open(&self.text).grid;
        assert_eq!(self.grid.rows(&count), fresh.rows(&count), "{}", self.text);
        assert_eq!(self.grid.layout(), fresh.layout());
    }
}

#[test]
fn an_edit_keeps_the_bytes_of_every_other_cell() -> TestResult {
    let mut host = open("a,\"b \"\"x\"\"\",007\n\"1\n2\",ü,\nlast\n");
    let changed = host.input(
        Input::submit("edit", "ä", false),
        Selection::new(cell(1, 1)),
    )?;
    assert_eq!(host.text, "a,\"b \"\"x\"\"\",007\n\"1\n2\",ä,\nlast\n");
    assert_eq!(changed.changed, Changed::All, "a quoted record");
    host.check();
    // A value that needs quotes, in a record that has fewer cells.
    host.input(
        Input::submit("edit", "x,\"y", false),
        Selection::new(cell(2, 2)),
    )?;
    assert!(
        host.text.ends_with("\nlast,,\"x,\"\"y\"\n"),
        "{}",
        host.text
    );
    assert_eq!(host.grid.table.value(2, 2), "x,\"y");
    host.check();
    Ok(())
}

#[test]
fn a_plain_edit_updates_one_row() -> TestResult {
    let mut host = open("a,b\nc,d\ne,f");
    for (row, value) in [(1, "longer"), (0, ""), (2, "end")] {
        let effect = host.input(
            Input::submit("edit", value, false),
            Selection::new(cell(row, 1)),
        )?;
        let one = Changed::Rows {
            start: row,
            count: 1,
        };
        assert_eq!((effect.changed, effect.layout), (one, None), "{value}");
        host.check();
    }
    assert_eq!(host.text, "a,\nc,longer\ne,end");
    Ok(())
}

#[test]
fn changes_of_the_text_arrive_in_the_table() {
    // Typed in the text editor: inside a cell, a new cell, a new row, a quote, and removals.
    for (range, text) in [
        (0..1, "xyz"),
        (1..1, ",new"),
        (3..3, "\nrow,1"),
        (0..0, "\""),
        (3..4, ""),
        (0..8, ""),
    ] {
        let mut host = open("a,b\nc,d\n");
        let edit = Replacement::new(range.clone(), text);
        host.text.replace_range(range, text);
        host.grid
            .update(TextUpdate::new(2, false, true, vec![edit]));
        host.check();
    }
}

#[test]
fn a_text_can_arrive_in_several_messages() {
    let mut grid = Grid::default();
    let part = |at: usize, text| vec![Replacement::new(at..at, text)];
    let first = grid.update(TextUpdate::new(1, true, false, part(0, "a,\"b\n")));
    assert_eq!(first, Effect::new());
    grid.update(TextUpdate::new(1, false, true, part(5, "c\",d")));
    assert_eq!(grid.table.value(0, 1), "b\nc");
    assert_eq!((grid.table.len(), grid.table.columns()), (1, 3));
}

#[test]
fn blocks_are_copied_pasted_and_cleared() -> TestResult {
    let mut host = open("1,2,3\n4,5,6\n7,8,9");
    let block = Selection::new(cell(1, 2)).with_anchor(cell(0, 1));
    let copied = host.input(Input::Copy, block)?.clipboard;
    assert_eq!(copied.as_deref(), Some("2\t3\n5\t6"));
    host.input(Input::paste("x"), block)?;
    assert_eq!(host.text, "1,x,x\n4,x,x\n7,8,9");
    host.input(Input::paste("a\tb\nc\td"), Selection::new(cell(1, 0)))?;
    assert_eq!(host.text, "1,x,x\na,b,x\nc,d,9");
    host.input(Input::key("delete", Modifiers::default()), block)?;
    assert_eq!(host.text, "1,,\na,,\nc,d,9");
    let below_the_end = host.input(Input::paste("a\nb"), Selection::new(cell(2, 0)));
    assert!(below_the_end.is_err());
    assert_eq!(host.text, "1,,\na,,\nc,d,9");
    host.input(Input::command("row"), Selection::new(cell(0, 0)))?;
    assert_eq!(host.text, "1,,\n,,\na,,\nc,d,9");
    host.check();
    Ok(())
}

#[test]
fn copied_cells_keep_line_breaks_tabs_and_quotes() -> TestResult {
    for value in ["1\n2", "a\tb", "\"quoted\"", "5\" pipe", "", "plain"] {
        let mut host = open("x,y\na,b\nc,d");
        let at = |row| Selection::new(cell(row, 0));
        host.input(Input::submit("edit", value, false), at(0))?;
        let copied = host.input(Input::Copy, at(0))?.clipboard;
        host.input(Input::paste(copied.ok_or("nothing copied")?), at(1))?;
        let column = [0, 1, 2].map(|row| host.grid.table.value(row, 0));
        assert_eq!(column, [value, value, "c"]);
        host.check();
    }
    // From a program that does not quote.
    let mut host = open("a\nb");
    let first = Selection::new(cell(0, 0));
    host.input(Input::paste("5\" pipe\r\n6\" pipe\r\n"), first)?;
    assert_eq!(host.grid.table.value(1, 0), "6\" pipe");
    Ok(())
}

#[test]
fn one_column_gets_and_loses_its_last_row() -> TestResult {
    for text in ["", "a", "a\n", "a\nb"] {
        let mut host = open(text);
        let last = host.grid.table.len() as u64 - 1;
        host.input(Input::command("row"), Selection::new(cell(last, 0)))?;
        assert_eq!(host.grid.table.len() as u64, last + 2, "{text:?}");
        host.check();
    }
    let mut host = open("a\nb");
    let delete = Input::key("delete", Modifiers::default());
    host.input(delete, Selection::new(cell(1, 0)))?;
    assert_eq!(host.text, "a\n");
    host.check();
    Ok(())
}

#[test]
fn clearing_cells_a_record_does_not_have_changes_nothing() -> TestResult {
    let mut host = open("a,b,c\nlast");
    let delete = Input::key("delete", Modifiers::default());
    host.input(delete, Selection::new(cell(1, 2)))?;
    assert_eq!((host.text.as_str(), host.revision), ("a,b,c\nlast", 1));
    Ok(())
}

#[test]
fn large_answers_go_out_in_parts() -> TestResult {
    let long = "x".repeat(3 * 1024 * 1024);
    let mut host = open(&format!("{long},b"));
    let params = InputParams::new(Input::Copy, Selection::default());
    let mut receiver = transfer::Receiver::default();
    let mut reply = host
        .grid
        .call(method::INPUT, serde_json::to_value(&params)?)?;
    let effect: Effect = loop {
        let part = match reply {
            Reply::Value(value) => serde_json::from_value(value)?,
            Reply::Encoded(json) => serde_json::from_str(json.get())?,
            other => return Err(format!("{other:?}").into()),
        };
        if let Some(json) = receiver.push(part)? {
            break serde_json::from_str(&json)?;
        }
        reply = host.grid.call(method::CHUNK, receiver.offset().into())?;
    };
    assert_eq!(effect.clipboard, Some(long));
    let shown = host.grid.rows(&RowsParams::new(0, 1));
    let mut cells = shown.rows.iter().flat_map(|row| &row.cells);
    assert!(cells.all(|cell| valid_text(&cell.text)), "shortened");
    Ok(())
}

#[test]
fn a_page_of_wide_rows_ends_early() {
    let row = vec!["w".repeat(900); MAX_COLUMNS].join(",");
    let host = open(&format!("{row}\n").repeat(20));
    let page = host.grid.rows(&RowsParams::new(0, 20)).rows.len();
    assert!((1..20).contains(&page), "{page}");
}

#[test]
fn columns_are_named_like_in_a_spreadsheet() {
    let names = [0, 25, 26, 51, 52, 701, 702].map(column_name);
    assert_eq!(names, ["A", "Z", "AA", "AZ", "BA", "ZZ", "AAA"]);
}
