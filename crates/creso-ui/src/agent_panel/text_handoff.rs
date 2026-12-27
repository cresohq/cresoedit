//! Hands a block of text (for example a Git error) to a new agent chat as a context chip.

use std::path::PathBuf;

use creso_agents::ContextAttachment;

use super::inline_attachments::normalize_newlines;

/// Builds a pasted-text chip named `name` that carries all of `text`, or `None` for blank text.
pub(super) fn named_text_attachment(name: &str, text: &str) -> Option<ContextAttachment> {
    let normalized = normalize_newlines(text);
    if normalized.trim().is_empty() {
        return None;
    }
    let line_count = normalized.lines().count().max(1);
    let label = if line_count == 1 {
        name.to_owned()
    } else {
        tr!("agents.shared.lines", name, line_count)
    };
    Some(ContextAttachment {
        label,
        path: PathBuf::from(format!("clipboard/{name}.txt")),
        line_range: Some((1, line_count)),
        snippet: Some(normalized),
        image: None,
        prompt_skill: false,
        inline_range: None,
    })
}

#[cfg(test)]
mod tests {
    use super::named_text_attachment;

    #[test]
    fn multi_line_text_becomes_a_counted_paste_chip() {
        let chip = named_text_attachment("git-error", "Git Error\r\n\r\nfatal: nope");
        let chip = chip.as_ref();
        assert_eq!(chip.map(|c| c.label.as_str()), Some("git-error (3 lines)"));
        assert_eq!(
            chip.and_then(|c| c.snippet.as_deref()),
            Some("Git Error\n\nfatal: nope")
        );
        assert!(chip.is_some_and(|c| c.path.starts_with("clipboard")));
    }

    #[test]
    fn single_line_and_blank_text() {
        let chip = named_text_attachment("git-error", "boom");
        assert_eq!(chip.map(|c| c.label), Some(String::from("git-error")));
        assert!(named_text_attachment("git-error", " \n ").is_none());
    }
}
