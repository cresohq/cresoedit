//! The lines of the transcript. Every entry is formatted once and only again when it changes,
//! so a long chat does not slow down the answer that is coming in.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;

use creso_agents::ToolCallStatus;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::app::TranscriptItem;
use super::markdown::Streamed;
use super::render::{
    ACCENT, STATUS_ERR, STATUS_OK, STATUS_WARN, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use super::wrap::{Styled, with_prefix};

/// Columns in front of the text of an entry.
const INDENT: usize = 2;
const THINKING_INDENT: usize = 4;

/// The formatted entries for one width of the terminal.
#[derive(Debug, Default)]
pub(crate) struct TranscriptView {
    width: usize,
    show_thinking: bool,
    entries: Vec<Entry>,
}

#[derive(Debug)]
enum Entry {
    /// A reply or thinking, which grows while it comes in.
    Reply(Streamed),
    Thinking(Streamed),
    /// Anything else, with a fingerprint of what it was made from.
    Fixed(u64, Vec<Line<'static>>),
}

impl TranscriptView {
    /// Forgets everything, because the entries were removed.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    /// Brings the view up to date with `items` and returns its height.
    pub(crate) fn update(
        &mut self,
        items: &[TranscriptItem],
        width: u16,
        show_thinking: bool,
        spinner_tick: usize,
    ) -> usize {
        let width = usize::from(width).max(INDENT + 1);
        if self.width != width {
            self.width = width;
            self.entries.clear();
        }
        self.show_thinking = show_thinking;
        self.entries.truncate(items.len());
        for (index, item) in items.iter().enumerate() {
            if index == self.entries.len() {
                self.entries.push(Entry::new(item, width));
            }
            if let Some(entry) = self.entries.get_mut(index) {
                entry.update(item, width, show_thinking, spinner_tick);
            }
        }
        self.entries.iter().map(|entry| self.height(entry)).sum()
    }

    const fn is_hidden(&self, entry: &Entry) -> bool {
        matches!(entry, Entry::Thinking(_)) && !self.show_thinking
    }

    const fn height(&self, entry: &Entry) -> usize {
        if self.is_hidden(entry) {
            return 0;
        }
        match entry {
            Entry::Reply(text) => text.len() + 1,
            Entry::Thinking(text) => text.len() + 2,
            Entry::Fixed(_, lines) => lines.len(),
        }
    }

    /// The lines in `range`.
    pub(crate) fn lines(&self, range: Range<usize>) -> Vec<Line<'static>> {
        let mut lines = Vec::with_capacity(range.len());
        let mut top = 0;
        for entry in &self.entries {
            let height = self.height(entry);
            let from = range.start.saturating_sub(top);
            let to = range.end.saturating_sub(top).min(height);
            if from < to {
                entry.push_lines(from..to, &mut lines);
            }
            top += height;
            if top >= range.end {
                break;
            }
        }
        lines
    }
}

impl Entry {
    const fn new(item: &TranscriptItem, width: usize) -> Self {
        match item {
            TranscriptItem::Assistant(_) => Self::Reply(Streamed::markdown(width - INDENT)),
            TranscriptItem::Thinking(_) => {
                Self::Thinking(Streamed::plain(width.saturating_sub(THINKING_INDENT)))
            }
            _ => Self::Fixed(0, Vec::new()),
        }
    }

    fn update(&mut self, item: &TranscriptItem, width: usize, show_thinking: bool, tick: usize) {
        match (self, item) {
            (Self::Reply(view), TranscriptItem::Assistant(text)) => view.update(text),
            (Self::Thinking(view), TranscriptItem::Thinking(text)) => {
                if show_thinking {
                    view.update(text);
                }
            }
            (Self::Fixed(known, lines), item) => {
                let print = fingerprint(item, tick);
                if *known != print || lines.is_empty() {
                    *known = print;
                    *lines = fixed_lines(item, width, tick);
                }
            }
            // The entry at this place is of another kind now.
            (entry, item) => {
                *entry = Self::new(item, width);
                entry.update(item, width, show_thinking, tick);
            }
        }
    }

    fn push_lines(&self, range: Range<usize>, out: &mut Vec<Line<'static>>) {
        match self {
            Self::Fixed(_, lines) => {
                out.extend(lines.iter().skip(range.start).take(range.len()).cloned());
            }
            Self::Reply(text) => push_streamed(text, range, &[], out),
            Self::Thinking(text) => {
                let title = Line::from(Span::styled(
                    "  · thinking",
                    Style::default()
                        .fg(TEXT_MUTED)
                        .add_modifier(Modifier::ITALIC),
                ));
                push_streamed(text, range, &[title], out);
            }
        }
    }
}

/// Adds an empty line, `head`, and the indented lines of `text`, as far as they are in `range`.
fn push_streamed(
    text: &Streamed,
    range: Range<usize>,
    head: &[Line<'static>],
    out: &mut Vec<Line<'static>>,
) {
    let above = 1 + head.len();
    let empty = std::iter::once(Line::default());
    out.extend(
        empty
            .chain(head.iter().cloned())
            .skip(range.start)
            .take(range.len()),
    );
    let first = range.start.saturating_sub(above);
    let last = range.end.saturating_sub(above);
    for (offset, line) in text.lines(first..last.max(first)).enumerate() {
        let prefix = if !head.is_empty() {
            "    "
        } else if first + offset == 0 {
            "● "
        } else {
            "  "
        };
        let mut line = line.clone();
        line.spans
            .insert(0, Span::styled(prefix, Style::default().fg(TEXT_PRIMARY)));
        out.push(line);
    }
}

fn fingerprint(item: &TranscriptItem, tick: usize) -> u64 {
    let mut hasher = DefaultHasher::new();
    match item {
        TranscriptItem::Tool { label, status, .. } => {
            label.hash(&mut hasher);
            status_mark(*status, tick).0.hash(&mut hasher);
        }
        TranscriptItem::User(text)
        | TranscriptItem::Assistant(text)
        | TranscriptItem::Thinking(text)
        | TranscriptItem::Notice(text)
        | TranscriptItem::Error(text) => {
            // These never change once they are shown; clearing them clears the view.
            std::mem::discriminant(item).hash(&mut hasher);
            text.len().hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn status_mark(status: ToolCallStatus, tick: usize) -> (&'static str, ratatui::style::Color) {
    match status {
        ToolCallStatus::Pending => ("○", TEXT_MUTED),
        ToolCallStatus::Running => (super::glyphs::spinner(tick), STATUS_WARN),
        ToolCallStatus::Completed => ("●", STATUS_OK),
        ToolCallStatus::Failed => (super::glyphs::failed(), STATUS_ERR),
    }
}

fn fixed_lines(item: &TranscriptItem, width: usize, tick: usize) -> Vec<Line<'static>> {
    let plain = |color| Style::default().fg(color);
    match item {
        TranscriptItem::User(text) => {
            let bold = plain(TEXT_PRIMARY).add_modifier(Modifier::BOLD);
            let mark = Span::styled(
                super::glyphs::mark(),
                plain(ACCENT).add_modifier(Modifier::BOLD),
            );
            let mut lines = vec![Line::default()];
            lines.extend(marked(text, &mark, bold, width));
            lines
        }
        TranscriptItem::Tool { label, status, .. } => {
            let (icon, color) = status_mark(*status, tick);
            let mark = Span::styled(format!("{icon} "), plain(color));
            marked(label, &mark, plain(TEXT_SECONDARY), width)
        }
        TranscriptItem::Error(text) => {
            let mark = Span::styled(format!("{} ", super::glyphs::failed()), plain(STATUS_ERR));
            marked(text, &mark, plain(STATUS_ERR), width)
        }
        TranscriptItem::Notice(text)
        | TranscriptItem::Assistant(text)
        | TranscriptItem::Thinking(text) => {
            let mark = Span::styled("  · ", plain(TEXT_MUTED));
            marked(text, &mark, plain(TEXT_SECONDARY), width)
        }
    }
}

/// `text` wrapped behind `mark`, with the following lines below its first one.
fn marked(text: &str, mark: &Span<'static>, style: Style, width: usize) -> Vec<Line<'static>> {
    let indent = mark.width();
    let lines = text
        .split('\n')
        .flat_map(|line| Styled::new(line, style).wrap(width.saturating_sub(indent)))
        .collect();
    with_prefix(lines, mark, &Span::raw(" ".repeat(indent)))
}

#[cfg(test)]
mod tests;
