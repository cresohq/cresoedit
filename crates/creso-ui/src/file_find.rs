//! In-file search controls backed by the editor's native search session.
mod fold_reveal;
mod history;
mod options;

use creso_ui_shared::localized_input::LocalizedPlaceholder as _;
use std::borrow::Cow;

pub(crate) use creso_ui_shared::file_find::{FindRow, PatternToggles, render_find_row};

use crate::workspace::render_cx::RenderCx;
use creso_core::DocumentId;
use creso_kit::component::{
    ActiveTheme, Disableable, IconName, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::{EditorState, Input, InputEvent, InputState, MoveDown, MoveUp, Position, RopeExt as _},
};
use creso_kit::{
    AppContext, Context, Div, Entity, Focusable, InteractiveElement, IntoElement as _,
    ParentElement, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};

use crate::actions::{
    CloseFileFind, CycleFindField, SearchToggle, ToggleSearchMatchCase, ToggleSearchRegex,
    ToggleSearchWholeWord,
};
use crate::workspace::CresoWorkspace;
use creso_projects::SearchPattern;
use fold_reveal::{TypedReveal, center_offset, reveal_folded_match, show_typed_match};
pub(crate) use history::FileFindHistory;
use history::{FileFindHistoryNav, FindField};
use options::{FindOptions, expand_replacement};

/// Large enough that creso-kit-base clamps surrounding padding to half the viewport,
/// so search jumps land near the vertical center instead of the bottom edge.
const SEARCH_REVEAL_SURROUNDING_LINES: usize = 10_000;

pub(crate) struct FileFind {
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    /// Regex and Whole word toggles of this find bar (Match case lives in the editor session).
    options: FindOptions,
    /// Up/Down browse state of the two fields (the entries live in the workspace).
    history_nav: FileFindHistoryNav,
    /// Folds opened for the hit of the query as typed so far.
    typed_reveal: Option<TypedReveal>,
    _subscriptions: [Subscription; 2],
}

impl FileFind {
    fn new(doc_id: DocumentId, window: &mut Window, cx: &mut Context<'_, CresoWorkspace>) -> Self {
        let query = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("app.file_find.find"),
                window,
                cx,
            )
        });
        let replacement = cx.new(|cx| {
            InputState::new(window, cx).localized_placeholder(
                || tr!("app.file_find.replace"),
                window,
                cx,
            )
        });
        let query_events = cx.subscribe_in(
            &query,
            window,
            move |ws, input, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => {
                        ws.abandon_file_find_browse(doc_id, FindField::Query);
                        let query = input.read(cx).value();
                        ws.change_find_query(doc_id, &query, None, cx);
                    }
                    InputEvent::PressEnter { shift, .. } => {
                        ws.step_find_match(doc_id, !*shift, window, cx);
                    }
                    _ => return,
                }
                cx.notify();
            },
        );
        let replace_events = cx.subscribe_in(
            &replacement,
            window,
            move |ws, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => ws.abandon_file_find_browse(doc_id, FindField::Replacement),
                InputEvent::PressEnter { .. } => {
                    let replacement = input.read(cx).value();
                    ws.replace_find_matches(doc_id, &replacement, false, window, cx);
                    cx.notify();
                }
                _ => {}
            },
        );
        Self {
            query,
            replacement,
            options: FindOptions::default(),
            history_nav: FileFindHistoryNav::default(),
            typed_reveal: None,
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

/// Centers the caret or match selection starting at `start` in the editor and opens the folds
/// that hide it.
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
    // First, so that the scroll below knows the row the line gets.
    ed.unfold_at(start, cx);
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
    if center_offset(ed, start_offset, cx) {
        ed.set_cursor_surrounding_lines(None, window, cx);
        return false;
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
    reveal_folded_match(ed, cx);
    ed.set_cursor_surrounding_lines(None, window, cx);
}

fn previous_search_match_centered(
    ed: &mut EditorState,
    window: &mut Window,
    cx: &mut Context<'_, EditorState>,
) {
    ed.set_cursor_surrounding_lines(Some(SEARCH_REVEAL_SURROUNDING_LINES), window, cx);
    ed.previous_search_match(cx);
    reveal_folded_match(ed, cx);
    ed.set_cursor_surrounding_lines(None, window, cx);
}

/// Skip any new matches inside the inserted text, including identical replacements.
///
/// With a regex `pattern`, `$1` / `${name}` in `replacement` insert the match's capture groups.
fn replace_and_advance(
    ed: &mut EditorState,
    replacement: &str,
    pattern: Option<&SearchPattern>,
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
    let replacement = pattern.map_or(Cow::Borrowed(replacement), |pattern| {
        Cow::Owned(expand_replacement(
            pattern,
            ed.text(),
            range.clone(),
            replacement,
        ))
    });
    if ed.replace_current_search_match(&replacement, window, cx) {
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
        reveal_folded_match(ed, cx);
        ed.set_cursor_surrounding_lines(None, window, cx);
    }
}

impl CresoWorkspace {
    fn abandon_file_find_browse(&mut self, id: DocumentId, field: FindField) {
        if let Some(find) = self
            .editors
            .get_mut(&id)
            .and_then(|slot| slot.find.as_mut())
        {
            find.history_nav.abandon_browse(field);
        }
    }

    /// Searches the editor for `query`, compiled with the find bar's Regex and Whole word
    /// toggles. `case_insensitive` defaults to the editor's current case mode.
    fn apply_find_query(
        &mut self,
        id: DocumentId,
        query: &str,
        case_insensitive: Option<bool>,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(slot) = self.editors.get_mut(&id) else {
            return;
        };
        let case_insensitive = case_insensitive
            .unwrap_or_else(|| slot.state.read(cx).search_session().case_insensitive);
        let matcher = slot
            .find
            .as_mut()
            .and_then(|find| find.options.matcher(query, !case_insensitive));
        let query = query.to_owned();
        slot.state.update(cx, |ed, cx| {
            ed.set_search_query_with_matcher(query, case_insensitive, matcher, cx);
        });
    }

    /// [`Self::apply_find_query`] after the user changed the search, also showing a hit that a
    /// fold hides. Opening the find bar with the last query leaves the folds alone.
    fn change_find_query(
        &mut self,
        id: DocumentId,
        query: &str,
        case_insensitive: Option<bool>,
        cx: &mut Context<'_, Self>,
    ) {
        let origin = self
            .take_typed_reveal(id)
            .and_then(|(reveal, state)| state.update(cx, |ed, cx| reveal.undo(ed, cx)));
        self.apply_find_query(id, query, case_insensitive, cx);
        let Some(slot) = self.editors.get_mut(&id) else {
            return;
        };
        let reveal = slot
            .state
            .update(cx, |ed, cx| show_typed_match(ed, origin, cx));
        if let Some(find) = slot.find.as_mut() {
            find.typed_reveal = reveal;
        }
    }

    /// Ends the typing phase of the search: folds opened so far stay open.
    fn take_typed_reveal(&mut self, id: DocumentId) -> Option<(TypedReveal, Entity<EditorState>)> {
        let slot = self.editors.get_mut(&id)?;
        let reveal = slot.find.as_mut()?.typed_reveal.take()?;
        Some((reveal, slot.state.clone()))
    }

    /// Flips one of the find bar's toggles and searches again with it.
    fn toggle_find_option(
        &mut self,
        id: DocumentId,
        toggle: SearchToggle,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(slot) = self.editors.get_mut(&id) else {
            return;
        };
        let session = slot.state.read(cx).search_session();
        let query = session.query.clone();
        let mut case_insensitive = session.case_insensitive;
        match (toggle, slot.find.as_mut()) {
            (SearchToggle::MatchCase, _) => case_insensitive = !case_insensitive,
            (SearchToggle::Regex, Some(find)) => find.options.regex = !find.options.regex,
            (SearchToggle::WholeWord, Some(find)) => {
                find.options.whole_word = !find.options.whole_word;
            }
            (_, None) => return,
        }
        self.change_find_query(id, &query, Some(case_insensitive), cx);
        cx.notify();
    }

    /// Replaces the current match (and moves on) or every match, with the bar's options.
    fn replace_find_matches(
        &mut self,
        id: DocumentId,
        replacement: &str,
        all: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        history::remember(self, id, &[FindField::Query, FindField::Replacement], cx);
        self.take_typed_reveal(id);
        let Some(slot) = self.editors.get(&id) else {
            return;
        };
        let pattern = slot
            .find
            .as_ref()
            .and_then(|find| find.options.regex_pattern().cloned());
        slot.state.update(cx, |ed, cx| match (&pattern, all) {
            (_, false) => replace_and_advance(ed, replacement, pattern.as_ref(), window, cx),
            (None, true) => {
                ed.replace_all_search_matches(replacement, window, cx);
            }
            (Some(pattern), true) => {
                ed.replace_all_search_matches_with(
                    |text, range| Cow::Owned(expand_replacement(pattern, text, range, replacement)),
                    window,
                    cx,
                );
            }
        });
    }

    /// Selects the next (or previous) match. A step far away is a jump that Go Back returns from.
    fn step_find_match(
        &mut self,
        id: DocumentId,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        history::remember(self, id, &[FindField::Query], cx);
        self.take_typed_reveal(id);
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
            .get_or_insert_with(|| FileFind::new(id, window, cx));
        let selected = slot.state.read(cx).selected_text().to_string();
        let query = find.query.update(cx, |input, cx| {
            if !selected.is_empty() {
                input.set_value(selected, window, cx);
            }
            input.focus(window, cx);
            input.select_all(window, cx);
            input.value()
        });
        self.take_typed_reveal(id);
        self.apply_find_query(id, &query, None, cx);
        cx.notify();
    }

    /// Closes the find bar of `id`, remembering what its fields hold.
    pub(crate) fn close_file_find(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let fields: &[FindField] = if self.config.find_mode.shows_replacement() {
            &[FindField::Query, FindField::Replacement]
        } else {
            &[FindField::Query]
        };
        history::remember(self, id, fields, cx);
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
    ) -> Option<creso_kit::Stateful<Div>> {
        let slot = self.editors.get(&id)?;
        let find = slot.find.as_ref()?;
        let session = slot.state.read(cx).search_session();
        if !session.is_active() {
            return None;
        }

        let mut panel = div()
            .id(("file-find", id.raw()))
            .key_context("FileFind TextFind")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_1()
            .p_1()
            .bg(cx.theme().secondary)
            .on_click(|_, _, cx| cx.stop_propagation())
            // Capture the fields' MoveUp/MoveDown (no-ops in a single-line input) to walk
            // their history, like Project Search.
            .capture_action(cx.listener(move |this, _: &MoveUp, window, cx| {
                if history::navigate(this, id, true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(move |this, _: &MoveDown, window, cx| {
                if history::navigate(this, id, false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(move |this, _: &CloseFileFind, window, cx| {
                this.close_file_find(id, window, cx);
            }))
            .on_action(cx.listener(move |this, _: &ToggleSearchMatchCase, _, cx| {
                this.toggle_find_option(id, SearchToggle::MatchCase, cx);
            }))
            .on_action(cx.listener(move |this, _: &ToggleSearchRegex, _, cx| {
                this.toggle_find_option(id, SearchToggle::Regex, cx);
            }))
            .on_action(cx.listener(move |this, _: &ToggleSearchWholeWord, _, cx| {
                this.toggle_find_option(id, SearchToggle::WholeWord, cx);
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
                ("replace-one", tr!("app.file_find.replace"), false),
                ("replace-all", tr!("app.shared.replace_all"), true),
            ] {
                let input = find.replacement.clone();
                row = row.child(
                    Button::new((key, id.raw()))
                        .small()
                        .label(label)
                        .disabled(no_matches)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let replacement = input.read(cx).value();
                            this.replace_find_matches(id, &replacement, all, window, cx);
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
        let replace_toggle = Button::new(("replace-toggle", id.raw()))
            .ghost()
            .xsmall()
            .icon(IconName::Replace)
            .tooltip(tr!("app.shared.show_or_hide_replace"))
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
        render_find_row(
            FindRow {
                id: id.raw(),
                query: find.query.clone(),
                match_case: !session.case_insensitive,
                label: session.matcher.label().into(),
                has_matches: !session.matcher.is_empty(),
                leading: Some(replace_toggle.into_any_element()),
                error: find.options.error().map(|error| error.to_owned().into()),
                pattern_toggles: Some(PatternToggles {
                    regex: find.options.regex,
                    whole_word: find.options.whole_word,
                    on_toggle_regex: Box::new(cx.listener(move |this, _, _, cx| {
                        this.toggle_find_option(id, SearchToggle::Regex, cx);
                    })),
                    on_toggle_whole_word: Box::new(cx.listener(move |this, _, _, cx| {
                        this.toggle_find_option(id, SearchToggle::WholeWord, cx);
                    })),
                }),
                on_toggle_case: Box::new(cx.listener(move |this, _, _, cx| {
                    this.toggle_find_option(id, SearchToggle::MatchCase, cx);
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
            },
            cx.theme().danger,
        )
    }
}

/// End caret for a Project Search match selection starting at `start`.
fn selection_end_position(start: Position, select_chars: u32) -> Position {
    Position::new(start.line, start.character.saturating_add(select_chars))
}

#[cfg(test)]
mod tests {
    use creso_kit::component::input::Position;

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
