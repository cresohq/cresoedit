//! Fold command targets, and the fold ranges the JSON grammar reports.

use creso_kit::base::input::FoldRange;
use creso_kit::component::input::{Editor, EditorState};
use creso_kit::{AppContext as _, Context, Entity, IntoElement, Render, TestAppContext, Window};

use super::{fold_target, folds_hiding, unfold_target, visible_line};

/// `{` on 0 … `}` on 10, with `[` on 2 … `]` on 6 and `{` on 3 … `}` on 5 inside.
fn nested() -> Vec<FoldRange> {
    vec![
        FoldRange::new(0, 10),
        FoldRange::new(2, 6),
        FoldRange::new(3, 5),
    ]
}

#[test]
fn fold_picks_the_innermost_open_range_and_climbs_when_folded() {
    let candidates = nested();
    assert_eq!(fold_target(&candidates, &[], 4), Some(3));
    assert_eq!(
        fold_target(&candidates, &[FoldRange::new(3, 5)], 3),
        Some(2)
    );
    let both = [FoldRange::new(2, 6), FoldRange::new(3, 5)];
    assert_eq!(fold_target(&candidates, &both, 2), Some(0));
    assert_eq!(fold_target(&candidates, &candidates, 0), None);
}

#[test]
fn a_closing_line_belongs_to_the_range_around_it() {
    let candidates = nested();
    assert_eq!(fold_target(&candidates, &[], 5), Some(2));
    assert_eq!(fold_target(&candidates, &[], 10), None);
    assert_eq!(fold_target(&[], &[], 0), None);
}

#[test]
fn unfold_opens_the_innermost_fold_at_the_cursor() {
    let folded = [FoldRange::new(0, 10), FoldRange::new(3, 5)];
    assert_eq!(unfold_target(&folded, 3), Some(3));
    assert_eq!(unfold_target(&folded, 0), Some(0));
    assert_eq!(unfold_target(&folded, 10), None);
    assert_eq!(unfold_target(&[], 3), None);
}

#[test]
fn a_hidden_cursor_moves_to_the_first_line_of_the_outermost_fold() {
    let folded = nested();
    assert_eq!(visible_line(&folded, 4), Some(0));
    assert_eq!(visible_line(&[FoldRange::new(3, 5)], 4), Some(3));
    assert_eq!(visible_line(&folded, 0), None);
    assert_eq!(visible_line(&folded, 10), None);
}

#[test]
fn only_folds_that_hide_a_line_of_the_hit_are_named() {
    let folded = nested();
    let none: [usize; 0] = [];
    for (first, last, expected, case) in [
        (4, 4, &[0, 2, 3][..], "inside all three"),
        (3, 3, &[0, 2], "the first line of the innermost fold"),
        (5, 5, &[0, 2], "the last line of the innermost fold"),
        (0, 0, &none, "the first line of the outermost fold"),
        (10, 10, &none, "the last line of the outermost fold"),
        (12, 12, &none, "below"),
        (0, 1, &[0], "from a visible line into the fold"),
        (0, 10, &[0, 2, 3], "around all of them"),
    ] {
        assert_eq!(folds_hiding(&folded, first, last), expected, "{case}");
    }
}

/// Draws an editor the way a tab does, so the highlighter and its fold ranges are set up.
struct EditorHost(Entity<EditorState>);

impl Render for EditorHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        Editor::new(&self.0)
    }
}

/// The fold candidates of `source` in a JSON editor, as `(start_line, end_line)`.
fn json_folds(source: &'static str, cx: &mut TestAppContext) -> Vec<(usize, usize)> {
    cx.update(creso_kit::init);
    let (host, cx) = cx.add_window_view(|window, cx| {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("json")
                .default_value(source)
        });
        EditorHost(editor)
    });
    cx.run_until_parked();
    let editor = host.read_with(cx, |host, _| host.0.clone());
    editor.read_with(cx, |editor, _| {
        editor
            .fold_candidates()
            .iter()
            .map(|range| (range.start_line, range.end_line))
            .collect()
    })
}

#[creso_kit::test]
fn json_objects_and_arrays_fold_at_every_level(cx: &mut TestAppContext) {
    let source = "{\n  \"list\": [\n    1,\n    2\n  ],\n  \"nested\": {\n    \"deep\": {\n      \"a\": true\n    }\n  },\n  \"rows\": [\n    {\n      \"id\": 1\n    }\n  ]\n}\n";
    assert_eq!(
        json_folds(source, cx),
        vec![(0, 15), (1, 4), (5, 9), (6, 8), (10, 14), (11, 13)]
    );
}

#[creso_kit::test]
fn single_line_json_values_and_brackets_in_strings_do_not_fold(cx: &mut TestAppContext) {
    let source = "{\n  \"inline\": {\"a\": [1, 2]},\n  \"text\": \"{ [ not a block\",\n  \"more\": \"] }\",\n  \"two\": [\n  ]\n}\n";
    // Only the outer object spans more than one line with content between its brackets.
    assert_eq!(json_folds(source, cx), vec![(0, 6)]);
}
