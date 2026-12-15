use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, div, hsla, px, size,
};

use super::*;
use crate::input::{Copy, Editor, EditorState};

struct Harness(Entity<EditorState>);

impl Render for Harness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(Editor::new(&self.0))
    }
}

fn editor(
    cx: &mut TestAppContext,
    text: &str,
    configure: impl FnOnce(EditorState) -> EditorState + 'static,
) -> (Entity<EditorState>, VisualTestContext) {
    cx.update(crate::init);
    let mut editor = None;
    let text = text.to_string();
    let window = cx.open_window(size(px(240.), px(140.)), |window, cx| {
        let state = cx.new(|cx| configure(EditorState::new(window, cx).default_value(text)));
        editor = Some(state.clone());
        Harness(state)
    });
    let cx = VisualTestContext::from_window(window.into(), cx);
    (editor.expect("the window built the editor"), cx)
}

/// Returns fixed hints and records every range it is asked for.
#[derive(Clone, Default)]
struct Hints {
    hints: Rc<RefCell<Vec<InlineHint>>>,
    asked: Rc<RefCell<Vec<Range<usize>>>>,
}

impl Hints {
    fn new(hints: Vec<InlineHint>) -> Self {
        Self {
            hints: Rc::new(RefCell::new(hints)),
            asked: Rc::default(),
        }
    }
}

impl InlineHintProvider for Hints {
    fn inline_hints(&self, range: Range<usize>, _: &App) -> Vec<InlineHint> {
        self.asked.borrow_mut().push(range.clone());
        self.hints
            .borrow()
            .iter()
            .filter(|hint| hint.offset() >= range.start && hint.offset() <= range.end)
            .cloned()
            .collect()
    }
}

fn hint(offset: usize, side: InlineHintSide) -> InlineHint {
    InlineHint::new(offset, ": i32", side, hsla(0., 0., 0.5, 1.))
}

fn set_hints(editor: &Entity<EditorState>, cx: &mut VisualTestContext, hints: Option<Hints>) {
    cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.set_inline_hint_provider(
                hints.map(|hints| Rc::new(hints) as Rc<dyn InlineHintProvider>),
                cx,
            );
        });
        window.draw(cx).clear(cx);
    });
}

/// The x of every byte offset of the first row of buffer `line`, as laid out.
fn xs(editor: &Entity<EditorState>, cx: &mut VisualTestContext, line: usize) -> Vec<Pixels> {
    editor.read_with(cx, |state, _| {
        let layout = state.last_layout.as_ref().expect("laid out");
        let row = &layout.line(line).expect("visible line").wrapped_lines[0];
        (0..=row.len).map(|ix| row.x_for_index(ix)).collect()
    })
}

/// The x, width and id of the hints on each row of buffer `line`.
fn boxes(
    editor: &Entity<EditorState>,
    cx: &mut VisualTestContext,
    line: usize,
) -> Vec<Vec<(Pixels, Pixels, u64)>> {
    editor.read_with(cx, |state, _| {
        let layout = state.last_layout.as_ref().expect("laid out");
        let line = layout.line(line).expect("visible line");
        line.wrapped_lines
            .iter()
            .map(|row| row.hint_boxes())
            .collect()
    })
}

const TEXT: &str = "let x = 1;\nfoo(a, b)\nend";

#[gpui::test]
fn without_hints_positions_are_unchanged(cx: &mut TestAppContext) {
    let (editor, mut cx) = editor(cx, TEXT, |state| state);
    set_hints(&editor, &mut cx, None);
    let plain = xs(&editor, &mut cx, 0);

    set_hints(&editor, &mut cx, Some(Hints::default()));
    assert_eq!(xs(&editor, &mut cx, 0), plain, "a provider without hints");
    assert!(boxes(&editor, &mut cx, 0)[0].is_empty());

    // A hint on another line leaves this one as it was.
    set_hints(
        &editor,
        &mut cx,
        Some(Hints::new(vec![hint(14, InlineHintSide::Before)])),
    );
    assert_eq!(xs(&editor, &mut cx, 0), plain, "a hint on another line");

    set_hints(&editor, &mut cx, None);
    assert_eq!(xs(&editor, &mut cx, 0), plain, "the provider removed");
}

#[gpui::test]
fn a_hint_shifts_only_the_bytes_after_it(cx: &mut TestAppContext) {
    let (editor, mut cx) = editor(cx, TEXT, |state| state);
    set_hints(&editor, &mut cx, None);
    let plain = xs(&editor, &mut cx, 0);

    // `: i32` after `x`.
    set_hints(
        &editor,
        &mut cx,
        Some(Hints::new(vec![hint(5, InlineHintSide::After)])),
    );
    let row_boxes = boxes(&editor, &mut cx, 0);
    let [(hint_x, width, _)] = row_boxes[0][..] else {
        panic!("one hint on the row: {row_boxes:?}");
    };
    assert!(width > px(0.));
    assert_eq!(
        hint_x, plain[5],
        "the hint starts where the text before it ends"
    );
    let hinted = xs(&editor, &mut cx, 0);
    assert_eq!(
        hinted[..=5],
        plain[..=5],
        "a caret at an After hint stands left of it"
    );
    for ix in 6..plain.len() {
        assert_eq!(hinted[ix], plain[ix] + width, "byte {ix}");
    }
    editor.read_with(&cx, |state, _| {
        let layout = state.last_layout.as_ref().unwrap();
        let line = layout.line(0).unwrap();
        assert_eq!(line.wrapped_lines[0].width, plain[plain.len() - 1] + width);
    });

    // `name:` before `a` (offset 15, line 1 starts at 11).
    set_hints(&editor, &mut cx, None);
    let plain = xs(&editor, &mut cx, 1);
    set_hints(
        &editor,
        &mut cx,
        Some(Hints::new(vec![hint(15, InlineHintSide::Before)])),
    );
    let width = boxes(&editor, &mut cx, 1)[0][0].1;
    let hinted = xs(&editor, &mut cx, 1);
    assert_eq!(hinted[..4], plain[..4]);
    assert_eq!(
        hinted[4],
        plain[4] + width,
        "a caret at a Before hint stands right of it"
    );
    assert_eq!(hinted[5], plain[5] + width);
}

#[gpui::test]
fn a_position_inside_a_hint_resolves_to_its_offset(cx: &mut TestAppContext) {
    let (editor, mut cx) = editor(cx, TEXT, |state| state);
    let hints = vec![
        hint(5, InlineHintSide::After).with_id(7),
        hint(15, InlineHintSide::Before)
            .with_id(8)
            .with_background(hsla(0., 0., 0.9, 1.)),
    ];
    set_hints(&editor, &mut cx, Some(Hints::new(hints)));
    editor.read_with(&cx, |state, _| {
        let layout = state.last_layout.as_ref().unwrap();
        let row = &layout.line(0).unwrap().wrapped_lines[0];
        let (x, width, id) = row.hint_boxes()[0];
        assert_eq!(id, 7);
        for x in [x + px(0.5), x + width / 2., x + width - px(0.5)] {
            assert_eq!(row.closest_index_for_x(x), 5);
            assert_eq!(row.index_for_x(x), Some(5));
        }
        assert_eq!(row.closest_index_for_x(px(-5.)), 0);
        assert_eq!(row.closest_index_for_x(row.width + px(50.)), row.len);

        // A click on a hint places the caret at its offset.
        let bounds = state.range_to_bounds(&(5..5)).expect("visible");
        let center = point(bounds.origin.x + width / 2., bounds.center().y);
        assert_eq!(state.index_for_mouse_position(center).0, 5);

        // The host finds the hint under the pointer.
        let hit = state
            .inline_hint_at(center)
            .expect("a hint under the pointer");
        assert_eq!(hit.id, 7);
        assert_eq!(hit.bounds.origin.x, bounds.origin.x);
        assert_eq!(hit.bounds.size.width, width);
        let before = point(bounds.origin.x - px(2.), center.y);
        assert_eq!(state.inline_hint_at(before), None);

        let bounds = state.range_to_bounds(&(15..15)).expect("visible");
        let left_of_caret = point(bounds.origin.x - px(1.), bounds.center().y);
        assert_eq!(
            state.inline_hint_at(left_of_caret).map(|hit| hit.id),
            Some(8)
        );
    });
}

#[gpui::test]
fn the_provider_is_asked_for_the_visible_lines_only(cx: &mut TestAppContext) {
    let (editor, mut cx) = editor(cx, &"a(b)\n".repeat(100), |state| state);
    let hints = Hints::new(vec![hint(1, InlineHintSide::After)]);
    set_hints(&editor, &mut cx, Some(hints.clone()));
    let (visible_end, line_one) = editor.read_with(&cx, |state, _| {
        let visible = state.visible_row_range().unwrap();
        assert!(visible.end < 100, "{visible:?}");
        (
            state.text().line_start_offset(visible.end),
            state.text().line_end_offset(0),
        )
    });
    let asked = hints.asked.borrow().clone();
    assert!(!asked.is_empty(), "the provider was not asked");
    assert!(
        asked.iter().all(|range| range.end < visible_end),
        "{asked:?}"
    );
    assert_eq!(asked[0].start, 0);
    assert!(asked[0].end > line_one);
    assert_eq!(boxes(&editor, &mut cx, 0)[0].len(), 1);

    set_hints(&editor, &mut cx, None);
    assert_eq!(hints.asked.borrow().len(), asked.len());
}

#[gpui::test]
fn copying_across_a_hint_copies_the_buffer_text(cx: &mut TestAppContext) {
    let (editor, mut cx) = editor(cx, TEXT, |state| state);
    set_hints(
        &editor,
        &mut cx,
        Some(Hints::new(vec![hint(5, InlineHintSide::After)])),
    );
    cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.set_selected_range(2..8, cx);
            state.copy(&Copy, window, cx);
        });
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("t x = "));
    });
}

#[gpui::test]
fn on_a_wrapped_line_a_hint_goes_on_the_row_of_its_offset(cx: &mut TestAppContext) {
    let text = "word ".repeat(20);
    let (editor, mut cx) = editor(cx, &text, |state| state.soft_wrap(true));
    set_hints(&editor, &mut cx, None);
    let boundary = editor.read_with(&cx, |state, _| {
        let line = state.last_layout.as_ref().unwrap().line(0).unwrap();
        assert!(line.wrapped_lines.len() > 2);
        line.wrapped_lines[0].len
    });
    let hints = vec![
        hint(boundary, InlineHintSide::After).with_id(1),
        hint(text.len(), InlineHintSide::After).with_id(2),
    ];
    set_hints(&editor, &mut cx, Some(Hints::new(hints)));
    let rows = boxes(&editor, &mut cx, 0);
    let ids = |row: &Vec<(Pixels, Pixels, u64)>| row.iter().map(|b| b.2).collect::<Vec<_>>();
    assert!(rows[0].is_empty(), "{rows:?}");
    assert_eq!(
        ids(&rows[1]),
        vec![1],
        "a wrap boundary is on the row starting there"
    );
    assert_eq!(rows[1][0].0, px(0.));
    assert_eq!(
        ids(rows.last().unwrap()),
        vec![2],
        "the end of the line is on its last row"
    );
}

#[gpui::test]
fn windowed_long_lines_skip_their_hints(cx: &mut TestAppContext) {
    let (editor, mut cx) = editor(
        cx,
        &format!("short\n{}\n", "abcdefghij".repeat(1000)),
        |state| {
            let mut long_lines = state.long_lines.borrow_mut();
            long_lines.forced_advance = Some(px(8.));
            long_lines.trust_shaped_windows = true;
            drop(long_lines);
            state.soft_wrap(false)
        },
    );
    let hints = Hints::new(vec![
        hint(2, InlineHintSide::After),
        hint(10, InlineHintSide::After),
    ]);
    set_hints(&editor, &mut cx, Some(hints));
    editor.read_with(&cx, |state, _| {
        let layout = state.last_layout.as_ref().unwrap();
        let long = &layout.line(1).unwrap().wrapped_lines[0];
        assert!(long.is_windowed());
        assert!(long.hint_boxes().is_empty());
        assert_eq!(
            layout.line(0).unwrap().wrapped_lines[0].hint_boxes().len(),
            1
        );
    });
}

#[test]
fn contiguous_runs_split_at_folds() {
    let runs: Vec<_> = contiguous_runs(&[0, 1, 2, 5, 6, 9]).collect();
    assert_eq!(runs, vec![0..3, 5..7, 9..10]);
    assert_eq!(contiguous_runs(&[]).count(), 0);
}

#[gpui::test]
fn a_hint_background_is_painted_behind_its_box(cx: &mut TestAppContext) {
    let background = hsla(0.3, 1., 0.5, 1.);
    let (editor, mut cx) = editor(cx, TEXT, |state| state);
    // A rounded quad is split into pieces that share its bounds.
    let painted = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let mut bounds: Vec<_> = (window.rendered_scene().quads.iter())
                .filter(|quad| quad.background == background.into())
                .map(|quad| {
                    (
                        quad.bounds.origin.x.0 / scale,
                        quad.bounds.size.width.0 / scale,
                    )
                })
                .collect();
            bounds.dedup();
            bounds
        })
    };
    let hints = vec![hint(5, InlineHintSide::After).with_background(background)];
    set_hints(&editor, &mut cx, Some(Hints::new(hints)));
    let hit = editor.read_with(&cx, |state, _| {
        let caret = state.range_to_bounds(&(5..5)).unwrap();
        state.inline_hint_at(point(caret.left() + px(1.), caret.center().y))
    });
    let hit = hit.expect("the hint is under the pointer");
    let painted = painted(&mut cx);
    let [(x, width)] = painted[..] else {
        panic!("one background: {painted:?}");
    };
    assert!((x - f32::from(hit.bounds.left())).abs() < 1., "{x} {hit:?}");
    assert!(
        (width - f32::from(hit.bounds.size.width)).abs() < 1.,
        "{width} {hit:?}"
    );

    set_hints(&editor, &mut cx, None);
    assert!(painted_quads_are_gone(&mut cx, background));
}

fn painted_quads_are_gone(cx: &mut VisualTestContext, background: Hsla) -> bool {
    cx.update(|window, _| {
        !(window.rendered_scene().quads.iter()).any(|quad| quad.background == background.into())
    })
}

#[gpui::test]
fn hints_of_both_sides_at_one_offset_keep_the_caret_after_the_text(cx: &mut TestAppContext) {
    let (editor, mut cx) = editor(cx, TEXT, |state| state);
    set_hints(&editor, &mut cx, None);
    let plain = xs(&editor, &mut cx, 0);
    let hints = vec![
        hint(5, InlineHintSide::Before).with_id(1),
        hint(5, InlineHintSide::After).with_id(2),
        hint(5, InlineHintSide::After).with_id(3),
    ];
    set_hints(&editor, &mut cx, Some(Hints::new(hints)));
    let row = boxes(&editor, &mut cx, 0).remove(0);
    let ids: Vec<_> = row.iter().map(|b| b.2).collect();
    assert_eq!(
        ids,
        vec![2, 3, 1],
        "After hints first, each side in the provider's order"
    );
    assert_eq!(row[0].0, plain[5]);
    assert_eq!(row[1].0, row[0].0 + row[0].1);
    assert_eq!(row[2].0, row[1].0 + row[1].1);
    let hinted = xs(&editor, &mut cx, 0);
    assert_eq!(hinted[5], plain[5]);
    let total: Pixels = row.iter().map(|b| b.1).sum();
    assert_eq!(hinted[6], plain[6] + total);
}

#[gpui::test]
fn a_hint_preserves_tab_stops_on_the_same_row(cx: &mut TestAppContext) {
    let tabbed = "a\tbc\tdef";
    let (editor, mut cx) = editor(cx, tabbed, |state| state);
    set_hints(&editor, &mut cx, None);
    let plain = xs(&editor, &mut cx, 0);

    // Place a hint right after `a` (before the first tab): splitting the row into
    // separate shaped fragments would restart tab stops at column 0 and shift `\t`
    // differently than `plain[ix] + width`.
    set_hints(
        &editor,
        &mut cx,
        Some(Hints::new(vec![hint(1, InlineHintSide::After)])),
    );
    let width = boxes(&editor, &mut cx, 0)[0][0].1;
    assert!(width > px(0.));
    let hinted = xs(&editor, &mut cx, 0);
    assert_eq!(hinted[..=1], plain[..=1]);
    for ix in 2..plain.len() {
        assert_eq!(
            hinted[ix],
            plain[ix] + width,
            "tab stops must stay intact at byte {ix}"
        );
    }
}
