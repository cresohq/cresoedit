use creso_core::{DocumentId, Rope};

use creso_projects::SearchOptions;

use super::{OpenBufferOutcome, OpenBufferSnapshot, ProjectReplaceRequest, replace_in_snapshots};

fn request(query: &str, replacement: &str) -> ProjectReplaceRequest {
    request_with(query, replacement, SearchOptions::literal(true))
}

fn request_with(query: &str, replacement: &str, options: SearchOptions) -> ProjectReplaceRequest {
    ProjectReplaceRequest {
        root: "/project".into(),
        query: query.to_owned(),
        replacement: replacement.to_owned(),
        options,
        respect_gitignore: true,
        include: String::new(),
        exclude: String::new(),
    }
}

#[test]
fn snapshots_are_replaced_with_their_revision() -> Result<(), Box<dyn std::error::Error>> {
    let (first, second) = (DocumentId::new(1), DocumentId::new(2));
    let snapshots = vec![
        OpenBufferSnapshot {
            doc_id: first,
            text: Rope::from_str("old and old\n"),
            revision: Some(3),
        },
        OpenBufferSnapshot {
            doc_id: second,
            text: Rope::from_str("nothing here\n"),
            revision: None,
        },
    ];

    let request = request("old", "new");
    let outcomes = replace_in_snapshots(&request, &request.pattern()?, snapshots);

    assert_eq!(
        outcomes.get(&first),
        Some(&OpenBufferOutcome {
            revision: Some(3),
            replaced: Some(("new and new\n".to_owned(), 2)),
        })
    );
    assert_eq!(
        outcomes.get(&second),
        Some(&OpenBufferOutcome {
            revision: None,
            replaced: None,
        })
    );
    Ok(())
}

#[test]
fn replacing_a_match_with_itself_changes_nothing() -> Result<(), Box<dyn std::error::Error>> {
    let same = request("same", "same");
    assert_eq!(same.replace_in(&same.pattern()?, "same text"), None);
    let other = request("x", "y");
    assert_eq!(other.replace_in(&other.pattern()?, "no match"), None);
    Ok(())
}

#[test]
fn open_tabs_use_the_regex_and_whole_word_options() -> Result<(), Box<dyn std::error::Error>> {
    let regex = request_with(
        "(r\\w+)\\(\\)",
        "$1!",
        SearchOptions {
            regex: true,
            whole_word: true,
            ..SearchOptions::default()
        },
    );
    // `x_run()` is not a whole word.
    assert_eq!(
        regex.replace_in(&regex.pattern()?, "run() x_run() stop()"),
        Some(("run! x_run() stop()".to_owned(), 1))
    );

    // A literal query is trimmed like Project Search; a regex keeps its spaces.
    let literal = request_with(" run ", "go", SearchOptions::literal(true));
    assert_eq!(
        literal.replace_in(&literal.pattern()?, "run x"),
        Some(("go x".to_owned(), 1))
    );
    let spaced = request_with(
        " +$",
        "",
        SearchOptions {
            regex: true,
            ..SearchOptions::default()
        },
    );
    assert_eq!(
        spaced.replace_in(&spaced.pattern()?, "a  \nb"),
        Some(("a\nb".to_owned(), 1))
    );

    let invalid = request_with(
        "(",
        "",
        SearchOptions {
            regex: true,
            ..SearchOptions::default()
        },
    );
    assert!(invalid.pattern().is_err());
    Ok(())
}
