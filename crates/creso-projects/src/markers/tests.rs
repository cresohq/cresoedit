use std::error::Error;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use proptest::prelude::*;

use super::{
    LineMarker, MarkerHit, MarkerQuery, MarkerSet, MarkerSyntax, filter_marker_hits,
    relocate_marker, scan_text_markers, search_project_markers,
};

type TestResult = Result<(), Box<dyn Error>>;

fn defaults() -> MarkerSet {
    MarkerSet::new(&["TODO", "FIXME", "HACK"])
}

fn scan(path: &str, text: &str, markers: &MarkerSet) -> Vec<LineMarker> {
    let mut out = Vec::new();
    if let Some(syntax) = MarkerSyntax::for_path(Path::new(path)) {
        scan_text_markers(text.as_bytes(), syntax, markers, |hit| {
            out.push(hit);
            true
        });
    }
    out
}

fn summary(found: &[LineMarker]) -> Vec<(usize, usize, String, String)> {
    found
        .iter()
        .map(|hit| {
            (
                hit.line_number,
                hit.column,
                hit.marker.to_string(),
                hit.message.clone(),
            )
        })
        .collect()
}

fn first_message(found: &[LineMarker]) -> Option<&str> {
    found.first().map(|hit| hit.message.as_str())
}

fn first_marker(found: &[LineMarker]) -> Option<&str> {
    found.first().map(|hit| hit.marker.as_ref())
}

fn hit(path: &str, line: usize, marker: &str, message: &str) -> MarkerHit {
    MarkerHit {
        full_path: Path::new("/p").join(path),
        relative_path: path.to_owned(),
        line_number: line,
        column: 1,
        marker: Arc::from(marker),
        message: message.to_owned(),
    }
}

#[test]
fn markers_match_whole_words_only() {
    let text = "// TODOS later\n// MY_TODO x\n// todo lower\n// XTODO\n// TODO: real one\n";
    assert_eq!(
        summary(&scan("a.rs", text, &defaults())),
        vec![(5, 4, "TODO".to_owned(), "real one".to_owned())]
    );
}

#[test]
fn messages_drop_owner_tags_separators_and_comment_ends() {
    let text = "/* FIXME(bob): close the file */\n# HACK - quick fix\n<!-- TODO: docs -->";
    assert_eq!(
        summary(&scan("a.c", text, &defaults()))
            .into_iter()
            .map(|(_, _, marker, message)| (marker, message))
            .collect::<Vec<_>>(),
        vec![("FIXME".to_owned(), "close the file".to_owned())]
    );
    assert_eq!(
        first_message(&scan("a.py", "x = 1  # HACK - quick fix", &defaults())),
        Some("quick fix")
    );
    assert_eq!(
        first_message(&scan("a.html", "<!-- TODO: docs -->", &defaults())),
        Some("docs")
    );
}

#[test]
fn marker_like_strings_in_code_are_not_markers() {
    let text = "let s = \"TODO: not a marker\";\nlet t = 'HACK';\nlet todo_list = TODO_LIST; // FIXME: real";
    assert_eq!(
        summary(&scan("a.ts", text, &defaults())),
        vec![(3, 31, "FIXME".to_owned(), "real".to_owned())]
    );
}

#[test]
fn markdown_and_txt_match_plain_text() {
    let text = "# Notes\n- [ ] TODO: write the guide\nNothing here\n";
    assert_eq!(
        summary(&scan("README.md", text, &defaults())),
        vec![(2, 7, "TODO".to_owned(), "write the guide".to_owned())]
    );
    assert_eq!(scan("notes.txt", "FIXME later", &defaults()).len(), 1);
    assert_eq!(scan("LICENSE", "TODO", &defaults()), Vec::new());
}

#[test]
fn unknown_extensions_use_common_comment_styles() {
    let text = "<script>\nconst s = \"TODO no\"; // TODO: yes\n</script>";
    assert_eq!(
        summary(&scan("App.vue", text, &defaults())),
        vec![(2, 25, "TODO".to_owned(), "yes".to_owned())]
    );
}

#[test]
fn custom_markers_replace_the_defaults() {
    let markers = MarkerSet::new(&[" NOTE ", "XXX", "NOTE", ""]);
    assert_eq!(markers.words().len(), 2);
    let text = "// TODO: ignored\n// NOTE: kept\n// XXX\n";
    assert_eq!(
        summary(&scan("a.go", text, &markers)),
        vec![
            (2, 4, "NOTE".to_owned(), "kept".to_owned()),
            (3, 4, "XXX".to_owned(), String::new()),
        ]
    );
}

#[test]
fn the_leftmost_marker_wins_and_columns_count_characters() {
    let markers = MarkerSet::new(&["TODO", "TODO!"]);
    let found = scan("a.md", "äö FIXME TODO! x HACK", &defaults());
    assert_eq!(
        summary(&found),
        vec![(1, 4, "FIXME".to_owned(), "TODO! x HACK".to_owned())]
    );
    // `TODO!` is not a whole word in `TODO!x`, the shorter `TODO` is.
    let found = scan("a.md", "TODO!x", &markers);
    assert_eq!(first_marker(&found), Some("TODO"));
    let found = scan("a.md", "TODO! x", &markers);
    assert_eq!(first_marker(&found), Some("TODO!"));
}

#[test]
fn queries_filter_by_marker_and_text() {
    let markers = defaults();
    let hits = vec![
        hit("src/login.rs", 3, "TODO", "check the session"),
        hit("src/main.rs", 9, "FIXME", "Login fails offline"),
        hit("docs/a.md", 1, "TODO", "write docs"),
    ];
    let pick = |raw: &str| -> Vec<usize> {
        let query = MarkerQuery::parse(raw, &markers);
        filter_marker_hits(&hits, &query, 10)
            .into_iter()
            .map(|hit| hit.line_number)
            .collect()
    };
    assert_eq!(pick(""), vec![3, 9, 1]);
    assert_eq!(pick("todo"), vec![3, 1]);
    assert_eq!(pick("FIXME"), vec![9]);
    assert_eq!(pick("todo login"), vec![3]);
    assert_eq!(pick("login"), vec![3, 9]);
    assert_eq!(pick("hack"), Vec::<usize>::new());
    assert_eq!(pick("write docs"), vec![1]);
    let query = MarkerQuery::parse("", &markers);
    assert_eq!(filter_marker_hits(&hits, &query, 1).len(), 1);
}

#[test]
fn relocation_follows_edits_above_the_marker() {
    let found = hit("a.rs", 2, "TODO", "fix it");
    let original = "fn a() {}\n// TODO: fix it\n";
    assert_eq!(relocate_marker(original, &found), Some((2, 4)));
    let edited = "use x;\nuse y;\n\nfn a() {}\n    // TODO: fix it\n";
    assert_eq!(relocate_marker(edited, &found), Some((5, 8)));
    let other_message = "// TODO: something else\n";
    assert_eq!(relocate_marker(other_message, &found), None);
    let nearest = "// TODO: fix it\nx\nx\n// TODO: fix it\n";
    let found = hit("a.rs", 3, "TODO", "fix it");
    assert_eq!(relocate_marker(nearest, &found), Some((4, 4)));
}

fn project_search(
    root: &Path,
    respect_gitignore: bool,
    max_results: usize,
) -> (Vec<MarkerHit>, super::MarkerSearchSummary) {
    let collected = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&collected);
    let summary = search_project_markers(
        root,
        &defaults(),
        respect_gitignore,
        max_results,
        Arc::new(AtomicBool::new(false)),
        move |batch| {
            if let Ok(mut all) = sink.lock() {
                all.extend(batch);
            }
            true
        },
    );
    let mut hits = collected
        .lock()
        .map_or_else(|_| Vec::new(), |all| all.clone());
    hits.sort_by(|a, b| (&a.relative_path, a.line_number).cmp(&(&b.relative_path, b.line_number)));
    (hits, summary)
}

#[test]
fn project_search_respects_ignores_and_skips_binaries() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join(".gitignore"), "ignored/\n")?;
    fs::create_dir_all(root.join("ignored"))?;
    fs::create_dir_all(root.join("node_modules/pkg"))?;
    fs::create_dir_all(root.join("src"))?;
    fs::write(
        root.join("src/main.rs"),
        "fn main() {}\n// TODO: first\n// FIXME second\n",
    )?;
    fs::write(root.join("ignored/a.rs"), "// TODO: ignored\n")?;
    fs::write(root.join("node_modules/pkg/i.js"), "// TODO: vendored\n")?;
    fs::write(root.join("blob.txt"), b"TODO: binary\0\x01\x02")?;

    let (hits, summary) = project_search(root, true, 100);
    let found: Vec<(&str, usize)> = hits
        .iter()
        .map(|hit| (hit.relative_path.as_str(), hit.line_number))
        .collect();
    assert_eq!(found, vec![("src/main.rs", 2), ("src/main.rs", 3)]);
    assert!(!summary.truncated && !summary.cancelled);
    assert!(hits.iter().all(|hit| hit.full_path.is_absolute()));

    let (hits, _) = project_search(root, false, 100);
    assert!(hits.iter().any(|hit| hit.relative_path == "ignored/a.rs"));
    assert!(
        !hits
            .iter()
            .any(|hit| hit.relative_path.starts_with("node_modules"))
    );
    Ok(())
}

#[test]
fn project_search_stops_at_the_limit_and_on_cancel() -> TestResult {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.rs"), "// TODO a\n// TODO b\n// TODO c\n")?;
    let (hits, summary) = project_search(dir.path(), true, 2);
    assert_eq!(hits.len(), 2);
    assert!(summary.truncated);

    let cancelled = search_project_markers(
        dir.path(),
        &defaults(),
        true,
        10,
        Arc::new(AtomicBool::new(true)),
        |_| true,
    );
    assert!(cancelled.cancelled);
    Ok(())
}

proptest! {
    #[test]
    fn scanning_any_text_finds_whole_words_inside_the_line(text in "[ -~\n\"/*#äTODOFIXME_]{0,200}") {
        let markers = defaults();
        let lines: Vec<&str> = text.split('\n').collect();
        for found in scan("a.rs", &text, &markers).into_iter().chain(scan("a.md", &text, &markers)) {
            let line = lines.get(found.line_number - 1).copied().unwrap_or("");
            let start: usize = line.chars().take(found.column - 1).map(char::len_utf8).sum();
            let rest = line.get(start..).unwrap_or("");
            prop_assert!(rest.starts_with(found.marker.as_ref()));
        }
    }
}

#[cfg(unix)]
#[test]
fn project_search_counts_files_it_could_not_read() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.rs"), "// TODO a\n")?;
    let locked = dir.path().join("b.rs");
    fs::write(&locked, "// TODO b\n")?;
    assert_eq!(project_search(dir.path(), true, 100).1.unreadable, 0);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000))?;
    if fs::read(&locked).is_ok() {
        return Ok(()); // Root reads everything.
    }
    let (hits, summary) = project_search(dir.path(), true, 100);
    assert_eq!((hits.len(), summary.unreadable), (1, 1));
    Ok(())
}
