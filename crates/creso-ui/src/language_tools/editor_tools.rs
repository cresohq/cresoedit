//! What one editor keeps for a language tool: the problems or colors, the edits waiting for the
//! next message, and the decorations that draw the problems.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use creso_core::Rope;
use creso_extension_api::language::{Report, Severity, TextScope};
use creso_extensions::editors::TextDelta;
use creso_extensions::language_tools::{
    DocumentColors, DocumentDiagnostics, LanguageTools, PendingChanges, Throttle, Update,
};
use creso_kit::component::ActiveTheme;
use creso_kit::component::input::{
    EditorState, GutterDecoration, GutterDecorationCollection, InputEdit, RopeExt as _,
    TextDecoration, TextDecorationCollection,
};
use creso_kit::{App, Entity, HighlightStyle, Hsla, Subscription, Task, UnderlineStyle, px};

use super::worker::Command;

/// Rows above and below the viewport that visible-range tools also receive.
const VISIBLE_MARGIN: usize = 40;

/// The state of one editor for one language tool. Dropping it tells the extension the file
/// closed.
pub(crate) struct EditorTools {
    pub(super) document: u64,
    pub(super) host: Arc<LanguageTools>,
    pub(super) extension: Arc<str>,
    commands: async_channel::Sender<Command>,
    scope: TextScope,
    /// The problems, and the document's revision for every tool.
    pub(crate) diagnostics: DocumentDiagnostics,
    /// The color literals, for a color tool.
    pub(crate) colors: DocumentColors,
    /// Id of the `[[language_tools]]` entry, sent with color requests.
    pub(super) tool: String,
    pending: PendingChanges,
    throttle: Throttle,
    pub(super) flush: Option<Task<()>>,
    /// Path of a save that goes out after the scheduled message.
    pub(super) saved: Option<String>,
    /// Text length after the last edit, for a replacement of the whole text.
    length: usize,
    /// Byte range of the visible lines last sent to a visible-range tool.
    pub(super) visible: Option<Range<usize>>,
    /// Underlines and gutter marks of the problems; color tools draw none.
    marks: Option<(TextDecorationCollection, GutterDecorationCollection)>,
    pub(super) fixes: Option<Rc<super::fixes::FixProvider>>,
    pub(super) scroll: Option<Subscription>,
    /// Gutter icons, highlights and hints, for a tool that decorates.
    pub(crate) decorations: Option<super::decorations::EditorDecorations>,
}

/// Everything needed to start following one editor.
pub(super) struct Attach {
    pub(super) document: u64,
    pub(super) host: Arc<LanguageTools>,
    pub(super) extension: Arc<str>,
    pub(super) commands: async_channel::Sender<Command>,
    pub(super) scope: TextScope,
    pub(super) length: usize,
    pub(super) tool: String,
    /// A color tool: it reports colors, and its problems are ignored.
    pub(super) colors: bool,
}

impl EditorTools {
    pub(super) fn new(attach: Attach, editor: &Entity<EditorState>, cx: &mut App) -> Self {
        let marks = (!attach.colors).then(|| {
            editor.update(cx, |editor, cx| {
                (
                    editor.create_decorations_collection(Vec::new(), cx),
                    editor.create_gutter_decorations_collection(Vec::new(), cx),
                )
            })
        });
        Self {
            document: attach.document,
            host: attach.host,
            extension: attach.extension,
            commands: attach.commands,
            scope: attach.scope,
            diagnostics: DocumentDiagnostics::new(1),
            colors: DocumentColors::default(),
            tool: attach.tool,
            pending: PendingChanges::default(),
            throttle: Throttle::default(),
            flush: None,
            saved: None,
            length: attach.length,
            visible: None,
            marks,
            fixes: None,
            scroll: None,
            decorations: None,
        }
    }

    pub(super) fn send(&self, command: Command) {
        // Fails only after the extension's queue was dropped; its tools are gone then.
        let _ = self.commands.try_send(command);
    }

    /// The opening message went out at `now`.
    pub(super) const fn opened(&mut self, now: Instant) {
        self.throttle.sent(now);
    }

    /// Follows one batch of editor edits: moves the problems and queues the edits. Returns when
    /// the next message should go out, when no send is scheduled yet.
    pub(super) fn follow(&mut self, edits: &[(InputEdit, Rope)], now: Instant) -> Option<Instant> {
        let (_, last) = edits.last()?;
        for (edit, after) in edits {
            let range = edit.start_byte..edit.old_end_byte;
            let new_len = edit.new_end_byte.saturating_sub(edit.start_byte);
            self.diagnostics.edit(&range, new_len);
            self.colors.edit(&range, new_len);
            if let Some(decorations) = &self.decorations {
                decorations.edit(&range, new_len, after);
            }
            self.pending.push(TextDelta {
                range,
                new_end: edit.new_end_byte,
                after: after.clone(),
            });
        }
        self.length = last.len();
        self.diagnostics
            .advance(self.diagnostics.revision().wrapping_add(1));
        self.throttle.changed(now)
    }

    /// The whole text was replaced without edit events (reload from disk).
    pub(super) fn replaced(&mut self, text: &Rope, now: Instant) -> Option<Instant> {
        self.pending.push(TextDelta {
            range: 0..self.length,
            new_end: text.len(),
            after: text.clone(),
        });
        self.length = text.len();
        let revision = self.diagnostics.revision().wrapping_add(1);
        self.diagnostics = DocumentDiagnostics::new(revision);
        self.colors.clear();
        if let Some(decorations) = &self.decorations {
            decorations.replaced(text);
        }
        self.throttle.changed(now)
    }

    /// The visible lines moved for a visible-range tool. Returns when to send, like
    /// [`Self::follow`].
    pub(super) fn scrolled(&mut self, visible: Range<usize>, now: Instant) -> Option<Instant> {
        if self.scope != TextScope::Visible || self.visible.as_ref() == Some(&visible) {
            return None;
        }
        self.visible = Some(visible);
        self.pending.moved();
        self.throttle.changed(now)
    }

    /// Whether edits wait for the next message.
    pub(super) const fn has_pending(&self) -> bool {
        !self.pending.is_empty() || self.throttle.is_scheduled()
    }

    /// Takes the waiting edits for a message about `text`, sent at `now`.
    pub(super) fn take(&mut self, text: Rope, now: Instant) -> Option<Update> {
        self.flush = None;
        self.throttle.sent(now);
        if self.pending.is_empty() {
            return None;
        }
        let revision = self.diagnostics.revision();
        Some(self.pending.take(revision, text, self.visible.clone()))
    }

    /// Whether this is a color tool.
    pub(crate) const fn is_color_tool(&self) -> bool {
        self.marks.is_none()
    }

    /// Takes a report for `revision`: the colors of a color tool, the problems of any other.
    /// Returns whether what the editor shows changed; reports for an older revision change
    /// nothing, except `published` problems, which move along with the edits since.
    pub(super) fn accept(&mut self, revision: u64, mut report: Report, published: bool) -> bool {
        if published && !self.is_color_tool() {
            return self.diagnostics.accept_late(revision, report);
        }
        if revision != self.diagnostics.revision() {
            return false;
        }
        if self.is_color_tool() {
            return report
                .colors
                .take()
                .is_some_and(|colors| self.colors.replace(colors));
        }
        report.colors = None;
        self.diagnostics.accept(revision, report)
    }

    /// Draws the current problems: underlines and gutter marks. The editor moves them along with
    /// later edits and paints only the visible ones.
    pub(super) fn redraw(&self, cx: &mut App) {
        let Some((text_marks, gutter_marks)) = &self.marks else {
            return;
        };
        let mut items: Vec<_> = self.diagnostics.items().iter().collect();
        // Errors paint last, over warnings on the same line.
        items.sort_by_key(|item| std::cmp::Reverse(item.severity));
        let mut underlines = Vec::with_capacity(items.len());
        let mut marks = Vec::with_capacity(items.len());
        for item in items {
            let color = severity_color(item.severity, cx);
            let range = drawn_range(&item.range, self.length);
            underlines.push(TextDecoration::new(
                range.clone(),
                HighlightStyle {
                    underline: Some(UnderlineStyle {
                        color: Some(color),
                        thickness: px(1.),
                        wavy: item.severity != Severity::Hint,
                    }),
                    ..HighlightStyle::default()
                },
            ));
            marks.push(GutterDecoration::new(range).with_color(color));
        }
        text_marks.set(underlines, cx);
        gutter_marks.set(marks, cx);
    }

    /// Removes the decorations and the quick fix provider, for an editor that stays open.
    pub(super) fn clear(&self, editor: &Entity<EditorState>, cx: &mut App) {
        if let Some((text_marks, gutter_marks)) = &self.marks {
            text_marks.clear(cx);
            gutter_marks.dispose(cx);
        }
        if let Some(provider) = &self.fixes {
            super::fixes::remove_provider(editor, provider, cx);
        }
        if let Some(decorations) = &self.decorations {
            decorations.clear(editor, cx);
        }
    }
}

impl Drop for EditorTools {
    fn drop(&mut self) {
        self.send(Command::Close {
            document: self.document,
        });
    }
}

/// Color of a severity in the current theme.
pub(super) fn severity_color(severity: Severity, cx: &App) -> Hsla {
    let theme = cx.theme();
    match severity {
        Severity::Error => theme.danger,
        Severity::Warning => theme.warning,
        Severity::Info => theme.info,
        Severity::Hint => theme.muted_foreground,
    }
}

/// An empty range is drawn under the character after it, or before it at the end of the text.
fn drawn_range(range: &Range<usize>, length: usize) -> Range<usize> {
    if !range.is_empty() {
        return range.clone();
    }
    if range.start < length {
        range.start..range.start + 1
    } else {
        range.start.saturating_sub(1)..range.start
    }
}

/// Byte range of the visible rows of `editor` and a margin around them.
pub(super) fn visible_bytes(editor: &EditorState) -> Option<Range<usize>> {
    let rows = editor.visible_row_range()?;
    let text = editor.text();
    let last = text.lines_len();
    let start = text.line_start_offset(rows.start.saturating_sub(VISIBLE_MARGIN).min(last));
    let end_row = rows.end.saturating_add(VISIBLE_MARGIN);
    let end = if end_row >= last {
        text.len()
    } else {
        text.line_start_offset(end_row)
    };
    Some(start..end.max(start))
}

#[cfg(test)]
mod tests {
    use super::drawn_range;

    #[test]
    fn empty_ranges_are_drawn_under_one_character() {
        assert_eq!(drawn_range(&(2..5), 9), 2..5);
        assert_eq!(drawn_range(&(2..2), 9), 2..3);
        assert_eq!(drawn_range(&(9..9), 9), 8..9);
        assert_eq!(drawn_range(&(0..0), 0), 0..0);
    }
}
