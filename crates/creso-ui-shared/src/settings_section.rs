//! The groups of rows on a settings page, and which of them the search finds.

mod preferences;

use creso_i18n::Key;
use creso_kit::{Div, Hsla, IntoElement, ParentElement, Styled, div, px, rems};

pub use preferences::{PREFERENCES, Preference};

pub fn settings_query_matches(query: &str, labels: &[&str]) -> bool {
    query.split_whitespace().all(|word| {
        labels
            .iter()
            .any(|label| label.to_lowercase().contains(word))
    })
}

/// Like [`settings_query_matches`] for names from the language files, shown or English.
pub fn settings_names_match(query: &str, names: &[Key]) -> bool {
    query
        .split_whitespace()
        .all(|word| names.iter().any(|name| Label::from(*name).matches(word)))
}

/// The name of a section or row: the text shown, and the English one the search also finds, because
/// the documentation and agents use it.
#[derive(Debug, Clone, Copy)]
pub struct Label {
    text: &'static str,
    english: &'static str,
}

impl Label {
    fn matches(self, query: &str) -> bool {
        settings_query_matches(query, &[self.text, self.english])
    }
}

impl From<Key> for Label {
    fn from(key: Key) -> Self {
        Self {
            text: key.text(),
            english: key.english(),
        }
    }
}

impl From<&'static str> for Label {
    fn from(text: &'static str) -> Self {
        Self {
            text,
            english: text,
        }
    }
}

/// The rows of one section that the search finds.
pub struct SettingsSection<'a> {
    title: &'static str,
    query: &'a str,
    rows: Option<Div>,
}

impl std::fmt::Debug for SettingsSection<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsSection")
            .field("title", &self.title)
            .field("query", &self.query)
            .finish_non_exhaustive()
    }
}

impl<'a> SettingsSection<'a> {
    pub fn new(title: impl Into<Label>, query: &'a str, keywords: &[&str]) -> Self {
        let title = title.into();
        let query = if title.matches(query) || settings_query_matches(query, keywords) {
            ""
        } else {
            query
        };
        Self {
            title: title.text,
            query,
            rows: None,
        }
    }

    pub const fn query(&self) -> &'a str {
        self.query
    }

    pub fn row<E: IntoElement>(
        &mut self,
        label: impl Into<Label>,
        keywords: &[&str],
        render: impl FnOnce(&'static str) -> E,
    ) {
        let label = label.into();
        if label.matches(self.query)
            || settings_query_matches(self.query, keywords)
            || preferences::search_label(self.query) == Some(label.text)
        {
            self.child(render(label.text));
        }
    }

    pub fn child(&mut self, row: impl IntoElement) {
        let rows = self
            .rows
            .take()
            .unwrap_or_else(|| div().flex().flex_col().gap_2());
        self.rows = Some(rows.child(row));
    }

    pub fn finish(self, muted: Hsla) -> Option<Div> {
        self.rows.map(|rows| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(creso_kit::FontWeight::SEMIBOLD)
                        .text_color(muted)
                        .child(self.title),
                )
                .child(rows)
        })
    }
}

pub fn settings_page(sections: impl IntoIterator<Item = Option<Div>>) -> Option<Div> {
    let mut sections = sections.into_iter().flatten().peekable();
    sections.peek()?;
    Some(div().flex().flex_col().gap_4().children(sections))
}

/// Width the text of a settings row keeps next to the control.
pub const ROW_TEXT_MIN_REMS: f32 = 10.0;

/// Places the text of a settings row on the left and its control on the right.
///
/// The text keeps at least [`ROW_TEXT_MIN_REMS`]. A control that does not fit next to it moves
/// below it and is at most as wide as the row, so that long text inside the control wraps.
pub fn setting_row_layout(text: impl IntoElement + Styled, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x_3()
        .gap_y_1p5()
        .child(
            text.flex_1()
                .flex_basis(rems(ROW_TEXT_MIN_REMS))
                .min_w(px(0.0)),
        )
        .child(div().flex_shrink_0().max_w_full().child(control))
}

#[cfg(test)]
mod tests {
    use super::{Label, SettingsSection, settings_query_matches};

    #[test]
    fn search_matches_displayed_labels_and_keywords() {
        assert!(settings_query_matches("width side", &["Sidebar width"]));
        assert!(settings_query_matches("size font", &["Editor font size"]));
        assert!(settings_query_matches("width", &["Sidebar width"]));
        assert!(settings_query_matches("claude code", &["Claude Code"]));
        assert!(settings_query_matches(
            "model download",
            &["Model downloads"]
        ));
        assert!(!settings_query_matches("width", &["Show sidebar"]));
    }

    #[test]
    fn a_translated_label_is_also_found_by_its_english_name() {
        let label = Label {
            text: "粘性滚动",
            english: "Sticky scroll",
        };
        assert!(label.matches("粘性"));
        assert!(label.matches("sticky scroll"));
        assert!(!label.matches("font"));
    }

    #[test]
    fn section_matches_expand_only_the_matching_group() {
        assert_eq!(
            SettingsSection::new("Dictation", "local", &["Local"]).query(),
            ""
        );
        assert_eq!(
            SettingsSection::new("Dictation", "local", &["Whisper"]).query(),
            "local"
        );
    }
}
