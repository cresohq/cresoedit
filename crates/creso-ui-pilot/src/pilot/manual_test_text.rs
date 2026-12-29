//! Display text of the manual test list, built once when the list is (re)loaded.
//!
//! The Pilot view hands these exact strings to its selectable text views on every render, so the
//! Markdown views recognize them without comparing or parsing again until the list changes.

use creso_kit::SharedString;
use creso_pilot::ManualTestList;

use creso_ui_shared::markdown_urls::linkify_markdown_urls;

/// What the Pilot view shows for one manual test entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ManualTestText {
    /// The heading (`#N Title`), shown as plain selectable text.
    pub(crate) heading: SharedString,
    /// The notes as Markdown, bare URLs turned into links; `None` without notes.
    pub(crate) notes: Option<SharedString>,
}

impl ManualTestText {
    pub(crate) fn new(heading: &str, body: &str) -> Self {
        let body = body.trim();
        Self {
            heading: SharedString::from(heading.to_owned()),
            notes: (!body.is_empty()).then(|| SharedString::from(linkify_markdown_urls(body))),
        }
    }
}

/// One [`ManualTestText`] per entry, in list order.
pub(crate) fn manual_test_texts(list: &ManualTestList) -> Vec<ManualTestText> {
    let entries = list.entries.iter();
    entries
        .map(|entry| ManualTestText::new(&entry.heading, &entry.body))
        .collect()
}

#[cfg(test)]
mod tests {
    use creso_pilot::{ManualTestEntry, ManualTestList};

    use super::manual_test_texts;

    fn entry(heading: &str, body: &str) -> ManualTestEntry {
        ManualTestEntry {
            heading: heading.to_owned(),
            issue: None,
            tested: false,
            body: body.to_owned(),
        }
    }

    #[test]
    fn keeps_heading_and_markdown_notes_in_list_order() {
        let list = ManualTestList {
            preamble: String::new(),
            entries: vec![
                entry("#12 Add dark mode", "1. Run:\n\n```sh\ncargo run\n```"),
                entry("#13 Fix `copy`", "  \n"),
            ],
        };
        let texts = manual_test_texts(&list);
        assert_eq!(texts.len(), 2);
        let first = texts
            .first()
            .map(|t| (t.heading.as_ref(), t.notes.as_deref()));
        assert_eq!(
            first,
            Some((
                "#12 Add dark mode",
                Some("1. Run:\n\n```sh\ncargo run\n```")
            ))
        );
        let second = texts
            .get(1)
            .map(|t| (t.heading.as_ref(), t.notes.is_none()));
        assert_eq!(second, Some(("#13 Fix `copy`", true)));
    }

    #[test]
    fn links_bare_urls_outside_code() {
        let list = ManualTestList {
            preamble: String::new(),
            entries: vec![entry(
                "#1 Server",
                "Open http://localhost:3000.\n\n```sh\ncurl http://localhost:3000\n```",
            )],
        };
        let notes = manual_test_texts(&list)
            .first()
            .and_then(|t| t.notes.clone());
        assert_eq!(
            notes.as_deref(),
            Some("Open <http://localhost:3000>.\n\n```sh\ncurl http://localhost:3000\n```")
        );
    }
}
