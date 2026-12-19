use gpui_kit::{Div, Hsla, IntoElement, ParentElement, Styled, div};

pub(crate) fn settings_query_matches(query: &str, labels: &[&str]) -> bool {
    query.split_whitespace().all(|word| {
        labels
            .iter()
            .any(|label| label.to_lowercase().contains(word))
    })
}

pub(crate) struct SettingsSection<'a> {
    title: &'static str,
    query: &'a str,
    rows: Option<Div>,
}

impl<'a> SettingsSection<'a> {
    pub(crate) fn new(title: &'static str, query: &'a str, keywords: &[&str]) -> Self {
        let query =
            if settings_query_matches(query, &[title]) || settings_query_matches(query, keywords) {
                ""
            } else {
                query
            };
        Self {
            title,
            query,
            rows: None,
        }
    }

    pub(crate) const fn query(&self) -> &'a str {
        self.query
    }

    pub(crate) fn row<E: IntoElement>(
        &mut self,
        label: &'static str,
        keywords: &[&str],
        render: impl FnOnce(&'static str) -> E,
    ) {
        if settings_query_matches(self.query, &[label])
            || settings_query_matches(self.query, keywords)
            || super::modified::search_label(self.query) == Some(label)
        {
            self.child(render(label));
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
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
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
    use super::{SettingsSection, settings_query_matches};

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
