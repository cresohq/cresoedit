//! A second view on an ordinary text editor. Only the editor writes the buffer.
//! Mirror edits before dispatching the next input, including changes made by undo.
use creso_core::PaneId;
use creso_extensions::editors::{Effect, TextDelta, TextSync, validate_transaction};
use gpui_kit::component::input::{EditorState, InputEditsEvent};
use gpui_kit::{Context, Entity, Subscription, Window};

use super::EditorChoice;
use super::view::{CustomEditorEvent, CustomEditorView, Phase};

enum Apply {
    History(bool),
    Edit(Box<Effect>),
}

pub(super) struct TextBinding {
    pub(super) choice: EditorChoice,
    editor: Entity<EditorState>,
    pub(super) revision: u64,
    pending: Option<TextSync>,
    apply: Option<Apply>,
    show_text: bool,
    save: Option<bool>,
    close: Option<PaneId>,
    _subscription: Subscription,
}

impl CustomEditorView {
    pub(super) fn bind_text(
        &mut self,
        editor: Entity<EditorState>,
        choice: EditorChoice,
        cx: &mut Context<'_, Self>,
    ) {
        let subscription = cx.subscribe(&editor, |view, _, event: &InputEditsEvent, cx| {
            let Some(text) = &mut view.text else { return };
            let Some((_, last)) = event.edits().last() else {
                return;
            };
            text.revision = text.revision.wrapping_add(1);
            let pending = text
                .pending
                .get_or_insert_with(|| TextSync::Changes(Vec::new()));
            if let TextSync::Changes(changes) = pending
                && changes.len().saturating_add(event.edits().len()) <= 128
            {
                changes.extend(event.edits().iter().map(|(edit, rope)| TextDelta {
                    range: edit.start_byte..edit.old_end_byte,
                    new_end: edit.new_end_byte,
                    after: rope.clone(),
                }));
            } else {
                *pending = TextSync::Snapshot(last.clone());
            }
            view.next_input(cx);
        });
        self.text = Some(TextBinding {
            choice,
            revision: 1,
            pending: Some(TextSync::Snapshot(editor.read(cx).text().clone())),
            editor,
            apply: None,
            show_text: false,
            save: None,
            close: None,
            _subscription: subscription,
        });
    }

    pub(crate) fn reset_text(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(text) = &mut self.text {
            text.revision = text.revision.wrapping_add(1);
            text.pending = Some(TextSync::Snapshot(text.editor.read(cx).text().clone()));
            self.next_input(cx);
        }
    }

    pub(super) fn sync_text(&mut self, cx: &Context<'_, Self>) -> bool {
        let (Some(text), Some(document)) = (&mut self.text, self.document.clone()) else {
            return false;
        };
        let Some(update) = text.pending.take() else {
            return false;
        };
        let revision = text.revision;
        self.queue.running = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { document.sync_text(revision, &update) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.document.is_none() {
                    return;
                }
                view.queue.finish();
                match result {
                    Ok(effect) => {
                        view.phase = Phase::Open;
                        view.apply_effect(effect, cx);
                        view.next_input(cx);
                    }
                    Err(error) => {
                        view.stop(
                            &format!(
                                "Could not update the grid. The text is still available. {error}"
                            ),
                            cx,
                        );
                        view.flush_text_actions(cx);
                    }
                }
            });
        })
        .detach();
        true
    }

    pub(super) fn apply_history(&mut self, redo: bool, cx: &mut Context<'_, Self>) {
        if let Some(text) = &mut self.text {
            text.apply = Some(Apply::History(redo));
            cx.emit(CustomEditorEvent::ApplyText);
        }
    }

    pub(super) fn propose(&mut self, effect: Effect, cx: &mut Context<'_, Self>) {
        if let Some(text) = &mut self.text {
            text.apply = Some(Apply::Edit(Box::new(effect)));
            cx.emit(CustomEditorEvent::ApplyText);
        }
    }

    pub(super) fn apply_text(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(text) = &mut self.text else { return };
        let Some(action) = text.apply.take() else {
            return;
        };
        let revision = text.revision;
        let result = text.editor.update(cx, |editor, cx| {
            if !editor.is_editable() || self.layout.read_only {
                return Err("The text is read-only.");
            }
            match action {
                Apply::History(true) => editor.redo_edit(window, cx),
                Apply::History(false) => editor.undo_edit(window, cx),
                Apply::Edit(mut effect) => {
                    let transaction = effect.transaction.take().ok_or("Missing text changes.")?;
                    validate_transaction(&transaction, revision, editor.text())?;
                    let edits: Vec<_> = transaction
                        .edits
                        .into_iter()
                        .map(|edit| (edit.range, edit.text))
                        .collect();
                    editor.apply_edits(&edits, window, cx);
                    return Ok(Some(*effect));
                }
            }
            Ok(None)
        });
        match result {
            Ok(Some(effect)) => self.apply_effect(effect, cx),
            Err(message) => cx.emit(CustomEditorEvent::Message(message.into())),
            Ok(None) => {}
        }
        // The editor emits its edit events after this update. Keep the queue locked
        // until they have advanced the revision and supplied the next delta.
        cx.defer_in(window, |view, _, cx| {
            view.queue.finish();
            view.next_input(cx);
        });
    }

    pub(super) fn show_text(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(text) = &mut self.text {
            text.show_text = true;
            if !self.queue.running {
                self.flush_text_actions(cx);
            }
        }
    }

    pub(crate) fn defer_text_save(&mut self, close: bool) -> bool {
        if self.queue.running
            && let Some(text) = &mut self.text
        {
            text.save = Some(close || text.save == Some(true));
            return true;
        }
        false
    }

    pub(crate) const fn defer_text_close(&mut self, pane: PaneId) -> bool {
        if self.queue.running
            && let Some(text) = &mut self.text
        {
            text.close = Some(pane);
            return true;
        }
        false
    }

    pub(super) fn flush_text_actions(&mut self, cx: &mut Context<'_, Self>) {
        if let Some(text) = &mut self.text {
            if let Some(close) = text.save.take() {
                cx.emit(CustomEditorEvent::SaveText(close));
            }
            let show = std::mem::take(&mut text.show_text);
            if let Some(pane) = text.close.take() {
                cx.emit(CustomEditorEvent::CloseText(pane));
            } else if show {
                cx.emit(CustomEditorEvent::ShowText);
            }
        }
    }
}
