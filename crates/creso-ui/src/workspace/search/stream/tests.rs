use std::error::Error;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use creso_projects::SearchOptions;

use super::{ProjectSearchRequest, SearchFailure, SearchStreamEvent, run_search_worker};

fn request(root: &Path, query: &str) -> ProjectSearchRequest {
    ProjectSearchRequest {
        root: root.to_path_buf(),
        query: query.to_owned(),
        options: SearchOptions::literal(true),
        respect_gitignore: true,
        include: String::new(),
        exclude: String::new(),
    }
}

/// How a search ended: the number of files it could not read, or why it did not run.
type SearchEnd = Result<usize, SearchFailure>;

/// Runs the search to its end: the files of all hits, and how it ended.
fn run(
    request: &ProjectSearchRequest,
    cancelled: bool,
) -> Result<(Vec<String>, SearchEnd), Box<dyn Error>> {
    let (tx, rx) = async_channel::unbounded();
    run_search_worker(request, &tx, Arc::new(AtomicBool::new(cancelled)));
    let mut files = Vec::new();
    loop {
        match rx.try_recv()? {
            SearchStreamEvent::Batch(hits) => {
                files.extend(hits.into_iter().map(|hit| hit.relative_path));
            }
            SearchStreamEvent::Done(done) => {
                files.sort();
                return Ok((files, done));
            }
        }
    }
}

#[test]
fn a_cancelled_search_sends_no_hits() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.txt"), "hello\n")?;
    let request = request(dir.path(), "hello");
    let (files, done) = run(&request, false)?;
    assert_eq!(files, ["a.txt"]);
    assert!(matches!(done, Ok(0)));
    assert_eq!(run(&request, true)?.0, Vec::<String>::new());
    Ok(())
}

/// A bad pattern is shown at the query field, a bad filter instead of the results.
#[test]
fn an_invalid_pattern_and_an_invalid_filter_are_told_apart() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let mut bad_pattern = request(dir.path(), "(");
    bad_pattern.options.regex = true;
    assert!(matches!(
        run(&bad_pattern, false)?.1,
        Err(SearchFailure::Pattern(reason)) if !reason.is_empty()
    ));
    let mut bad_filter = request(dir.path(), "hello");
    bad_filter.include = String::from("{a");
    assert!(matches!(
        run(&bad_filter, false)?.1,
        Err(SearchFailure::Filter(reason)) if !reason.is_empty()
    ));
    Ok(())
}

#[cfg(unix)]
#[test]
fn the_end_says_how_many_files_could_not_be_read() -> Result<(), Box<dyn Error>> {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir()?;
    let locked = dir.path().join("locked.txt");
    fs::write(dir.path().join("a.txt"), "hello\n")?;
    fs::write(&locked, "hello\n")?;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000))?;
    if fs::read(&locked).is_ok() {
        // Running as root: permissions do not stop the search.
        return Ok(());
    }
    let (files, done) = run(&request(dir.path(), "hello"), false)?;
    assert_eq!(files, ["a.txt"]);
    assert!(matches!(done, Ok(1)));
    Ok(())
}
