//! Latency and throughput of the extension protocol against real extension processes, the SDK
//! examples `csv_table` and `byte_editor`, checked against `crates/creso-ui/perf-budgets.json`.
//!
//! Run through `./scripts/perf-check.sh` (it builds both programs and points `CRESO_PERF_BIN` at
//! them). Absolute times differ between machines, so every budget is a ratio to a reference
//! measured in the same run: the round trip to a trivial extension for latency, a fixed
//! in-process JSON workload for throughput. `CRESO_PERF_UPDATE=1` records the measured ratios
//! with headroom as the new budgets.
#![cfg(any(unix, windows))]

#[path = "support/extraction.rs"]
mod extraction;
#[path = "support/protocol_perf.rs"]
mod measure;

use std::collections::BTreeMap;
use std::error::Error;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use creso_core::Rope;
use creso_extension_api::editors::{Cell, Input, Selection};
use creso_extensions::editors::{
    EditorContribution, ExtensionEditors, OpenDocument, Surface, TextDelta, TextSync,
    validate_transaction,
};
use creso_extensions::session::{SessionProgram, SessionRegistry};
use measure::{Budgets, Report};

type TestResult = Result<(), Box<dyn Error>>;

const KEYSTROKES: usize = 300;
/// Keystrokes before the measured rounds, so that caches and allocations are warm.
const WARMUP_KEYSTROKES: usize = 30;
/// Measured rounds of `KEYSTROKES` each; every percentile is the lowest across the rounds.
const KEYSTROKE_ROUNDS: usize = 5;
/// Full runs before a measurement above its budget fails the check. The references are measured
/// before the extensions, so load that starts in between raises only one side of a ratio. A slower
/// code path is above its budget in every run.
const ATTEMPTS: usize = 3;
const SPARSE_BYTES: u64 = 8 << 30;
const HEX_PAGE: u32 = 64;
const HEX_PAGES: u64 = 100;
/// Measured opens of the sparse file; `hex_open` is the fastest.
const HEX_OPENS: usize = 3;

fn program(binary: &str) -> Result<SessionProgram, Box<dyn Error>> {
    let dir = std::env::var_os("CRESO_PERF_BIN")
        .map(PathBuf::from)
        .ok_or("CRESO_PERF_BIN is not set; run ./scripts/perf-check.sh")?;
    Ok(SessionProgram::from_binary(std::fs::read(dir.join(
        format!("{binary}{}", std::env::consts::EXE_SUFFIX),
    ))?))
}

fn contribution(id: &str, text_buffer: bool, binary: bool, extension: &str) -> EditorContribution {
    EditorContribution {
        id: id.into(),
        title: id.into(),
        extensions: if binary {
            Vec::new()
        } else {
            vec![extension.into()]
        },
        binary,
        text_buffer,
        default: true,
        surface: Surface::Grid,
    }
}

const fn at(row: u64, column: u16) -> Selection {
    Selection::new(Cell { row, column })
}

fn text_input(text: &str) -> Input {
    Input::text(text)
}

/// Median round trip of a trivial input to an extension that does no work.
fn protocol_floor() -> Result<Duration, Box<dyn Error>> {
    extraction::isolate()?;
    let bytes = std::fs::read(env!("CARGO_BIN_EXE_creso-fake-editor-extension"))?;
    let registry = Arc::new(SessionRegistry::default());
    let editors = ExtensionEditors::new(
        1,
        "perf.floor",
        SessionProgram::from_binary(bytes),
        &[contribution("grid", false, false, "grid")],
        registry,
    );
    let (doc, _) = editors.open("grid", "/tmp/floor.grid")?;
    for _ in 0..WARMUP_KEYSTROKES {
        doc.input(text_input("a"), at(5, 0), 20)?;
    }
    let mut samples = Vec::new();
    for _ in 0..KEYSTROKES {
        let start = Instant::now();
        doc.input(text_input("a"), at(5, 0), 20)?;
        samples.push(start.elapsed());
    }
    Ok(measure::percentile(&mut samples, 50))
}

fn tables() -> Result<(Arc<SessionRegistry>, ExtensionEditors), Box<dyn Error>> {
    let registry = Arc::new(SessionRegistry::default());
    let editors = ExtensionEditors::new(
        2,
        "perf.tables",
        program("examples/csv_table")?,
        &[contribution("table", true, false, "csv")],
        Arc::clone(&registry),
    );
    Ok((registry, editors))
}

fn csv(rows: usize, columns: usize, width: usize) -> String {
    let cell = "x".repeat(width);
    let row = vec![cell; columns].join(",");
    format!("{row}\n").repeat(rows)
}

/// Applies the transaction of a cell edit to the host rope and returns the sync to send.
fn apply(
    tx: &creso_extension_api::editors::Transaction,
    revision: u64,
    rope: &mut Rope,
) -> Result<TextSync, Box<dyn Error>> {
    validate_transaction(tx, revision, rope)?;
    let mut changes = Vec::new();
    for edit in tx.edits.iter().rev() {
        rope.remove(edit.range.clone());
        rope.insert(edit.range.start, &edit.text);
        changes.push(TextDelta {
            new_end: edit.range.start + edit.text.len(),
            range: edit.range.clone(),
            after: rope.clone(),
        });
    }
    Ok(TextSync::Changes(changes))
}

/// A cell edit in CSV through the real `csv_table` process: commit, apply to the host text, and
/// sync the change back. Returns `KEYSTROKE_ROUNDS` rounds of samples after a warmup.
fn keystrokes() -> Result<Vec<Vec<Duration>>, Box<dyn Error>> {
    let (_registry, editors) = tables()?;
    let (doc, _) = editors.open("table", "/perf/typing.csv")?;
    let mut rope = Rope::from(csv(2_000, 8, 12).as_str());
    let mut revision = 1;
    doc.sync_text(revision, &TextSync::Snapshot(rope.clone()))?;
    let mut rounds: Vec<Vec<Duration>> = (0..KEYSTROKE_ROUNDS)
        .map(|_| Vec::with_capacity(KEYSTROKES))
        .collect();
    for n in 0..WARMUP_KEYSTROKES + KEYSTROKES * KEYSTROKE_ROUNDS {
        let selection = at(u64::try_from(n % 1_500)?, u16::try_from(n % 8)?);
        let letter = char::from(b'a' + u8::try_from(n % 26)?).to_string();
        let start = Instant::now();
        let effect = doc.input(Input::submit("edit", letter, false), selection, 40)?;
        let tx = effect.transaction.ok_or("the edit made no transaction")?;
        let sync = apply(&tx, revision, &mut rope)?;
        revision += 1;
        doc.sync_text(revision, &sync)?;
        let elapsed = start.elapsed();
        if let Some(round) = n
            .checked_sub(WARMUP_KEYSTROKES)
            .and_then(|measured| rounds.get_mut(measured / KEYSTROKES))
        {
            round.push(elapsed);
        }
    }
    Ok(rounds)
}

fn timed<T>(work: impl FnOnce() -> Result<T, Box<dyn Error>>) -> Result<Duration, Box<dyn Error>> {
    let start = Instant::now();
    work()?;
    Ok(start.elapsed())
}

/// A 4 MiB transaction (a paste over a block) and a page of 256 columns.
fn tables_throughput() -> Result<BTreeMap<&'static str, Duration>, Box<dyn Error>> {
    let (_registry, editors) = tables()?;
    let (doc, _) = editors.open("table", "/perf/wide.csv")?;
    let wide = csv(48, 96, 1024);
    let original = Rope::from(wide.as_str());
    doc.sync_text(1, &TextSync::Snapshot(original.clone()))?;
    let block = Selection::new(Cell { row: 47, column: 0 }).with_anchor(Cell::default());
    let mut times = BTreeMap::new();
    let paste = Input::paste("updated");
    let mut transaction = None;
    times.insert(
        "text_transaction_4mib",
        timed(|| {
            transaction = doc.input(paste, block, 12)?.transaction;
            Ok(())
        })?,
    );
    let tx = transaction.ok_or("no transaction")?;
    let size: usize = tx.edits.iter().map(|edit| edit.text.len()).sum();
    if size < 4 << 20 {
        return Err(format!("the transaction has only {size} bytes").into());
    }
    validate_transaction(&tx, 1, &original)?;

    doc.sync_text(
        2,
        &TextSync::Snapshot(Rope::from(csv(64, 256, 64).as_str())),
    )?;
    times.insert(
        "columns_256_page",
        timed(|| {
            let page = doc.rows(0, 64)?;
            if page.rows.iter().any(|row| row.cells.len() != 256) {
                return Err("not 256 columns".into());
            }
            Ok(())
        })?,
    );
    Ok(times)
}

/// Opens a sparse 8 GiB file, jumps to its end and scrolls 100 pages.
///
/// The session starts on a small file first, outside the measurement: starting it writes a new
/// executable and runs it for the first time, which the operating system may scan (macOS does)
/// for a time that depends on the machine's load, not on the extension. Like the other
/// throughput entries, `hex_open` measures the protocol and the extension's own work, as the best
/// of `HEX_OPENS` opens.
fn bytes_throughput() -> Result<BTreeMap<&'static str, Duration>, Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sparse.bin");
    std::fs::File::create(&path)?.set_len(SPARSE_BYTES)?;
    let warm = dir.path().join("warm.bin");
    std::fs::write(&warm, [0_u8])?;
    let registry = Arc::new(SessionRegistry::default());
    let editors = ExtensionEditors::new(
        3,
        "perf.bytes",
        program("examples/byte_editor")?,
        &[contribution("hex", false, true, "bin")],
        registry,
    );
    // Keeps the session running while the measured documents open and close.
    let _session = editors.open("hex", &warm.to_string_lossy())?;
    let mut times = BTreeMap::new();
    let mut opened: Option<(OpenDocument, creso_extensions::editors::Layout)> = None;
    let mut opens = Vec::with_capacity(HEX_OPENS);
    for _ in 0..HEX_OPENS {
        // Closes the previous document first, so each open is the only one in flight.
        opened = None;
        opens.push(timed(|| {
            opened = Some(editors.open("hex", &path.to_string_lossy())?);
            Ok(())
        })?);
    }
    times.insert("hex_open", opens.into_iter().min().ok_or("not opened")?);
    let (doc, layout) = opened.ok_or("not opened")?;
    let page = u64::from(HEX_PAGE);
    if layout.rows < page * (HEX_PAGES + 1) {
        return Err("the file has too few rows".into());
    }
    let last = layout.rows - page;
    times.insert(
        "hex_jump_to_end",
        timed(|| {
            doc.input(
                Input::submit("goto", format!("{:#x}", SPARSE_BYTES - 1), false),
                at(0, 0),
                HEX_PAGE,
            )?;
            doc.rows(last, HEX_PAGE)?;
            Ok(())
        })?,
    );
    times.insert(
        "hex_scroll_100_pages",
        timed(|| {
            for n in 1..=HEX_PAGES {
                let rows = doc.rows(last - n * page, HEX_PAGE)?;
                if rows.rows.len() != HEX_PAGE as usize {
                    return Err("short page".into());
                }
            }
            Ok(())
        })?,
    );
    Ok(times)
}

/// Measures everything once, the references included.
fn measured_report() -> Result<Report, Box<dyn Error>> {
    let mut report = Report::new(protocol_floor()?, measure::json_reference());
    let mut rounds = keystrokes()?;
    report.latency(
        "keystroke_median",
        measure::best_percentile(&mut rounds, 50),
    );
    report.latency("keystroke_p95", measure::best_percentile(&mut rounds, 95));
    for (name, time) in tables_throughput()?.into_iter().chain(bytes_throughput()?) {
        report.throughput(name, time);
    }
    Ok(report)
}

#[test]
#[ignore = "run through scripts/perf-check.sh"]
fn protocol_stays_within_budgets() -> TestResult {
    let mut stderr = std::io::stderr();
    let path = measure::budget_path();
    if measure::update_requested() {
        let report = measured_report()?;
        writeln!(stderr, "{}", report.table())?;
        std::fs::write(&path, report.budgets().to_json()?)?;
        writeln!(stderr, "Updated {}", path.display())?;
        return Ok(());
    }
    let budgets = Budgets::read(&path)?;
    let mut failures = Vec::new();
    for attempt in 1..=ATTEMPTS {
        let report = measured_report()?;
        writeln!(stderr, "{}", report.table())?;
        failures = report.check(&budgets);
        if failures.is_empty() {
            return Ok(());
        }
        writeln!(
            stderr,
            "Run {attempt} of {ATTEMPTS}: {}",
            failures.join("; ")
        )?;
    }
    Err(failures.join("\n").into())
}
