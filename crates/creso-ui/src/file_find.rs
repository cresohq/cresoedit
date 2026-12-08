//! In-file search controls backed by the editor's native search session.
use crate::workspace::render_cx::RenderCx;
use creso_core::DocumentId;
use gpui_kit::component::{
    ActiveTheme, Disableable, IconName, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::{BufferPoint, EditorState, Input, InputEvent, InputState, Position, RopeExt as _},
};
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, Entity, Focusable, InteractiveElement,
    IntoElement as _, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, div, px,
};
use num_traits::ToPrimitive as _;

use crate::actions::{CloseFileFind, CycleFindField};
use crate::workspace::CresoWorkspace;

/// Large enough that gpui-base clamps surrounding padding to half the viewport,
/// so search jumps land near the vertical center instead of the bottom edge.
const SEARCH_REVEAL_SURROUNDING_LINES: usize = 10_000;

pub(crate) struct FileFind {
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

impl FileFind {
    fn new(
        doc_id: DocumentId,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
        let replacement = cx.new(|cx| InputState::new(window, cx).placeholder("Replace"));
        let target = editor.clone();
        let query_events = cx.subscribe_in(
            &query,
            window,
            move |ws, input, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => {
                        let query = input.read(cx).value();
                        target.update(cx, |ed, cx| {
                            ed.set_search_query(query, ed.search_session().case_insensitive, cx);
                        });
                    }
                    InputEvent::PressEnter { shift, .. } => {
                        ws.step_find_match(doc_id, !*shift, window, cx);
                    }
                    _ => return,
                }
                cx.notify();
            },
        );
        let target = editor.clone();
        let replace_events = cx.subscribe_in(
            &replacement,
            window,
            move |_, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let replacement = input.read(cx).value();
                    target.update(cx, |ed, cx| {
                        replace_and_advance(ed, &replacement, window, cx);
                    });
                    cx.notify();
                }
            },
        );
        Self {
            query,
            replacement,
            _subscriptions: [query_events, replace_events],
        }
    }
}

/// Computes the next match index after replacing at `after_offset`, wrapping to `0` at the end.
fn next_match_target(ranges: &[std::ops::Range<usize>], after_offset: usize) -> usize {
    if ranges.is_empty() {
        return 0;
    }
    let next = ranges.partition_point(|r| r.start < after_offset);
    if next == ranges.len() { 0 } else { next }
}

/// Centers the caret or match selection starting at `start` in the editor.
///
/// Returns `true` when the caller must clear the surrounding-lines override
/// after layout has painted (fresh editors). Returns `false` when the scroll
/// was queued using the existing layout.
pub(crate) fn select_chars_centered(
    ed: &mut EditorState,
    start: Position,
    select_chars: u32,
    window: &mut Window,
    cx: &mut Context<'_, EditorState>,
) -> bool {
    ed.set_cursor_position(start, window, cx);
    let start_offset = ed.text().position_to_offset(&start);
    if select_chars != 0 {
        let end = selection_end_position(start, select_chars);
        let end_offset = ed.text().position_to_offset(&end);
        if end_offset > start_offset {
            ed.set_selected_range(start_offset..end_offset, cx);
        }
    }

    // Both cursor and selection updates queue a minimal scroll on an existing
    // layout. Set the centered target last so it supersedes those requests.
    if let Some(line_height) = ed.line_height() {
        let viewport_h = f64::from(f32::from(ed.input_bounds().size.height));
        let line_h = f64::from(f32::from(line_height));
        if line_h > 0.0 && viewport_h > 0.0 {
            let start_point = ed.text().offset_to_point(start_offset);
            let display_row = ed
                .display_map()
                .buffer_pos_to_display_pos(BufferPoint::new(start_point.row, start_point.column))
                .row;
            let row_top = display_row.to_f64().unwrap_or_default() * line_h;
            ed.set_scroll_y_f64(((viewport_h - line_h) / 2.0 - row_top).min(0.0), cx);
            ed.set_cursor_surrounding_lines(None, window, cx);
            return false;
        }
    }

    // No layout yet — leave the surround override for the first paint reveal.
    ed.set_cursor_surrounding_lines(Some(SEARCH_REVEAL_SURROUNDING_LINES), window, cx);
    true
}

fn next_search_match_centered(
    ed: &mut EditorState,
    window: &mut Window,
    cx: &mut Context<'_, EditorState>,
) {
    ed.set_cursor_surrounding_lines(Some(SEARCH_REVEAL_SURROUNDING_LINES), window, cx);
    ed.next_search_match(cx);
    ed.set_cursor_surrounding_lines(None, window, cx);
}

fn previous_search_match_centered(
    ed: &mut EditorState,
    window: &mut Window,
    cx: &mut Context<'_, EditorState>,
) {
    ed.set_cursor_surrounding_lines(Some(SEARCH_REVEAL_SURROUNDING_LINES), window, cx);
    ed.previous_search_match(cx);
    ed.set_cursor_surrounding_lines(None, window, cx);
}

/// Skip any new matches inside the inserted text, including identical replacements.
fn replace_and_advance(
    ed: &mut EditorState,
    replacement: &str,
    window: &mut Window,
    cx: &mut Context<'_, EditorState>,
) {
    let session = ed.search_session();
    let query = session.query.clone();
    let insensitive = session.case_insensitive;
    ed.set_search_query(&query, insensitive, cx);
    let matcher = &ed.search_session().matcher;
    let Some(range) = matcher
        .matched_ranges()
        .get(matcher.current_match_index())
        .cloned()
    else {
        return;
    };
    if ed.replace_current_search_match(replacement, window, cx) {
        ed.set_search_query(query, insensitive, cx);
        let matcher = &ed.search_session().matcher;
        let ranges = matcher.matched_ranges();
        let target = next_match_target(&ranges, range.start + replacement.len());
        // The native replacement already advances for ordinary replacements.
        ed.set_cursor_surrounding_lines(Some(SEARCH_REVEAL_SURROUNDING_LINES), window, cx);
        for _ in 0..ranges.len() {
            if ed.search_session().matcher.current_match_index() == target {
                break;
            }
            ed.next_search_match(cx);
        }
        ed.set_cursor_surrounding_lines(None, window, cx);
    }
}

impl CresoWorkspace {
    /// Selects the next (or previous) match. A step far away is a jump that Go Back returns from.
    fn step_find_match(
        &mut self,
        id: DocumentId,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        crate::workspace::navigation::step_recording_far_jump(
            self,
            id,
            window,
            cx,
            |ed, window, cx| {
                if forward {
                    next_search_match_centered(ed, window, cx);
                } else {
                    previous_search_match_centered(ed, window, cx);
                }
            },
        );
    }

    pub(crate) fn open_file_find(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(slot) = self.editors.get_mut(&id) else {
            return;
        };
        let find = slot
            .find
            .get_or_insert_with(|| FileFind::new(id, &slot.state, window, cx));
        let selected = slot.state.read(cx).selected_text().to_string();
        let query = find.query.update(cx, |input, cx| {
            if !selected.is_empty() {
                input.set_value(selected, window, cx);
            }
            input.focus(window, cx);
            input.select_all(window, cx);
            input.value()
        });
        slot.state.update(cx, |ed, cx| {
            ed.set_search_query(query, ed.search_session().case_insensitive, cx);
        });
        cx.notify();
    }

    pub(crate) fn close_file_find(
        &self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(slot) = self.editors.get(&id) {
            slot.state.update(cx, |ed, cx| {
                ed.close_search(cx);
                ed.focus(window, cx);
            });
            cx.notify();
        }
    }

    pub(crate) fn render_file_find(
        &self,
        id: DocumentId,
        cx: &RenderCx<'_>,
    ) -> Option<gpui_kit::Stateful<Div>> {
        let slot = self.editors.get(&id)?;
        let find = slot.find.as_ref()?;
        let session = slot.state.read(cx).search_session();
        if !session.is_active() {
            return None;
        }

        let mut panel = div()
            .id(("file-find", id.raw()))
            .key_context("FileFind")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_1()
            .p_1()
            .bg(cx.theme().secondary)
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_action(cx.listener(move |this, _: &CloseFileFind, window, cx| {
                this.close_file_find(id, window, cx);
            }))
            .on_action(cx.listener(move |this, _: &CycleFindField, window, cx| {
                if let Some(find) = this.editors.get(&id).and_then(|s| s.find.as_ref()) {
                    let field = if this.config.find_mode.shows_replacement()
                        && find.query.read(cx).focus_handle(cx).is_focused(window)
                    {
                        &find.replacement
                    } else {
                        &find.query
                    };
                    field.update(cx, |input, cx| input.focus(window, cx));
                }
            }))
            .child(self.render_find_query(id, slot, find, cx));
        let no_matches = session.matcher.is_empty();
        if self.config.find_mode.shows_replacement() {
            let mut row = div().flex().items_center().gap_1().child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(Input::new(&find.replacement).small()),
            );
            for (key, label, all) in [
                ("replace-one", "Replace", false),
                ("replace-all", "Replace All", true),
            ] {
                let input = find.replacement.clone();
                let editor = slot.state.clone();
                row = row.child(
                    Button::new((key, id.raw()))
                        .small()
                        .label(label)
                        .disabled(no_matches)
                        .on_click(cx.listener(move |_, _, window, cx| {
                            let replacement = input.read(cx).value();
                            editor.update(cx, |ed, cx| {
                                if all {
                                    ed.replace_all_search_matches(&replacement, window, cx);
                                } else {
                                    replace_and_advance(ed, &replacement, window, cx);
                                }
                            });
                            input.update(cx, |input, cx| input.focus(window, cx));
                            cx.notify();
                        })),
                );
            }
            panel = panel.child(row);
        }
        Some(panel)
    }
    fn render_find_query(
        &self,
        id: DocumentId,
        slot: &crate::workspace::EditorSlot,
        find: &FileFind,
        cx: &RenderCx<'_>,
    ) -> Div {
        let session = slot.state.read(cx).search_session();
        let editor = slot.state.clone();
        let replace_toggle = Button::new(("replace-toggle", id.raw()))
            .ghost()
            .xsmall()
            .icon(IconName::Replace)
            .tooltip("Show or hide Replace")
            .selected(self.config.find_mode.shows_replacement())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.config.find_mode.toggle();
                this.persist_config_async(cx);
                if let Some(find) = this.editors.get(&id).and_then(|s| s.find.as_ref()) {
                    let field = if this.config.find_mode.shows_replacement() {
                        &find.replacement
                    } else {
                        &find.query
                    };
                    field.update(cx, |input, cx| input.focus(window, cx));
                }
                cx.notify();
            }));
        render_find_row(FindRow {
            id: id.raw(),
            query: find.query.clone(),
            match_case: !session.case_insensitive,
            label: session.matcher.label().into(),
            has_matches: !session.matcher.is_empty(),
            leading: Some(replace_toggle.into_any_element()),
            on_toggle_case: Box::new(cx.listener(move |_, _, _, cx| {
                editor.update(cx, |ed, cx| {
                    ed.set_search_query(
                        ed.search_session().query.clone(),
                        !ed.search_session().case_insensitive,
                        cx,
                    );
                });
                cx.notify();
            })),
            on_previous: Box::new(cx.listener(move |this, _, window, cx| {
                this.step_find_match(id, false, window, cx);
                cx.notify();
            })),
            on_next: Box::new(cx.listener(move |this, _, window, cx| {
                this.step_find_match(id, true, window, cx);
                cx.notify();
            })),
            on_close: Box::new(
                cx.listener(move |this, _, window, cx| this.close_file_find(id, window, cx)),
            ),
        })
    }
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// The query row of a find bar (text tabs and PDF tabs share it).
pub(crate) struct FindRow {
    pub(crate) id: u64,
    pub(crate) query: Entity<InputState>,
    pub(crate) match_case: bool,
    pub(crate) label: SharedString,
    pub(crate) has_matches: bool,
    /// A control before the query field (the Replace toggle in text tabs).
    pub(crate) leading: Option<AnyElement>,
    pub(crate) on_toggle_case: ClickHandler,
    pub(crate) on_previous: ClickHandler,
    pub(crate) on_next: ClickHandler,
    pub(crate) on_close: ClickHandler,
}

/// Query field, Match Case, the result label, previous/next, and close.
pub(crate) fn render_find_row(row: FindRow) -> Div {
    let button = |key: &'static str, icon, tip| {
        Button::new((key, row.id))
            .ghost()
            .xsmall()
            .icon(icon)
            .tooltip(tip)
    };
    div()
        .flex()
        .items_center()
        .gap_1()
        .children(row.leading)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .child(Input::new(&row.query).small()),
        )
        .child(
            button("match-case", IconName::CaseSensitive, "Match case")
                .selected(row.match_case)
                .on_click(row.on_toggle_case),
        )
        .child(div().text_xs().child(row.label))
        .child(
            button("find-prev", IconName::ChevronLeft, "Previous match")
                .disabled(!row.has_matches)
                .on_click(row.on_previous),
        )
        .child(
            button("find-next", IconName::ChevronRight, "Next match")
                .disabled(!row.has_matches)
                .on_click(row.on_next),
        )
        .child(button("find-close", IconName::Close, "Close (Esc)").on_click(row.on_close))
}

/// End caret for a Project Search match selection starting at `start`.
fn selection_end_position(start: Position, select_chars: u32) -> Position {
    Position::new(start.line, start.character.saturating_add(select_chars))
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::input::Position;

    use super::{next_match_target, selection_end_position};

    #[test]
    fn next_match_target_skips_inserted_matches_and_wraps() {
        // Ordinary replacement: "foo foo foo" -> "bar foo foo", matches at [4..7, 8..11].
        assert_eq!(next_match_target(&[4..7, 8..11], 3), 0);

        // Replacement containing query: "foo foo" -> "foo_bar foo", matches at [0..3, 8..11].
        assert_eq!(next_match_target(&[0..3, 8..11], 7), 1);

        // Identical replacement at last match wraps back to index 0.
        assert_eq!(next_match_target(&[0..3, 8..11], 11), 0);

        // Empty remaining matches returns 0 safely.
        assert_eq!(next_match_target(&[], 5), 0);
    }

    #[test]
    fn selection_end_position_extends_by_query_length() {
        let start = Position::new(3, 8);
        assert_eq!(selection_end_position(start, 5), Position::new(3, 13));
        assert_eq!(selection_end_position(start, 0), start);
    }
}
