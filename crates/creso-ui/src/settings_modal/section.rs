use creso_i18n::Key;
use creso_kit::{Div, Hsla, IntoElement, ParentElement, Styled, div};

pub(crate) fn settings_query_matches(query: &str, labels: &[&str]) -> bool {
    query.split_whitespace().all(|word| {
        labels
            .iter()
            .any(|label| label.to_lowercase().contains(word))
    })
}

/// Like [`settings_query_matches`] for names from the language files, shown or English.
pub(crate) fn settings_names_match(query: &str, names: &[Key]) -> bool {
    query
        .split_whitespace()
        .all(|word| names.iter().any(|name| Label::from(*name).matches(word)))
}

/// The name of a section or row: the text shown, and the English one the search also finds, because
/// the documentation and agents use it.
#[derive(Clone, Copy)]
pub(crate) struct Label {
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

pub(crate) struct SettingsSection<'a> {
    title: &'static str,
    query: &'a str,
    rows: Option<Div>,
}

impl<'a> SettingsSection<'a> {
    pub(crate) fn new(title: impl Into<Label>, query: &'a str, keywords: &[&str]) -> Self {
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

    pub(crate) const fn query(&self) -> &'a str {
        self.query
    }

    pub(crate) fn row<E: IntoElement>(
        &mut self,
        label: impl Into<Label>,
        keywords: &[&str],
        render: impl FnOnce(&'static str) -> E,
    ) {
        let label = label.into();
        if label.matches(self.query)
            || settings_query_matches(self.query, keywords)
            || super::modified::search_label(self.query) == Some(label.text)
        {
            self.child(render(label.text));
        }
    }

    pub(crate) fn child(&mut self, row: impl IntoElement) {
        let rows = self
            .rows
            .take()
            .unwrap_or_else(|| div().flex().flex_col().gap_2());
        self.rows = Some(rows.child(row));
    }

    pub(crate) fn finish(self, muted: Hsla) -> Option<Div> {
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

pub(crate) fn settings_page(sections: impl IntoIterator<Item = Option<Div>>) -> Option<Div> {
    let mut sections = sections.into_iter().flatten().peekable();
    sections.peek()?;
    Some(div().flex().flex_col().gap_4().children(sections))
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
