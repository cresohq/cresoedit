//! What a context chip contains: the data behind the read-only preview that opens when a chip
//! with a snippet or an image is clicked. Pure, so it is tested without GPUI.

use std::path::Path;
use std::sync::Arc;

use creso_agents::{AttachedImage, ContextAttachment};

/// Lines past this count are left out of the preview (the Copy button still copies everything).
pub(super) const MAX_PREVIEW_LINES: usize = 20_000;

/// Characters kept per preview line; the rest of a longer line is replaced by `…`.
pub(super) const MAX_PREVIEW_LINE_CHARS: usize = 1_000;

/// Everything the preview dialog shows for one chip.
#[derive(Debug)]
pub(super) struct ChipPreview {
    /// The chip's label, e.g. `review (120 lines)`.
    pub(super) label: String,
    /// Where the content comes from: `Pasted text`, `Terminal`, `src/foo.rs:120-145`, …
    pub(super) source: String,
    /// Line count of the attached text, e.g. `120 lines`; `None` for images.
    pub(super) line_summary: Option<String>,
    /// Displayed lines (each cut to [`MAX_PREVIEW_LINE_CHARS`]), at most [`MAX_PREVIEW_LINES`].
    pub(super) lines: Vec<String>,
    /// Hint shown above the text when lines or characters were left out.
    pub(super) cut_note: Option<String>,
    /// The full attached text, for the Copy button.
    pub(super) full_text: Option<Arc<str>>,
    /// The attached image, when the chip is one.
    pub(super) image: Option<AttachedImage>,
}

/// Preview data for `chip`, or `None` when it carries no content (a plain file reference).
pub(super) fn chip_preview(chip: &ContextAttachment) -> Option<ChipPreview> {
    let text = chip.snippet.as_deref().filter(|text| !text.is_empty());
    if text.is_none() && chip.image.is_none() {
        return None;
    }
    let mut preview = ChipPreview {
        label: chip.label.clone(),
        source: source_label(chip),
        line_summary: None,
        lines: Vec::new(),
        cut_note: None,
        full_text: None,
        image: chip.image.clone(),
    };
    if let Some(text) = text.filter(|_| chip.image.is_none()) {
        fill_text(&mut preview, text);
    }
    Some(preview)
}

/// Whether clicking `chip` opens a preview.
pub(super) fn has_preview_content(chip: &ContextAttachment) -> bool {
    chip.image.is_some() || chip.snippet.as_deref().is_some_and(|text| !text.is_empty())
}

fn fill_text(preview: &mut ChipPreview, text: &str) {
    let total = text.lines().count();
    preview.line_summary = Some(line_count_label(total));
    let mut cut_chars = false;
    preview.lines = text
        .lines()
        .take(MAX_PREVIEW_LINES)
        .map(|line| {
            let (shown, cut) = clip_line(line);
            cut_chars |= cut;
            shown
        })
        .collect();
    preview.cut_note = match (total > MAX_PREVIEW_LINES, cut_chars) {
        (true, _) => Some(tr!(
            "agents.chip_preview.showing_the_first_of_lines_copy",
            max_preview_lines = MAX_PREVIEW_LINES,
            total
        )),
        (false, true) => Some(tr!(
            "agents.chip_preview.lines_longer_than_characters_are_cut",
            max_preview_line_chars = MAX_PREVIEW_LINE_CHARS
        )),
        (false, false) => None,
    };
    preview.full_text = Some(Arc::from(text));
}

/// `line` cut to [`MAX_PREVIEW_LINE_CHARS`] characters, and whether it was cut. Tabs become spaces.
fn clip_line(line: &str) -> (String, bool) {
    let mut shown: String = line
        .chars()
        .take(MAX_PREVIEW_LINE_CHARS)
        .map(|c| if c == '\t' { ' ' } else { c })
        .collect();
    let cut = line.chars().nth(MAX_PREVIEW_LINE_CHARS).is_some();
    if cut {
        shown.push('…');
    }
    (shown, cut)
}

fn line_count_label(count: usize) -> String {
    tr_n!("agents.chip_preview.lines", count)
}

fn source_label(chip: &ContextAttachment) -> String {
    if chip.prompt_skill {
        return String::from(tr!("agents.chip_preview.saved_prompt"));
    }
    if let Some(image) = &chip.image {
        return tr!("agents.chip_preview.image", mime_type = image.mime_type);
    }
    if chip.path.starts_with("clipboard") {
        return String::from(tr!("agents.chip_preview.pasted_text"));
    }
    if chip.path == Path::new("terminal") {
        return String::from(tr!("agents.chip_preview.terminal"));
    }
    let path = chip.path.display();
    match chip.line_range {
        Some((start, end)) if start == end => format!("{path}:{start}"),
        Some((start, end)) => format!("{path}:{start}-{end}"),
        None => path.to_string(),
    }
}

#[cfg(test)]
mod tests;
