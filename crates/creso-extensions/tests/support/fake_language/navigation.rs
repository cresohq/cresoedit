//! Word-based navigation of the fake language tool: the definition of a word is its first
//! occurrence, its references are every occurrence plus one in `/other.txt`, and a rename
//! replaces every occurrence in the document and the word at the start of `/closed.txt`. The
//! word `slow` answers after 3 s, `none` has no answer, and renaming to `bad` fails.

use creso_extension_api::editors::Replacement;
use creso_extension_api::language::decorations::{
    DecorationItems, DecorationSet, GutterIcon, GutterMark, Tone,
};
use creso_extension_api::language::{
    FileEdit, Location, Locations, PositionParams, RenameParams, WorkspaceEdit, method,
};
use creso_extension_api::session::{Incoming, Reply};

use super::{params, reply};

/// Answers navigation requests; `None` for other methods.
pub(super) fn answer(request: &Incoming, text: Option<&str>) -> Option<Result<Reply, Reply>> {
    let text = text.unwrap_or_default();
    let answer = match request.method.as_str() {
        method::DEFINITION => params::<PositionParams>(request)
            .map(|position| reply(&locations(text, &position, true))),
        method::REFERENCES => params::<PositionParams>(request)
            .map(|position| reply(&locations(text, &position, false))),
        method::RENAME => params::<RenameParams>(request).and_then(|rename| {
            if rename.new_name == "bad" {
                return Err(Reply::Error("cannot rename here".into()));
            }
            Ok(reply(&workspace_edit(text, &rename, request.revision)))
        }),
        _ => return None,
    };
    Some(answer)
}

fn word_at(text: &str, offset: usize) -> Option<(usize, &str)> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let start = text
        .get(..offset)?
        .rfind(|c: char| !is_word(c))
        .map_or(0, |index| index + 1);
    let end = text
        .get(offset..)?
        .find(|c: char| !is_word(c))
        .map_or(text.len(), |index| offset + index);
    let word = text.get(start..end).filter(|word| !word.is_empty())?;
    Some((start, word))
}

fn occurrences<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(word).map(|(start, _)| start)
}

fn locations(text: &str, position: &PositionParams, definition: bool) -> Option<Locations> {
    let (start, word) = word_at(text, position.offset)?;
    if word == "none" {
        return None;
    }
    if word == "slow" {
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
    let here = |offset: usize| Location {
        path: position.path.clone(),
        range: offset..offset + word.len(),
    };
    let mut items: Vec<Location> = if definition {
        occurrences(text, word).take(1).map(here).collect()
    } else {
        occurrences(text, word).map(here).collect()
    };
    if !definition {
        items.push(Location {
            path: "/other.txt".into(),
            range: 0..word.len(),
        });
    }
    Some(Locations {
        items,
        origin: Some(start..start + word.len()),
    })
}

fn workspace_edit(
    text: &str,
    rename: &RenameParams,
    revision: Option<u64>,
) -> Option<WorkspaceEdit> {
    let (_, word) = word_at(text, rename.offset)?;
    let replace = |offset: usize| Replacement {
        range: offset..offset + word.len(),
        text: rename.new_name.clone(),
    };
    Some(WorkspaceEdit {
        files: vec![
            FileEdit {
                path: rename.path.clone(),
                revision,
                edits: occurrences(text, word).map(replace).collect(),
            },
            FileEdit {
                path: "/closed.txt".into(),
                revision: None,
                edits: vec![replace(0)],
            },
        ],
    })
}

/// A gutter flag on every line with a `TODO`.
pub(super) fn todo_marks(text: &str) -> DecorationSet {
    let marks = text
        .split('\n')
        .enumerate()
        .filter(|(_, line)| line.contains("TODO"))
        .map(|(line, _)| GutterMark {
            line,
            icon: GutterIcon::Flag,
            tone: Tone::Warning,
            tooltip: Some("Unfinished work".into()),
            id: Some(format!("todo-{line}")),
        })
        .collect();
    DecorationSet {
        id: "todo".into(),
        title: Some("TODO notes".into()),
        command: None,
        items: DecorationItems::Gutter(marks),
    }
}
