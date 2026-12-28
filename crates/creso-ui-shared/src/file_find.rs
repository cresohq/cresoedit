use std::fmt;

use creso_kit::assets::IconName as LucideIcon;
use creso_kit::component::{
    Disableable, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputState},
};
use creso_kit::{
    AnyElement, App, ClickEvent, Div, Entity, ParentElement, SharedString, Styled, Window, div, px,
};

use crate::actions::SearchToggle;

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// The query row of a find bar.
pub struct FindRow {
    pub id: u64,
    pub query: Entity<InputState>,
    pub match_case: bool,
    pub label: SharedString,
    pub has_matches: bool,
    /// A control before the query field (the Replace toggle in text tabs).
    pub leading: Option<AnyElement>,
    /// Why the query cannot be searched (an invalid regex), shown under the field.
    pub error: Option<SharedString>,
    /// Regex and Whole word (text tabs only).
    pub pattern_toggles: Option<PatternToggles>,
    pub on_toggle_case: ClickHandler,
    pub on_previous: ClickHandler,
    pub on_next: ClickHandler,
    pub on_close: ClickHandler,
}

impl fmt::Debug for FindRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FindRow")
            .field("id", &self.id)
            .field("match_case", &self.match_case)
            .field("has_matches", &self.has_matches)
            .field("pattern_toggles", &self.pattern_toggles)
            .finish_non_exhaustive()
    }
}

/// The Regex and Whole word toggles of a find row.
pub struct PatternToggles {
    pub regex: bool,
    pub whole_word: bool,
    pub on_toggle_regex: ClickHandler,
    pub on_toggle_whole_word: ClickHandler,
}

impl fmt::Debug for PatternToggles {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PatternToggles")
            .field("regex", &self.regex)
            .field("whole_word", &self.whole_word)
            .finish_non_exhaustive()
    }
}

/// Query field, Match case (plus Regex and Whole word), the result label, previous/next, close,
/// and an invalid query's error under the field.
pub fn render_find_row(row: FindRow, error_color: creso_kit::Hsla) -> Div {
    let button = |key: &'static str, icon: LucideIcon, tip: SharedString| {
        Button::new((key, row.id))
            .ghost()
            .xsmall()
            .icon(icon)
            .tooltip(tip)
    };
    let (regex_toggle, whole_word_toggle) = row.pattern_toggles.map_or((None, None), |toggles| {
        (
            Some(
                button(
                    "regex",
                    LucideIcon::Regex,
                    SearchToggle::Regex.tooltip().into(),
                )
                .selected(toggles.regex)
                .on_click(toggles.on_toggle_regex),
            ),
            Some(
                button(
                    "whole-word",
                    LucideIcon::WholeWord,
                    SearchToggle::WholeWord.tooltip().into(),
                )
                .selected(toggles.whole_word)
                .on_click(toggles.on_toggle_whole_word),
            ),
        )
    });
    let controls = div()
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
            button(
                "match-case",
                LucideIcon::CaseSensitive,
                SearchToggle::MatchCase.tooltip().into(),
            )
            .selected(row.match_case)
            .on_click(row.on_toggle_case),
        )
        .children(whole_word_toggle)
        .children(regex_toggle)
        .child(div().text_xs().child(row.label))
        .child(
            button(
                "find-prev",
                LucideIcon::ChevronLeft,
                tr!("shared.file_find.previous_match").into(),
            )
            .disabled(!row.has_matches)
            .on_click(row.on_previous),
        )
        .child(
            button(
                "find-next",
                LucideIcon::ChevronRight,
                tr!("shared.file_find.next_match").into(),
            )
            .disabled(!row.has_matches)
            .on_click(row.on_next),
        )
        .child(
            button(
                "find-close",
                LucideIcon::Close,
                tr!("shared.file_find.close_esc").into(),
            )
            .on_click(row.on_close),
        );
    div().flex().flex_col().gap_0p5().child(controls).children(
        row.error
            .map(|error| div().text_xs().text_color(error_color).child(error)),
    )
}
