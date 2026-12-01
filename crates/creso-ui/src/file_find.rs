//! In-file search controls backed by the editor's native search session.
use creso_core::DocumentId;
use gpui_kit::component::{
    ActiveTheme, Disableable, IconName, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::{EditorState, Input, InputEvent, InputState, Position, RopeExt as _},
};
use gpui_kit::{
    AppContext, Context, Div, Entity, Focusable, InteractiveElement, ParentElement,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};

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
            move |_, input, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => {
                        let query = input.read(cx).value();
                        target.update(cx, |ed, cx| {
                            ed.set_search_query(query, ed.search_session().case_insensitive, cx);
                        });
                    }
                    InputEvent::PressEnter { shift, .. } => {
                        target.update(cx, |ed, cx| {
                            if *shift {
                                previous_search_match_centered(ed, window, cx);
                            } else {
                                next_search_match_centered(ed, window, cx);
                            }
                        });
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

/// Jump to `position` with the match near the vertical center.
///
/// Unlike Cmd+F (`next_search_match`), `set_cursor_position` only applies a
/// minimal deferred scroll — and no-ops entirely before the first layout. The
/// first paint then reveals via `layout_cursors`, which reads
/// `cursor_surrounding_lines` at paint time. Resetting the override in the same
/// update (as Cmd+F can) therefore falls back to the default 3-line bottom
/// margin for freshly opened files.
///
/// Returns `true` when the caller must clear the surrounding-lines override
/// after layout has painted (fresh editors). Returns `false` when the scroll
/// was applied immediately and the override was already cleared.
pub(crate) fn set_cursor_position_centered(
    ed: &mut EditorState,
    position: Position,
    window: &mut Window,
    cx: &mut Context<'_, EditorState>,
) -> bool {
    ed.set_cursor_surrounding_lines(Some(SEARCH_REVEAL_SURROUNDING_LINES), window, cx);
    ed.set_cursor_position(position, window, cx);

    // Already laid out: overwrite the Minimal deferred scroll with a centered
    // target (half-viewport padding matches gpui-base's surround clamp).
    if let Some(line_height) = ed.line_height() {
        let viewport_h = f64::from(f32::from(ed.input_bounds().size.height));
        let line_h = f64::from(f32::from(line_height));
        if line_h > 0.0 && viewport_h > 0.0 {
            let row_top = f64::from(position.line) * line_h;
            ed.set_scroll_y_f64((viewport_h / 2.0 - row_top).min(0.0), cx);
            ed.set_cursor_surrounding_lines(None, window, cx);
            return false;
        }
    }

    // No layout yet — leave the surround override for the first paint reveal.
    true
}

/// Centers on `start`, then selects `select_chars` UTF-8 characters from that caret.
///
/// Used by Project Search result clicks so the match is visibly marked, matching
/// in-file Find navigation. Returns the same post-layout clear flag as
/// [`set_cursor_position_centered`].
pub(crate) fn select_chars_centered(
    ed: &mut EditorState,
    start: Position,
    select_chars: u32,
    window: &mut Window,
    cx: &mut Context<'_, EditorState>,
) -> bool {
    let needs_post_layout_clear = set_cursor_position_centered(ed, start, window, cx);
    if select_chars == 0 {
        return needs_post_layout_clear;
    }
    let end = selection_end_position(start, select_chars);
    let start_offset = ed.text().position_to_offset(&start);
    let end_offset = ed.text().position_to_offset(&end);
    if end_offset > start_offset {
        ed.set_selected_range(start_offset..end_offset, cx);
    }
    needs_post_layout_clear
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
            .get_or_insert_with(|| FileFind::new(&slot.state, window, cx));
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
        cx: &Context<'_, Self>,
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
        cx: &Context<'_, Self>,
    ) -> Div {
        let session = slot.state.read(cx).search_session();
        let button = |key: &'static str, icon, tip| {
            Button::new((key, id.raw()))
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(tip)
        };
        let no_matches = session.matcher.is_empty();
        let query = &find.query;
        let editor = slot.state.clone();
        let previous = editor.clone();
        let next = editor.clone();
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                button("replace-toggle", IconName::Replace, "Show or hide Replace")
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
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(Input::new(query).small()),
            )
            .child(
                button("match-case", IconName::CaseSensitive, "Match case")
                    .selected(!session.case_insensitive)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        editor.update(cx, |ed, cx| {
                            ed.set_search_query(
                                ed.search_session().query.clone(),
                                !ed.search_session().case_insensitive,
                                cx,
                            );
                        });
                        cx.notify();
                    })),
            )
            .child(div().text_xs().child(session.matcher.label()))
            .child(
                button("find-prev", IconName::ChevronLeft, "Previous match")
                    .disabled(no_matches)
                    .on_click(cx.listener(move |_, _, window, cx| {
                        previous.update(cx, |ed, cx| {
                            previous_search_match_centered(ed, window, cx);
                        });
                        cx.notify();
                    })),
            )
            .child(
                button("find-next", IconName::ChevronRight, "Next match")
                    .disabled(no_matches)
                    .on_click(cx.listener(move |_, _, window, cx| {
                        next.update(cx, |ed, cx| {
                            next_search_match_centered(ed, window, cx);
                        });
                        cx.notify();
                    })),
            )
            .child(
                button("find-close", IconName::Close, "Close (Esc)").on_click(
                    cx.listener(move |this, _, window, cx| this.close_file_find(id, window, cx)),
                ),
            )
    }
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
