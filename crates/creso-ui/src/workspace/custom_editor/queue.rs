//! A save must see every earlier keystroke. A reload must wait for the dirty flag
//! from pending edits before deciding whether the disk version can replace them.

use std::collections::VecDeque;
use std::path::PathBuf;

use creso_extensions::editors::Input;

const MAX_QUEUED: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SaveTarget {
    InPlace,
    SaveAs(PathBuf),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Operation {
    Edit(Input),
    At(Input, creso_extensions::editors::Selection),
    Save(SaveTarget, bool),
    Reload,
}

#[derive(Default)]
pub(super) struct Queue {
    pending: VecDeque<Operation>,
    pub(super) running: bool,
}

const fn is_pointer_drag(input: &Input) -> bool {
    matches!(
        input,
        Input::Pointer {
            action: creso_extensions::editors::PointerAction::Drag,
            ..
        }
    )
}

impl Queue {
    pub(super) fn push(&mut self, operation: Operation) -> bool {
        use Operation::{Edit, Reload, Save};
        match (self.pending.back_mut(), &operation) {
            (Some(Operation::At(Input::Select, selection)), Operation::At(Input::Select, next)) => {
                *selection = *next;
                return true;
            }
            (Some(Edit(Input::Drag { cell })), Edit(Input::Drag { cell: next })) => {
                *cell = *next;
                return true;
            }
            (Some(Edit(waiting @ Input::Pointer { .. })), Edit(next @ Input::Pointer { .. }))
                if is_pointer_drag(waiting) && is_pointer_drag(next) =>
            {
                // Overlays follow the newest point; the ones in between are not needed.
                waiting.clone_from(next);
                return true;
            }
            (Some(Edit(Input::Select)), Edit(Input::Select)) | (Some(Reload), Reload) => {
                return true;
            }
            (Some(Save(path, close)), Save(target, next)) if path == target => {
                *close |= next;
                return true;
            }
            _ => {}
        }
        if self.pending.len() >= MAX_QUEUED {
            return false;
        }
        self.pending.push_back(operation);
        true
    }

    pub(super) fn start(&mut self, dirty: bool) -> Option<Operation> {
        if self.running {
            return None;
        }
        while let Some(operation) = self.pending.pop_front() {
            if dirty && operation == Operation::Reload {
                continue;
            }
            self.running = true;
            return Some(operation);
        }
        None
    }

    pub(super) const fn finish(&mut self) {
        self.running = false;
    }

    pub(super) fn has_input(&self) -> bool {
        self.pending
            .iter()
            .any(|op| matches!(op, Operation::Edit(_) | Operation::At(..)))
    }

    /// A failed save needs a fresh user decision before any retry.
    pub(super) fn cancel_saves(&mut self) {
        self.pending.retain(|op| !matches!(op, Operation::Save(..)));
    }
}

#[cfg(test)]
mod tests {
    use super::{Input, Operation::*, Queue, SaveTarget};

    #[test]
    fn pending_text_edits_keep_their_own_selection() {
        let mut queue = Queue::default();
        let first = creso_extensions::editors::Selection::default();
        let mut second = first;
        second.cursor.row = 2;
        queue.push(At(Input::Select, first));
        queue.push(At(Input::Select, second));
        queue.push(At(Input::Cut, second));
        queue.push(At(Input::Select, first));
        assert_eq!(queue.start(false), Some(At(Input::Select, second)));
        queue.finish();
        assert_eq!(queue.start(false), Some(At(Input::Cut, second)));
        queue.finish();
        assert_eq!(queue.start(false), Some(At(Input::Select, first)));
    }

    #[test]
    fn save_waits_for_edits_and_reload_respects_their_result() {
        let mut queue = Queue::default();
        queue.push(Edit(Input::Undo));
        queue.push(Reload);
        queue.push(Save(SaveTarget::InPlace, true));
        assert_eq!(queue.start(false), Some(Edit(Input::Undo)));
        assert_eq!(queue.start(false), None);
        queue.finish();
        assert_eq!(queue.start(true), Some(Save(SaveTarget::InPlace, true)));
        queue.push(Save(SaveTarget::InPlace, false));
        queue.push(Edit(Input::Redo));
        assert!(queue.has_input());
        queue.cancel_saves();
        queue.finish();
        assert_eq!(queue.start(true), Some(Edit(Input::Redo)));
    }

    #[test]
    fn waiting_canvas_drags_keep_only_the_newest_point() {
        use creso_extensions::editors::{CanvasPoint, PointerAction};
        let pointer = |action, x| {
            Edit(Input::Pointer {
                action,
                point: CanvasPoint { page: 0, x, y: 0.0 },
                count: 0,
                modifiers: creso_extensions::editors::Modifiers::default(),
            })
        };
        let mut queue = Queue::default();
        for (action, x) in [
            (PointerAction::Down, 0.0),
            (PointerAction::Drag, 1.0),
            (PointerAction::Drag, 2.0),
            (PointerAction::Up, 2.0),
        ] {
            queue.push(pointer(action, x));
        }
        assert_eq!(queue.start(false), Some(pointer(PointerAction::Down, 0.0)));
        queue.finish();
        assert_eq!(queue.start(false), Some(pointer(PointerAction::Drag, 2.0)));
        queue.finish();
        assert_eq!(queue.start(false), Some(pointer(PointerAction::Up, 2.0)));
    }
}
