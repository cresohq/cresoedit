use std::error::Error;
use std::ops::Range;
use std::path::{Path, PathBuf};

use creso_core::DocumentId;
use creso_extension_api::editors::Replacement;
use creso_extension_api::language::navigation::{MAX_RENAME_EDITS, MAX_RENAME_FILES};
use creso_extension_api::language::{FileEdit, Location, Locations, WorkspaceEdit};
use creso_extensions::language_tools::group_by_file;

use super::apply::{self, Now};
use super::definition::{
    Decision, DefinitionCache, Waited, decide, picker_targets, safe_range, target,
};
use super::references::{Entry, build_group, entries, step, summary};
use super::rename::same_revision;
use super::rename_plan::{PlanError, Source, Target, content_hash, plan};
use super::text::{FileText, LineIndex, floor_boundary, path_label, place, preview_of};
use gpui_kit::component::input::Rope;

fn location(path: &str, range: Range<usize>) -> Location {
    Location {
        path: path.into(),
        range,
    }
}

fn file_edit(path: &str, revision: Option<u64>, edits: &[(Range<usize>, &str)]) -> FileEdit {
    FileEdit {
        path: path.into(),
        revision,
        edits: edits
            .iter()
            .map(|(range, text)| Replacement {
                range: range.clone(),
                text: (*text).into(),
            })
            .collect(),
    }
}

fn text(content: &str) -> FileText {
    FileText::Text(content.into())
}

// Definitions: the fallback order and the hover cache.

#[test]
fn definitions_use_the_extension_answer_and_fall_back_otherwise() {
    let answer = Locations::new(vec![location("/a.rs", 1..2)]);
    assert_eq!(
        decide(Waited::Answer(Ok(Some(answer.clone())))),
        Decision::Use(answer)
    );
    // "Nothing here" is remembered for the position and revision ...
    assert_eq!(decide(Waited::Answer(Ok(None))), Decision::Nothing);
    assert_eq!(
        decide(Waited::Answer(Ok(Some(Locations::default())))),
        Decision::Nothing
    );
    // ... failures are not: a slow or broken extension is asked again next time.
    assert_eq!(decide(Waited::Answer(Err("boom".into()))), Decision::Failed);
    assert_eq!(decide(Waited::TimedOut), Decision::Failed);
    assert_eq!(decide(Waited::Stopped), Decision::Failed);
}

#[test]
fn origin_ranges_are_clamped_to_the_text() {
    let text = Rope::from("héllo");
    assert_eq!(safe_range(&text, &(0..2)), 0..1, "inside `é`");
    assert_eq!(safe_range(&text, &(1..99)), 1..6, "past the end");
    assert_eq!(
        safe_range(&text, &Range { start: 9, end: 3 }),
        6..6,
        "reversed and past the end"
    );
    assert_eq!(text.slice(safe_range(&text, &(3..99))).to_string(), "llo");
}

#[test]
fn rename_needs_the_revision_of_the_name_input() {
    assert!(same_revision(Some((1, 4)), Some((1, 4))));
    assert!(!same_revision(Some((1, 4)), Some((1, 5))), "typed since");
    assert!(!same_revision(Some((1, 4)), Some((2, 4))), "reopened since");
    assert!(!same_revision(Some((1, 4)), None), "no tool any more");
    assert!(!same_revision(None, None));
}

#[test]
fn hover_cache_answers_inside_the_symbol_once_per_revision() {
    let mut cache = DefinitionCache::default();
    cache.put(7, 3, 10, 8..14, "answer");
    assert_eq!(cache.get(7, 3, 10), Some("answer"));
    assert_eq!(cache.get(7, 3, 13), Some("answer"), "same symbol");
    assert_eq!(cache.get(7, 3, 14), None, "past the symbol");
    assert_eq!(cache.get(7, 4, 10), None, "newer revision");
    assert_eq!(cache.get(8, 3, 10), None, "other document");
    // An empty origin still matches its own offset.
    cache.put(7, 3, 20, 20..20, "none");
    assert_eq!(cache.get(7, 3, 20), Some("none"));
    // A new revision drops the old answers of that document.
    cache.put(7, 4, 1, 0..2, "new");
    assert_eq!(cache.get(7, 3, 10), None);
    assert_eq!(cache.len(), 1);
    for offset in 0..40 {
        cache.put(9, 1, offset, offset..offset + 1, "many");
    }
    assert!(cache.len() <= 16, "the cache stays small");
}

#[test]
fn definition_targets_get_lines_columns_and_picker_entries() {
    let content = "fn main() {\n    let héllo = 1;\n}\n";
    let start = content.find("héllo").unwrap_or_default();
    let found = target(&location("/p/src/a.rs", start..start + 6), &text(content));
    assert_eq!((found.line, found.column), (2, 9));
    assert_eq!(found.line_text, "let héllo = 1;");
    let missing = target(&location("/gone.rs", 99..100), &FileText::Missing);
    assert_eq!((missing.line, missing.column), (1, 1));
    let picks = picker_targets("héllo", &[found, missing], Some(Path::new("/p")));
    assert_eq!(picks.len(), 2);
    assert_eq!(
        picks.first().map(|pick| pick.relative_path.as_str()),
        Some("src/a.rs")
    );
    assert_eq!(
        picks.get(1).map(|pick| pick.relative_path.as_str()),
        Some("/gone.rs")
    );
    assert!(picks.iter().all(|pick| pick.name == "héllo"));
}

// Text helpers.

#[test]
fn places_count_characters_and_skip_carriage_returns() {
    let content = "ab\r\nçd\nlast";
    let index = LineIndex::new(content);
    let at = place(content, &index, 6); // after `ç`
    assert_eq!((at.line, at.column), (1, 1));
    assert_eq!(content.get(at.line_range), Some("çd"));
    let first = place(content, &index, 1);
    assert_eq!(content.get(first.line_range), Some("ab"));
    // Offsets inside a character or past the end are clamped.
    assert_eq!(floor_boundary(content, 5 - 1), 4);
    let end = place(content, &index, 999);
    assert_eq!((end.line, end.column), (2, 4));
}

#[test]
fn long_preview_lines_are_cut_around_the_match() {
    let short = preview_of("    let x = y;", 8..9);
    assert_eq!(short.text, "let x = y;");
    assert_eq!(short.text.get(short.highlight.clone()), Some("x"));
    let line = format!("{}needle{}", "a".repeat(500), "b".repeat(500));
    let long = preview_of(&line, 500..506);
    assert!(long.text.starts_with('…'));
    assert!(long.text.len() <= 210);
    assert_eq!(long.text.get(long.highlight.clone()), Some("needle"));
}

#[test]
fn paths_inside_the_project_are_relative() {
    let root = Path::new("/p");
    assert_eq!(
        path_label(Path::new("/p/src/a.rs"), Some(root)),
        ("src/a.rs".to_owned(), false)
    );
    assert_eq!(
        path_label(Path::new("/usr/lib/x.rs"), Some(root)),
        ("/usr/lib/x.rs".to_owned(), true)
    );
    assert_eq!(
        path_label(Path::new("/x.rs"), None),
        ("/x.rs".to_owned(), true)
    );
}

#[test]
fn file_reads_are_bounded_and_utf8() {
    assert_eq!(FileText::from_bytes(b"ok".to_vec(), 4), text("ok"));
    assert_eq!(FileText::from_bytes(vec![b'a'; 5], 4), FileText::TooLarge);
    assert_eq!(FileText::from_bytes(vec![0xff, 0xfe], 4), FileText::Binary);
}

// References.

#[test]
fn references_group_by_file_with_line_previews() -> Result<(), Box<dyn Error>> {
    let a = "use foo;\nfn bar() { foo(); foo(); }\n";
    let first = a.find("foo").unwrap_or_default();
    let second = a.find("foo()").unwrap_or_default();
    let third = a.rfind("foo").unwrap_or_default();
    let grouped = group_by_file(vec![
        location("/p/b.rs", 0..3),
        location("/p/a.rs", third..third + 3),
        location("/p/a.rs", first..first + 3),
        location("/p/a.rs", second..second + 3),
    ]);
    let root = Some(Path::new("/p"));
    let groups: Vec<_> = grouped
        .iter()
        .map(|(path, ranges)| {
            let file = if path == "/p/a.rs" {
                text(a)
            } else {
                FileText::Missing
            };
            build_group(path, ranges, &file, root)
        })
        .collect();
    let [b, a_group] = groups.as_slice() else {
        return Err("two groups expected".into());
    };
    assert_eq!(b.label, "b.rs");
    assert_eq!(b.note, Some("File not found"));
    assert_eq!(
        b.rows.first().map(|row| (row.line, row.offset)),
        Some((1, 0))
    );
    assert!(b.rows.iter().all(|row| row.preview.is_none()));
    let lines: Vec<_> = a_group
        .rows
        .iter()
        .map(|row| (row.line, row.column, row.length))
        .collect();
    assert_eq!(lines, [(1, 5, 3), (2, 12, 3), (2, 19, 3)]);
    let preview = a_group.rows.get(1).and_then(|row| row.preview.clone());
    let preview = preview.ok_or("preview expected")?;
    assert_eq!(preview.text, "fn bar() { foo(); foo(); }");
    assert_eq!(preview.text.get(preview.highlight), Some("foo"));
    assert_eq!(summary(&groups), "4 references in 2 files");
    Ok(())
}

#[test]
fn references_outside_the_project_show_their_full_path() {
    let group = build_group(
        "/usr/include/x.h",
        std::slice::from_ref(&(0..1)),
        &text("x"),
        Some(Path::new("/p")),
    );
    assert!(group.outside);
    assert_eq!(group.label, "/usr/include/x.h");
    assert_eq!(group.path, PathBuf::from("/usr/include/x.h"));
}

#[test]
fn the_list_selection_skips_file_headers() {
    let groups = vec![
        build_group("/a", &[0..1, 2..3], &text("a b"), None),
        build_group("/b", std::slice::from_ref(&(0..1)), &text("c"), None),
    ];
    let list = entries(&groups);
    assert_eq!(
        list,
        [
            Entry::File(0),
            Entry::Reference(0, 0),
            Entry::Reference(0, 1),
            Entry::File(1),
            Entry::Reference(1, 0),
        ]
    );
    assert_eq!(step(&list, 0, 0), Some(1));
    assert_eq!(step(&list, 1, 1), Some(2));
    assert_eq!(step(&list, 2, 1), Some(4), "skips the header");
    assert_eq!(step(&list, 4, 1), Some(4), "stops at the end");
    assert_eq!(step(&list, 4, -2), Some(1));
    assert_eq!(step(&[Entry::File(0)], 0, 1), None);
}

// Rename: the plan and the preview.

#[test]
fn rename_preview_lists_files_counts_and_changed_lines() -> Result<(), Box<dyn Error>> {
    let open = "let count = 1;\nprint(count);\n";
    let closed = "use count;\n";
    let answer = WorkspaceEdit {
        files: vec![
            file_edit("/p/a.rs", Some(4), &[(4..9, "total"), (21..26, "total")]),
            file_edit("/p/b.rs", None, &[(4..9, "total")]),
        ],
    };
    let sources = [
        Source::Followed {
            doc_id: DocumentId::new(1),
            revision: 4,
            text: open.into(),
        },
        Source::Closed {
            disk: text(closed),
            stamp: None,
        },
    ];
    let planned = plan(&answer, &sources, Some(Path::new("/p")))?;
    assert_eq!(planned.edit_count(), 3);
    let [a, b] = planned.files.as_slice() else {
        return Err("two files expected".into());
    };
    assert_eq!((a.label.as_str(), a.edits.len()), ("a.rs", 2));
    let lines: Vec<_> = a
        .lines
        .iter()
        .map(|line| (line.line, line.before.as_str(), line.after.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (1, "let count = 1;", "let total = 1;"),
            (2, "print(count);", "print(total);")
        ]
    );
    assert!(matches!(
        a.target,
        Target::Editor {
            revision: Some(4),
            ..
        }
    ));
    assert_eq!(
        b.target,
        Target::Disk {
            hash: content_hash([closed]),
            stamp: None
        }
    );
    Ok(())
}

#[test]
fn edits_on_one_line_form_one_preview_entry() -> Result<(), Box<dyn Error>> {
    let answer = WorkspaceEdit {
        files: vec![file_edit("/a", None, &[(0..1, "xx"), (4..5, "yy")])],
    };
    let sources = [Source::Closed {
        disk: text("a = a\nb\n"),
        stamp: None,
    }];
    let planned = plan(&answer, &sources, None)?;
    let lines = &planned.files.first().ok_or("one file")?.lines;
    assert_eq!(lines.len(), 1);
    assert_eq!(
        lines.first().map(|line| line.after.as_str()),
        Some("xx = yy")
    );
    Ok(())
}

#[test]
fn stale_revisions_reject_the_whole_rename() {
    let answer = WorkspaceEdit {
        files: vec![
            file_edit("/a", Some(3), &[(0..1, "x")]),
            file_edit("/b", None, &[(0..1, "x")]),
        ],
    };
    let closed = Source::Closed {
        disk: text("b"),
        stamp: None,
    };
    let followed = |revision| Source::Followed {
        doc_id: DocumentId::new(1),
        revision,
        text: "a".into(),
    };
    // Edits not sent yet raise the revision too.
    assert_eq!(
        plan(&answer, &[followed(4), closed.clone()], None),
        Err(PlanError::Stale)
    );
    // The extension expects an open file that is closed now.
    let gone = Source::Closed {
        disk: FileText::Missing,
        stamp: None,
    };
    assert_eq!(
        plan(&answer, &[gone, closed.clone()], None),
        Err(PlanError::Stale)
    );
    assert!(plan(&answer, &[followed(3), closed], None).is_ok());
    assert!(
        PlanError::Stale
            .to_string()
            .contains("changed after the extension computed the rename")
    );
}

#[test]
fn unsaved_open_files_the_tool_does_not_follow_reject_the_rename() {
    let answer = WorkspaceEdit {
        files: vec![file_edit("/p/a.rs", None, &[(0..1, "x")])],
    };
    let dirty = Source::Open {
        doc_id: DocumentId::new(2),
        text: "edited".into(),
        disk: text("on disk"),
    };
    assert_eq!(
        plan(&answer, &[dirty], Some(Path::new("/p"))),
        Err(PlanError::Unsaved("a.rs".into()))
    );
    let clean = Source::Open {
        doc_id: DocumentId::new(2),
        text: "same".into(),
        disk: text("same"),
    };
    let planned = plan(&answer, &[clean], None);
    assert!(matches!(
        planned.map(|planned| planned.files.first().map(|file| file.target.clone())),
        Ok(Some(Target::Editor { revision: None, .. }))
    ));
}

#[test]
fn invalid_ranges_and_unreadable_files_reject_the_rename() {
    let closed = |content: &str| Source::Closed {
        disk: text(content),
        stamp: None,
    };
    let past_end = WorkspaceEdit {
        files: vec![file_edit("/a", None, &[(2..9, "x")])],
    };
    assert_eq!(
        plan(&past_end, &[closed("abc")], None),
        Err(PlanError::InvalidRange("/a".into()))
    );
    let split = WorkspaceEdit {
        files: vec![file_edit("/a", None, &[(1..2, "x")])],
    };
    assert_eq!(
        plan(&split, &[closed("é")], None),
        Err(PlanError::InvalidRange("/a".into()))
    );
    let overlapping = WorkspaceEdit {
        files: vec![file_edit("/a", None, &[(0..2, "x"), (1..3, "y")])],
    };
    assert!(plan(&overlapping, &[closed("abcd")], None).is_err());
    let binary = Source::Closed {
        disk: FileText::Binary,
        stamp: None,
    };
    assert_eq!(
        plan(&past_end, &[binary], None),
        Err(PlanError::Unreadable(
            "/a".into(),
            "the file is not UTF-8 text"
        ))
    );
}

#[test]
fn renames_at_the_host_limits_are_planned() -> Result<(), Box<dyn Error>> {
    // The host rejects larger answers; the largest allowed one is planned and previewed.
    let files: Vec<FileEdit> = (0..MAX_RENAME_FILES)
        .map(|index| file_edit(&format!("/{index}"), None, &[(0..1, "y")]))
        .collect();
    let answer = WorkspaceEdit { files };
    assert_eq!(answer.validate(), Ok(()));
    let sources: Vec<Source> = (0..MAX_RENAME_FILES)
        .map(|_| Source::Closed {
            disk: text("x"),
            stamp: None,
        })
        .collect();
    let planned = plan(&answer, &sources, None)?;
    assert_eq!(planned.files.len(), MAX_RENAME_FILES);
    let many: Vec<(Range<usize>, &str)> = (0..MAX_RENAME_EDITS)
        .map(|index| (index * 2..index * 2 + 1, "y"))
        .collect();
    let content = "x ".repeat(MAX_RENAME_EDITS);
    let answer = WorkspaceEdit {
        files: vec![file_edit("/big", None, &many)],
    };
    let planned = plan(
        &answer,
        &[Source::Closed {
            disk: text(&content),
            stamp: None,
        }],
        None,
    )?;
    let file = planned.files.first().ok_or("one file")?;
    assert_eq!(file.edits.len(), MAX_RENAME_EDITS);
    assert_eq!(file.lines.len(), 1, "one changed line");
    Ok(())
}

// Rename: applying.

#[test]
fn applying_checks_every_open_file_again() -> Result<(), Box<dyn Error>> {
    let answer = WorkspaceEdit {
        files: vec![
            file_edit("/a", Some(2), &[(0..1, "x")]),
            file_edit("/b", None, &[(0..1, "x")]),
        ],
    };
    let sources = [
        Source::Followed {
            doc_id: DocumentId::new(1),
            revision: 2,
            text: "a".into(),
        },
        Source::Closed {
            disk: text("b"),
            stamp: None,
        },
    ];
    let planned = plan(&answer, &sources, None)?;
    let unchanged = |file: &super::rename_plan::PlannedFile| match file.target {
        Target::Editor { .. } => Now::Editor {
            tool: Some(2),
            hash: content_hash(["a"]),
            editable: true,
        },
        Target::Disk { .. } => Now::Closed,
    };
    assert_eq!(apply::check(&planned, unchanged), Ok(()));
    let typed = |file: &super::rename_plan::PlannedFile| match file.target {
        Target::Editor { .. } => Now::Editor {
            tool: Some(3),
            hash: content_hash(["ab"]),
            editable: true,
        },
        Target::Disk { .. } => Now::Closed,
    };
    assert_eq!(apply::check(&planned, typed), Err(PlanError::Stale));
    let closed_since = |_: &super::rename_plan::PlannedFile| Now::Closed;
    assert_eq!(apply::check(&planned, closed_since), Err(PlanError::Stale));
    let opened_since = |file: &super::rename_plan::PlannedFile| match file.target {
        Target::Editor { .. } => unchanged(file),
        Target::Disk { .. } => Now::Editor {
            tool: None,
            hash: 0,
            editable: true,
        },
    };
    assert_eq!(
        apply::check(&planned, opened_since),
        Err(PlanError::OpenedSince("/b".into()))
    );
    let read_only = |file: &super::rename_plan::PlannedFile| match unchanged(file) {
        Now::Editor { tool, hash, .. } => Now::Editor {
            tool,
            hash,
            editable: false,
        },
        Now::Closed => Now::Closed,
    };
    assert_eq!(
        apply::check(&planned, read_only),
        Err(PlanError::ReadOnly("/a".into()))
    );
    let writes = apply::disk_writes(&planned);
    assert_eq!(writes.len(), 1);
    assert_eq!(
        writes.first().map(|write| write.path.clone()),
        Some(PathBuf::from("/b"))
    );
    Ok(())
}

#[test]
fn closed_files_are_rewritten_only_with_the_previewed_content() {
    let edits = vec![(4..9, "total".to_owned())];
    let hash = content_hash(["use count;"]);
    assert_eq!(
        apply::rewritten("use count;", hash, &edits),
        Ok("use total;".to_owned())
    );
    assert!(apply::rewritten("use count; // edited", hash, &edits).is_err());
}

#[test]
fn content_hashes_ignore_how_the_text_is_split() {
    assert_eq!(content_hash(["ab", "c"]), content_hash(["abc"]));
    assert_ne!(content_hash(["abc"]), content_hash(["abd"]));
}

#[test]
fn the_report_names_files_that_could_not_be_written() -> Result<(), Box<dyn Error>> {
    let answer = WorkspaceEdit {
        files: vec![
            file_edit("/a", None, &[(0..1, "x")]),
            file_edit("/b", None, &[(0..1, "x"), (2..3, "y")]),
        ],
    };
    let closed = Source::Closed {
        disk: text("a b"),
        stamp: None,
    };
    let planned = plan(&answer, &[closed.clone(), closed], None)?;
    assert_eq!(
        apply::report(&planned, &[]),
        ("Renamed 3 occurrences in 2 files.".to_owned(), false)
    );
    let (message, failed) = apply::report(
        &planned,
        &[("/b".to_owned(), "the file is read-only".to_owned())],
    );
    assert!(failed);
    assert_eq!(
        message,
        "Renamed 1 occurrence in 1 file; could not write /b (the file is read-only)"
    );
    Ok(())
}
