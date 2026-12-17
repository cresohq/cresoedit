//! The toolbar and its commands: page tools, highlights, colors, undo and redo.

use creso_extension_api::editors::RecoveryAction;
use creso_extension_api::editors::{Effect, Prompt, Shortcut, Tool};

use super::PdfEditor;
use crate::edits::{Edit, EditError, Turn};
use crate::selection::line_boxes;

/// Largest recovery context the host keeps, with room for framing.
const MAX_CONTEXT: usize = 8000;

pub(super) mod id {
    pub(in super::super) const GOTO: &str = "goto";
    pub(in super::super) const FIND: &str = "find";
    pub(in super::super) const MATCH_CASE: &str = "match-case";
    pub(in super::super) const ROTATE_LEFT: &str = "rotate-left";
    pub(in super::super) const ROTATE_RIGHT: &str = "rotate-right";
    pub(in super::super) const MOVE_UP: &str = "move-up";
    pub(in super::super) const MOVE_DOWN: &str = "move-down";
    pub(in super::super) const DELETE: &str = "delete-pages";
    pub(in super::super) const HIGHLIGHT: &str = "highlight";
    pub(in super::super) const REMOVE_HIGHLIGHT: &str = "remove-highlight";
    pub(in super::super) const COLOR: &str = "color";
    pub(in super::super) const UNDO: &str = "undo";
    pub(in super::super) const REDO: &str = "redo";
}

fn tool(id: &str, label: &str, tooltip: &str) -> Tool {
    Tool {
        id: id.into(),
        label: label.into(),
        tooltip: Some(tooltip.into()),
        toggled: false,
        disabled: false,
        prompt: None,
    }
}

const fn disabled(mut tool: Tool, disabled: bool) -> Tool {
    tool.disabled = disabled;
    tool
}

fn prompt(mut tool: Tool, placeholder: &str, shortcut: Shortcut, keep_open: bool) -> Tool {
    tool.prompt = Some(Prompt {
        placeholder: placeholder.into(),
        shortcut: Some(shortcut),
        keep_open,
    });
    tool
}

/// Rounds a point coordinate to hundredths, so recovery contexts stay small.
fn compact(value: f32) -> f32 {
    (value * 100.0).round() / 100.0
}

impl PdfEditor {
    pub(super) fn toolbar(&self) -> Vec<Tool> {
        let has_selection = self
            .selection
            .is_some_and(|selection| !selection.is_empty());
        let single = self.edits.pages().len() < 2;
        let highlight = if self.selected_highlight.is_some() {
            tool(
                id::REMOVE_HIGHLIGHT,
                "Remove Highlight",
                "Remove the selected highlight (Delete)",
            )
        } else {
            disabled(
                tool(id::HIGHLIGHT, "Highlight", "Highlight the selected text"),
                !has_selection,
            )
        };
        let mut match_case = tool(id::MATCH_CASE, "Aa", "Match case");
        match_case.toggled = self.match_case;
        vec![
            prompt(
                tool(id::GOTO, "Go to Page", "Go to a page"),
                "Page number",
                Shortcut::GoTo,
                false,
            ),
            prompt(
                tool(id::FIND, "Find", "Find in the PDF"),
                "Find in PDF",
                Shortcut::Find,
                true,
            ),
            match_case,
            tool(id::ROTATE_LEFT, "⟲", "Rotate left"),
            tool(id::ROTATE_RIGHT, "⟳", "Rotate right"),
            disabled(tool(id::MOVE_UP, "Move Up", "Move the page up"), single),
            disabled(
                tool(id::MOVE_DOWN, "Move Down", "Move the page down"),
                single,
            ),
            disabled(tool(id::DELETE, "Delete Page", "Delete the page"), single),
            highlight,
            tool(
                id::COLOR,
                &format!("Color: {}", self.color.label()),
                "Change the highlight color",
            ),
            disabled(tool(id::UNDO, "Undo", "Undo"), !self.edits.can_undo()),
            disabled(tool(id::REDO, "Redo", "Redo"), !self.edits.can_redo()),
        ]
    }

    /// A toolbar button.
    pub(super) fn command(&mut self, id: &str) -> Effect {
        let pages = self.target_pages();
        match id {
            id::ROTATE_LEFT => self.edit(&Edit::Rotate {
                pages,
                turn: Turn::Left,
            }),
            id::ROTATE_RIGHT => self.edit(&Edit::Rotate {
                pages,
                turn: Turn::Right,
            }),
            id::MOVE_UP | id::MOVE_DOWN => self.move_pages(&pages, id == id::MOVE_UP),
            id::DELETE => self.delete_pages(pages),
            id::HIGHLIGHT => self.highlight_selection(),
            id::REMOVE_HIGHLIGHT => self.remove_highlight(),
            id::COLOR => {
                self.color = self.color.next();
                self.refresh()
            }
            id::MATCH_CASE => self.toggle_match_case(),
            id::UNDO => self.edit(&Edit::Undo),
            id::REDO => self.edit(&Edit::Redo),
            _ => Effect::default(),
        }
    }

    /// The layout and overlays again, after a change that only the chrome shows.
    pub(super) fn refresh(&mut self) -> Effect {
        Effect {
            canvas: Some(self.canvas_update(None)),
            layout: Some(self.layout()),
            ..Effect::default()
        }
    }

    /// Applies an edit and records it for recovery.
    pub(super) fn edit(&mut self, edit: &Edit) -> Effect {
        let context = match serde_json::to_value(edit) {
            Ok(context) => context,
            Err(error) => return message(&error.to_string()),
        };
        if self.recovery && context.to_string().len() > MAX_CONTEXT {
            return message("Select less text to highlight at once");
        }
        match self.edits.apply(edit) {
            Ok(()) => Effect {
                recovery: self.recovery.then_some(RecoveryAction::Record { context }),
                ..self.after_edit()
            },
            Err(EditError::LastPage) => message("A PDF needs at least one page"),
            Err(EditError::Nothing) => Effect::default(),
        }
    }

    fn move_pages(&mut self, pages: &[usize], up: bool) -> Effect {
        let (Some(first), Some(last)) = (pages.first(), pages.last()) else {
            return Effect::default();
        };
        let target = if up {
            first.saturating_sub(1)
        } else {
            (last + 2).min(self.edits.pages().len())
        };
        let effect = self.edit(&Edit::Move {
            pages: pages.to_vec(),
            target,
        });
        // The moved pages stay picked at their new place.
        let start = if up { target } else { target - pages.len() };
        if !self.selected_pages.is_empty() && effect.layout.is_some() {
            self.selected_pages = (start..start + pages.len()).collect();
            return Effect {
                canvas: Some(self.canvas_update(None)),
                layout: Some(self.layout()),
                ..effect
            };
        }
        effect
    }

    fn delete_pages(&mut self, pages: Vec<usize>) -> Effect {
        let effect = self.edit(&Edit::Delete { pages });
        if effect.layout.is_some() {
            self.selected_pages.clear();
            return Effect {
                canvas: Some(self.canvas_update(None)),
                layout: Some(self.layout()),
                ..effect
            };
        }
        effect
    }

    fn highlight_selection(&mut self) -> Effect {
        let Some(selection) = self.selection.filter(|selection| !selection.is_empty()) else {
            return Effect::default();
        };
        // A page that cannot be read fails the whole highlight instead of leaving a gap in it.
        let mut failure = None;
        let pages = self.selection_texts(
            selection,
            |_| true,
            |error| {
                failure.get_or_insert(error);
            },
        );
        if let Some(error) = failure {
            return message(&format!("Could not highlight the selection: {error}"));
        }
        let marks: Vec<(u32, Vec<[f32; 4]>)> = pages
            .into_iter()
            .filter_map(|(page, range, chars)| {
                let source = self.edits.pages().get(page)?.source;
                let quads = line_boxes(&chars, range)
                    .into_iter()
                    .map(|quad| quad.map(compact))
                    .collect();
                Some((source, quads))
            })
            .collect();
        self.edit(&Edit::Highlight {
            marks,
            color: self.color,
        })
    }

    pub(super) fn remove_highlight(&mut self) -> Effect {
        self.selected_highlight
            .map_or_else(Effect::default, |id| self.edit(&Edit::Unhighlight { id }))
    }
}

/// An effect that only shows a message in the status bar.
pub(super) fn message(text: &str) -> Effect {
    Effect {
        message: Some(text.into()),
        ..Effect::default()
    }
}
