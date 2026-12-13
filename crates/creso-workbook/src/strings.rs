//! The shared string table (`xl/sharedStrings.xml`). Edited cells store inline strings, so
//! the table is only read, never rewritten.

use std::sync::Arc;

use quick_xml::events::Event;

use crate::WorkbookError;
use crate::xml;

/// Most shared strings that are read.
const MAX_STRINGS: usize = 4_000_000;

/// Parses the shared strings; rich text runs are joined, phonetic hints skipped.
///
/// # Errors
/// [`WorkbookError::Invalid`] for malformed XML, [`WorkbookError::TooLarge`] for too many
/// strings.
pub(crate) fn parse(text: &str) -> Result<Vec<Arc<str>>, WorkbookError> {
    let mut reader = xml::reader(text);
    let mut strings = Vec::new();
    let mut current: Option<String> = None;
    let mut in_text = false;
    let mut phonetic = 0usize;
    loop {
        let (event, _) = xml::next(&mut reader, "shared strings")?;
        match event {
            Event::Start(start) => match xml::tag_name(&start) {
                "si" => current = Some(String::new()),
                "t" if phonetic == 0 => in_text = true,
                "rPh" => phonetic += 1,
                _ => {}
            },
            Event::Empty(start) if xml::tag_name(&start) == "si" => strings.push(Arc::from("")),
            Event::End(end) => match xml::local(end.name().0) {
                "si" => {
                    let text = current.take().unwrap_or_default();
                    strings.push(Arc::from(xml::decode_xstring(&text)));
                    if strings.len() > MAX_STRINGS {
                        return Err(WorkbookError::TooLarge);
                    }
                }
                "t" => in_text = false,
                "rPh" => phonetic = phonetic.saturating_sub(1),
                _ => {}
            },
            Event::Text(content) if in_text => {
                if let Some(current) = current.as_mut() {
                    current.push_str(&content.xml10_content());
                }
            }
            Event::GeneralRef(reference) if in_text => {
                if let Some(current) = current.as_mut() {
                    xml::push_ref(&reference, current);
                }
            }
            Event::CData(data) if in_text => {
                if let Some(current) = current.as_mut() {
                    current.push_str(&data.xml10_content());
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(strings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_runs_and_skips_phonetics() -> Result<(), WorkbookError> {
        let text = r#"<sst><si><t>plain &amp; simple</t></si><si><r><t>bo</t></r><r><t xml:space="preserve">ld </t></r><rPh><t>ignored</t></rPh></si><si/></sst>"#;
        let strings = parse(text)?;
        let strings: Vec<&str> = strings.iter().map(AsRef::as_ref).collect();
        assert_eq!(strings, ["plain & simple", "bold ", ""]);
        Ok(())
    }
}
