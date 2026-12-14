//! Word-based navigation and decorations for TODO Lint.
//!
//! - Go to Definition jumps to the first occurrence of the word under the cursor in the file.
//! - Find References lists every occurrence of the word in the file.
//! - Rename Symbol replaces every whole-word occurrence in the file.
//! - The `notes` decoration set flags every line with a note in the gutter and shows the note's
//!   number after it as an inline hint.

use creso_extension_api::editors::Replacement;
use creso_extension_api::language::decorations::{
    DecorationItems, DecorationSet, GutterIcon, GutterMark, HintSide, InlineHint, Tone,
};
use creso_extension_api::language::{
    FileEdit, Location, Locations, PositionParams, RenameParams, WorkspaceEdit,
};

use super::NOTES;

/// Id of the decoration set.
pub(super) const NOTES_SET: &str = "notes";

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The word around `offset`: its start and text.
fn word_at(text: &str, offset: usize) -> Option<(usize, &str)> {
    let start = text
        .get(..offset)?
        .rfind(|c: char| !is_word(c))
        .map_or(0, |at| at + 1);
    let end = text
        .get(offset..)?
        .find(|c: char| !is_word(c))
        .map_or(text.len(), |at| offset + at);
    text.get(start..end)
        .filter(|word| !word.is_empty())
        .map(|word| (start, word))
}

/// Starts of the whole-word occurrences of `word`.
fn occurrences(text: &str, word: &str) -> Vec<usize> {
    text.match_indices(word)
        .map(|(start, _)| start)
        .filter(|start| {
            let before = text.get(..*start).and_then(|head| head.chars().next_back());
            let after = text
                .get(start + word.len()..)
                .and_then(|tail| tail.chars().next());
            !before.is_some_and(is_word) && !after.is_some_and(is_word)
        })
        .collect()
}

/// Definitions (`first`) or references of the word at the position.
pub(super) fn locate(text: &str, position: &PositionParams, first: bool) -> Option<Locations> {
    let (start, word) = word_at(text, position.offset)?;
    let mut starts = occurrences(text, word);
    if first {
        starts.truncate(1);
    }
    let items = starts
        .into_iter()
        .map(|at| Location {
            path: position.path.clone(),
            range: at..at + word.len(),
        })
        .collect();
    Some(Locations {
        items,
        origin: Some(start..start + word.len()),
    })
}

/// Edits that rename the word at the position in this file, for the text at `revision`.
pub(super) fn rename(
    text: &str,
    params: &RenameParams,
    revision: Option<u64>,
) -> Option<WorkspaceEdit> {
    let (_, word) = word_at(text, params.offset)?;
    let edits = occurrences(text, word)
        .into_iter()
        .map(|at| Replacement {
            range: at..at + word.len(),
            text: params.new_name.clone(),
        })
        .collect();
    Some(WorkspaceEdit {
        files: vec![FileEdit {
            path: params.path.clone(),
            revision,
            edits,
        }],
    })
}

/// A gutter flag on every line with a note, and the note's number after it.
pub(super) fn notes(text: &str) -> Vec<DecorationSet> {
    let mut marks = Vec::new();
    let mut hints = Vec::new();
    let mut start = 0;
    for (line, content) in text.split_inclusive('\n').enumerate() {
        for note in NOTES {
            for (at, _) in content.match_indices(note) {
                hints.push(InlineHint {
                    offset: start + at + note.len(),
                    text: format!("#{}", hints.len() + 1),
                    side: HintSide::After,
                    tone: Tone::Muted,
                    tooltip: Some(format!("Note {} of this file", hints.len() + 1)),
                    id: None,
                });
                if marks
                    .last()
                    .is_none_or(|mark: &GutterMark| mark.line != line)
                {
                    marks.push(GutterMark {
                        line,
                        icon: GutterIcon::Flag,
                        tone: Tone::Warning,
                        tooltip: Some(format!("{note} note")),
                        id: None,
                    });
                }
            }
        }
        start += content.len();
    }
    vec![
        DecorationSet {
            id: NOTES_SET.into(),
            title: Some("Note flags".into()),
            command: None,
            items: DecorationItems::Gutter(marks),
        },
        DecorationSet {
            id: "note-numbers".into(),
            title: Some("Note numbers".into()),
            command: None,
            items: DecorationItems::InlineHint(hints),
        },
    ]
}

#[cfg(test)]
mod tests {
    use creso_extension_api::language::decorations::validate_sets;

    use super::*;

    fn position(offset: usize) -> PositionParams {
        PositionParams {
            tool: "todo-lint".into(),
            path: "/notes.md".into(),
            offset,
        }
    }

    #[test]
    fn finds_whole_words_only() -> Result<(), &'static str> {
        let text = "plan planner plan";
        let references = locate(text, &position(2), false).ok_or("references")?;
        let ranges: Vec<_> = references
            .items
            .iter()
            .map(|item| item.range.clone())
            .collect();
        assert_eq!(ranges, [0..4, 13..17]);
        assert_eq!(references.origin, Some(0..4));
        let definition = locate(text, &position(15), true).ok_or("definition")?;
        assert_eq!(definition.items.len(), 1);
        assert!(locate(text, &position(4), true).is_some_and(|found| !found.items.is_empty()));
        assert!(locate(" ", &position(0), true).is_none());
        Ok(())
    }

    #[test]
    fn renames_every_occurrence_for_the_request_revision() -> Result<(), &'static str> {
        let params = RenameParams {
            tool: "todo-lint".into(),
            path: "/notes.md".into(),
            offset: 0,
            new_name: "goal".into(),
        };
        let edit = rename("plan, plan", &params, Some(4)).ok_or("an edit")?;
        assert_eq!(edit.validate(), Ok(()));
        let file = edit.files.first().ok_or("one file")?;
        assert_eq!(file.revision, Some(4));
        assert_eq!(file.edits.len(), 2);
        Ok(())
    }

    #[test]
    fn flags_note_lines_and_numbers_the_notes() -> Result<(), &'static str> {
        let text = "a\nTODO x FIXME\nb TODO\n";
        let sets = notes(text);
        validate_sets(&sets, text.len())?;
        let flags = sets.first().ok_or("flags")?;
        assert!(matches!(&flags.items, DecorationItems::Gutter(marks)
            if marks.iter().map(|mark| mark.line).collect::<Vec<_>>() == [1, 2]));
        let numbers = sets.get(1).ok_or("numbers")?;
        assert!(matches!(&numbers.items, DecorationItems::InlineHint(hints) if hints.len() == 3));
        Ok(())
    }
}
